import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import {
  isBobWorkGhesUpdaterEndpoint,
  resolveUpdaterEndpoint,
} from './updater-endpoint.mjs'

const updaterPublicKey = process.env.TAURI_UPDATER_PUBLIC_KEY?.trim()
const signingIdentity = process.env.APPLE_SIGNING_IDENTITY?.trim()
const updaterEndpoint = resolveUpdaterEndpoint()
const supportedAgents = new Set(['bob', 'ica', 'ollama', 'custom'])
const rawAgentSupport = (process.env.BOB_WORK_AGENT_SUPPORT || process.env.VITE_BOB_AGENT_SUPPORT || 'all').trim().toLowerCase()
const configuredAgents = rawAgentSupport === 'all'
  ? [...supportedAgents]
  : rawAgentSupport.split(',').map(value => value.trim()).filter(Boolean)
const invalidAgents = configuredAgents.filter(value => !supportedAgents.has(value))

if (configuredAgents.length === 0 || invalidAgents.length > 0) {
  throw new Error(`BOB_WORK_AGENT_SUPPORT must be "all" or a comma-separated subset of bob, ica, ollama, custom; invalid: ${invalidAgents.join(', ') || '(empty)'}`)
}

if (!updaterPublicKey) {
  throw new Error('TAURI_UPDATER_PUBLIC_KEY is required for a release build')
}
if (!signingIdentity) {
  throw new Error('APPLE_SIGNING_IDENTITY is required for a signed macOS release')
}
if (!isBobWorkGhesUpdaterEndpoint(updaterEndpoint)) {
  throw new Error(
    `Updater endpoint must be a github.ibm.com BobWork release manifest, got ${updaterEndpoint}`,
  )
}

const baseConfigPath = fileURLToPath(new URL('../src-tauri/tauri.conf.json', import.meta.url))
const baseConfig = JSON.parse(readFileSync(baseConfigPath, 'utf8'))
const embeddedPublicKey = baseConfig.plugins?.updater?.pubkey?.trim()
const embeddedEndpoints = baseConfig.plugins?.updater?.endpoints ?? []

if (!embeddedPublicKey || embeddedPublicKey !== updaterPublicKey) {
  throw new Error('TAURI_UPDATER_PUBLIC_KEY must match the key embedded in tauri.conf.json')
}
if (!embeddedEndpoints.some(isBobWorkGhesUpdaterEndpoint)) {
  throw new Error(
    'tauri.conf.json must include a github.ibm.com BobWork releases/latest/download/latest.json endpoint',
  )
}

const config = {
  bundle: {
    createUpdaterArtifacts: true,
    macOS: { signingIdentity },
  },
  plugins: {
    updater: {
      pubkey: updaterPublicKey,
      endpoints: [updaterEndpoint],
    },
  },
}

const output = fileURLToPath(new URL('../src-tauri/tauri.release.conf.json', import.meta.url))
writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`, { mode: 0o600 })
console.log(`Release config created at ${output}`)
console.log(`Updater endpoint: ${updaterEndpoint}`)
console.log(`Agent support: ${rawAgentSupport}`)
