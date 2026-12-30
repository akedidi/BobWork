#!/usr/bin/env node
import { readFileSync, existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import {
  isBobWorkGhesUpdaterEndpoint,
  resolveUpdaterEndpoint,
} from './updater-endpoint.mjs'

const tauriDir = fileURLToPath(new URL('../src-tauri/', import.meta.url))
const readJson = name => JSON.parse(readFileSync(new URL(name, `file://${tauriDir}`), 'utf8'))
const expectedEndpoint = resolveUpdaterEndpoint()
const base = readJson('tauri.conf.json')
const updater = base.plugins?.updater

if (!updater?.pubkey?.trim()) throw new Error('The production updater public key is empty')
if (!updater.endpoints?.some(isBobWorkGhesUpdaterEndpoint)) {
  throw new Error(
    'The production updater endpoint must target github.ibm.com BobWork releases/latest/download/latest.json',
  )
}
if (!isBobWorkGhesUpdaterEndpoint(expectedEndpoint)) {
  throw new Error(`Resolved updater endpoint is invalid: ${expectedEndpoint}`)
}

const releasePath = new URL('tauri.release.conf.json', `file://${tauriDir}`)
if (existsSync(releasePath)) {
  const release = JSON.parse(readFileSync(releasePath, 'utf8'))
  if (release.plugins?.updater?.pubkey !== updater.pubkey) {
    throw new Error('Base and release updater public keys differ')
  }
  if (release.bundle?.createUpdaterArtifacts !== true) {
    throw new Error('The release config must create signed updater artifacts')
  }
  const releaseEndpoints = release.plugins?.updater?.endpoints ?? []
  if (!releaseEndpoints.every(isBobWorkGhesUpdaterEndpoint)) {
    throw new Error('Release updater endpoints must target github.ibm.com BobWork releases')
  }
}

console.log(`Updater configuration verified (${expectedEndpoint})`)
