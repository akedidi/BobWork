import type { Options } from '@wdio/types'
import { resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { mkdir, writeFile } from 'node:fs/promises'

const e2eRoot = resolve(tmpdir(), 'bob-work-e2e')

export const config: Options.Testrunner = {
  runner: 'local',
  specs: ['./e2e/specs/**/*.e2e.ts'],
  maxInstances: 1,
  afterTest: async (test, _context, result) => {
    if (!result.error) return
    const { browser } = await import('@wdio/globals')
    const directory = resolve(process.env.BOB_WORK_UX_OUTPUT || 'e2e/results/ux', 'failures')
    const name = test.title.replace(/[^a-z0-9]+/gi, '-').slice(0, 120)
    await mkdir(directory, { recursive: true })
    await browser.saveScreenshot(resolve(directory, `${name}.png`)).catch(() => undefined)
    await writeFile(resolve(directory, `${name}.txt`), await browser.execute(() => document.body.innerText).catch(() => 'Fenêtre indisponible'))
  },
  services: [[
    '@wdio/tauri-service',
    {
      driverProvider: 'embedded',
      embeddedPort: 4445,
      captureBackendLogs: true,
      captureFrontendLogs: true,
      startTimeout: 90_000,
      env: {
        HOME: resolve(e2eRoot, 'home'),
        PATH: `${resolve(import.meta.dirname, 'e2e', 'fixtures', 'bin')}:${process.env.PATH ?? '/usr/bin:/bin'}`,
        BOB_WORK_E2E_DATA_DIR: resolve(e2eRoot, 'data'),
        BOB_WORK_BOB_PATH: resolve(import.meta.dirname, 'e2e', 'fixtures', 'fake-bob'),
        BOBWORK_OAUTH_GITHUB_CLIENT_ID: 'e2e-github-client',
        BOBWORK_OAUTH_SLACK_CLIENT_ID: 'e2e-slack-client',
        BOBWORK_OAUTH_MONDAY_CLIENT_ID: 'e2e-monday-client',
        BOBWORK_OAUTH_MICROSOFT_CLIENT_ID: '00000000-0000-4000-8000-000000000001',
        ...(process.env.TMDB_API_KEY ? { TMDB_API_KEY: process.env.TMDB_API_KEY } : {}),
        RUST_LOG: 'bob_work=debug,tauri=warn',
      },
    },
  ]],
  capabilities: [{
    browserName: 'tauri',
    'tauri:options': {
      application: process.env.BOB_WORK_E2E_BINARY || resolve(import.meta.dirname, 'src-tauri', 'target', 'e2e', 'release', 'bob-work'),
    },
  }],
  // The embedded macOS provider does not use tauri-driver. Service 1.3 still
  // diagnoses that external binary and logs a false error even when tests pass.
  logLevel: 'silent',
  bail: 0,
  waitforTimeout: 12_000,
  connectionRetryTimeout: 120_000,
  connectionRetryCount: 2,
  framework: 'mocha',
  reporters: ['spec'],
  mochaOpts: {
    ui: 'bdd',
    timeout: 90_000,
  },
}
