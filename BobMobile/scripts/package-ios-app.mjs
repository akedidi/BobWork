#!/usr/bin/env node
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, lstatSync, rmSync, mkdirSync, copyFileSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
import { tmpdir } from 'node:os'

const app = resolve(process.argv[2] || '')
const output = resolve(process.argv[3] || '')
if (!process.argv[2] || !process.argv[3] || !output.endsWith('.ipa')) throw new Error('Usage: package-ios-app.mjs input.app output.ipa [--duo]')
const variant = process.argv.includes('--duo') ? ['--duo'] : []
execFileSync(process.execPath, [new URL('./verify-release-ios.mjs', import.meta.url).pathname, app, '--unsigned', ...variant], { stdio: 'inherit' })
const staging = mkdtempSync(join(tmpdir(), 'bob-mobile-ipa-'))
const payload = join(staging, 'Payload'), copy = join(payload, 'BobMobile.app')
const magic = new Set(['feedface', 'cefaedfe', 'feedfacf', 'cffaedfe', 'cafebabe', 'bebafeca', 'cafebabf', 'bfbafeca'])
try {
  mkdirSync(payload)
  execFileSync('/usr/bin/ditto', [app, copy])
  function prepare(directory) {
    for (const name of readdirSync(directory)) {
      const path = join(directory, name), stat = lstatSync(path)
      if (stat.isSymbolicLink()) continue
      if (name === '_CodeSignature' || name === 'embedded.mobileprovision') { rmSync(path, { recursive: true, force: true }); continue }
      if (stat.isDirectory()) prepare(path)
      else if (magic.has(readFileSync(path).subarray(0, 4).toString('hex'))) {
        try { execFileSync('/usr/bin/codesign', ['-d', path], { stdio: 'pipe' }); execFileSync('/usr/bin/codesign', ['--remove-signature', path], { stdio: 'pipe' }) }
        catch (error) { if (!String(error.stderr ?? '').includes('not signed at all')) throw error }
      }
    }
  }
  prepare(copy)
  mkdirSync(dirname(output), { recursive: true })
  // Never append to an older archive and retain stale files.
  rmSync(output, { force: true })
  execFileSync('/usr/bin/zip', ['-qry', output, 'Payload', '-x', '*.DS_Store'], { cwd: staging })
  execFileSync('/usr/bin/unzip', ['-tq', output], { stdio: 'pipe' })
  copyFileSync(join(dirname(app), 'BobMobile.build-info.json'), output.replace(/\.ipa$/, '.build-info.json'))
  console.log(`Packaged unsigned iPhoneOS app: ${output}`)
} finally { rmSync(staging, { recursive: true, force: true }) }
