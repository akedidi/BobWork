import assert from 'node:assert/strict'
import {
  DEFAULT_UPDATER_ENDPOINT,
  isBobWorkGhesUpdaterEndpoint,
  resolveUpdaterEndpoint,
} from './updater-endpoint.mjs'

assert.equal(
  DEFAULT_UPDATER_ENDPOINT,
  'https://github.ibm.com/AKedidi/BobWork/releases/latest/download/latest.json',
)
assert.equal(
  resolveUpdaterEndpoint({ explicit: '', serverUrl: '', repository: '' }),
  DEFAULT_UPDATER_ENDPOINT,
)
assert.equal(
  resolveUpdaterEndpoint({
    serverUrl: 'https://github.ibm.com/',
    repository: 'AKedidi/BobWork',
  }),
  DEFAULT_UPDATER_ENDPOINT,
)
assert.equal(
  resolveUpdaterEndpoint({
    explicit: 'https://github.ibm.com/org/BobWork/releases/latest/download/latest.json',
  }),
  'https://github.ibm.com/org/BobWork/releases/latest/download/latest.json',
)
assert.equal(isBobWorkGhesUpdaterEndpoint(DEFAULT_UPDATER_ENDPOINT), true)
assert.equal(isBobWorkGhesUpdaterEndpoint('https://github.com/AKedidi/BobWork/releases/latest/download/latest.json'), false)
assert.equal(isBobWorkGhesUpdaterEndpoint('https://releases.bobwork.app/latest.json'), false)

console.log('updater-endpoint.mjs ok')
