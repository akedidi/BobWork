import test from 'node:test'
import assert from 'node:assert/strict'
import { remoteBobBridge } from './remote.ts'
import { mobileBobBridge } from './mobile.ts'
import { BobApi, ApiError } from '../api.ts'
import { newConversation } from '../mobileAgent/types.ts'
import { defaultSessionPolicy } from '../mobileAgent/session.ts'

test('remote operations reuse an opaque job after a network interruption and never repeat installation', async () => {
  let starts = 0, polls = 0
  const api = { bobInstallation: async input => { starts++; assert.equal(input.action, 'install'); assert.ok(input.requestId); return { operationId: 'job-one' } }, bobOperation: async id => { assert.equal(id, 'job-one'); if (!polls++) throw new ApiError('transport-unavailable'); return { state: 'completed', result: {} } } }
  const bridge = remoteBobBridge(api)
  await assert.rejects(bridge.install('install', new AbortController().signal), /transport-unavailable/)
  await bridge.install('install', new AbortController().signal)
  assert.equal(starts, 1); assert.equal(polls, 2)
})
test('two desktops keep jobs and results isolated even with identical conversation identifiers', async () => {
  const api = name => ({ bobReview: async () => ({ operationId: name }), bobOperation: async id => ({ state: 'completed', result: { id, findings: [], files: [{ path: `${name}.ts`, oldText: '', newText: name }], skipped: [], rejectedFindings: 0 } }) })
  const a = remoteBobBridge(api('desktop-a'), 'same-conversation'), b = remoteBobBridge(api('desktop-b'), 'same-conversation')
  const [ra, rb] = await Promise.all([a.review('HEAD', true, new AbortController().signal), b.review('HEAD', true, new AbortController().signal)])
  assert.equal(ra.files[0].path, 'desktop-a.ts'); assert.equal(rb.files[0].path, 'desktop-b.ts')
})
test('mobile API calls use authenticated routes with encoded identities and no IBM secret payload', async () => {
  const old = globalThis.fetch, requests = []
  globalThis.fetch = async (url, init) => { requests.push({ url, init }); return new Response(JSON.stringify(url.includes('restore-preview') ? { id: 'plan', available: true, files: [] } : { operationId: 'j' }), { headers: { 'Content-Type': 'application/json' } }) }
  try {
    const api = new BobApi({ serverUrl: 'https://desktop.example', accessToken: 'pairing-token-fixture' })
    await api.bobReview('conversation/with-space', { requestId: 'r', reference: 'refs/heads/main', includeUncommitted: true })
    await api.bobRestorePreview('c', 'message')
    await api.bobAuthentication({ requestId: 'login', action: 'connect' })
    await api.bobSession('task', { requestId: 'q', text: 'No' })
    assert.match(requests[0].url, /conversation%2Fwith-space\/bob\/review$/)
    for (const request of requests) { assert.equal(request.init.headers.Authorization, 'Bearer pairing-token-fixture'); assert.ok(!request.init.body.includes('apiKey')) }
    assert.deepEqual(JSON.parse(requests[2].init.body), { requestId: 'login', action: 'connect' })
  } finally { globalThis.fetch = old }
})
test('restoration goes through the prepared plan and only updates UI after the server confirms', async () => {
  let refreshed = false
  const api = { bobRestore: async (cid, plan) => { assert.equal(cid, 'c'); assert.equal(plan, 'prepared-plan'); return { draft: 'Original prompt' } } }
  const bridge = remoteBobBridge(api, 'c', async draft => { refreshed = draft === 'Original prompt' })
  await bridge.restore('prepared-plan', new AbortController().signal); assert.equal(refreshed, true)
})
test('autonomous capabilities do not pretend to install Bob Shell, run ACP, or share Mac credentials', async () => {
  const c = newConversation()
  const bridge = mobileBobBridge({ version: '0.1.0', conversation: () => c, configured: () => true, client: () => { throw new Error('not needed') }, workspace: () => ({}), restoration: () => ({}), loadPolicy: async () => defaultSessionPolicy(), savePolicy: async () => {}, persist: async () => {}, restored() {} })
  const status = await bridge.status(false, new AbortController().signal)
  assert.equal(status.kind, 'mobile'); assert.equal(status.features.nativeAuth, false); assert.equal(status.features.sessionMode, false); assert.equal(status.canInstall, false); assert.equal(status.availableVersion, null)
  assert.equal(bridge.install, undefined); assert.equal(bridge.authenticate, undefined)
})

test('a missing job after desktop restart is reported without repeating the operation automatically', async () => {
  let starts = 0
  const api = { bobInstallation: async () => { starts++; return { operationId: 'old-job' } }, bobOperation: async () => { throw new ApiError('not-found', 404) } }
  await assert.rejects(remoteBobBridge(api).install('install', new AbortController().signal), /bob-operation-status-unavailable/)
  assert.equal(starts, 1)
})
test('official version changes refresh the remote command catalog callback', async () => {
  let refreshed = 0
  const api = { bobInstallation: async () => ({ operationId: 'j' }), bobOperation: async () => ({ state: 'completed', result: {} }) }
  await remoteBobBridge(api, undefined, undefined, async () => { refreshed++ }).install('rollback', new AbortController().signal)
  assert.equal(refreshed, 1)
})

test('connected status retains detected protection limits and the precise automation authentication issue', async () => {
  const api = { bobFeatures: async check => {
    assert.equal(check, true)
    return { installation: { installedVersion: '2.2.0', availableVersion: '2.2.0', previousVersion: '2.0.7', rollbackAvailable: true, canManage: true }, authentication: { native: { state: 'authenticated' }, automationReady: false, automationIssue: 'Clé API absente du coffre du Mac.' }, interactiveTransport: 'acp', automationTransport: 'run', features: { review: true, restore: true, commandSecurity: true, nativeSandbox: false, sessionResume: true, nativeAuth: true } }
  } }
  const status = await remoteBobBridge(api).status(true, new AbortController().signal)
  assert.equal(status.features.nativeSandbox, false)
  assert.equal(status.features.commandSecurity, true)
  assert.equal(status.features.review, false)
  assert.equal(status.authenticated, 'authenticated')
  assert.equal(status.automationReady, false)
  assert.equal(status.note, 'Clé API absente du coffre du Mac.')
})
