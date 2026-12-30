import test from 'node:test'
import assert from 'node:assert/strict'
import { defaultSessionPolicy, effectiveSessionPolicy, sessionPolicy, MobileRestoreService, reviewMobileChanges, claimSession, validSessionState } from './session.ts'
import { SessionPolicyStore, SessionStore } from './sessionStore.ts'
import { sessionNetwork } from './sessionNetwork.ts'
import { runMobileAgent, recoverConversation } from './engine.ts'
import { newConversation } from './types.ts'
import { MobileHistory } from './history.ts'
import { MobileAgentError, MobileBobClient, DEFAULT_CONFIG } from './client.ts'
import { measurementRows, publicBobPayload } from '../bob/metrics.ts'

const clone = v => JSON.parse(JSON.stringify(v))
const signal = () => new AbortController().signal
const usage = { promptTokens: 8, completionTokens: 3, reported: true }
const answer = content => ({ message: { role: 'assistant', content }, finishReason: 'stop', usage })
const write = (path, content, id = 'write') => ({ message: { role: 'assistant', content: null, tool_calls: [{ id, type: 'function', function: { name: 'write_file', arguments: JSON.stringify({ path, content }) } }] }, finishReason: 'tool_calls', usage })
function workspace(seed = {}) {
  const files = new Map(Object.entries(seed))
  const io = {
    async list(path) { const prefix = path ? `${path}/` : ''; const entries = new Map(); for (const [name, content] of files) { if (!name.startsWith(prefix)) continue; const relative = name.slice(prefix.length), part = relative.split('/')[0]; entries.set(part, { name: part, directory: relative.includes('/'), size: content.length }) } return [...entries.values()] },
    async read(path) { if (!files.has(path)) throw new Error('missing'); return files.get(path) },
    async write(path, content) { files.set(path, content) }, async remove(path) { files.delete(path) },
  }
  return { files, io }
}
const journal = () => { let saved = null; return { async read() { return clone(saved) }, async write(value) { saved = clone(value) } } }
async function edited(seed = { 'code.txt': 'ORIGINAL\n' }, path = 'code.txt', content = 'CHANGED\n') {
  const ws = workspace(seed), snapshots = []; let calls = 0
  const conversation = await runMobileAgent({ conversation: newConversation(), prompt: 'Edit file', client: { complete: async () => calls++ === 0 ? write(path, content) : answer('Done') }, environment: { workspace: ws.io, approve: async () => true }, signal: signal(), onUpdate() {}, checkpoint: async c => snapshots.push(clone(c)) })
  assert.equal(conversation.state, 'completed')
  return { conversation, ws, snapshots }
}

test('file preimages are durably saved before writes and remain private to the harness', async () => {
  const ws = workspace({ 'code.txt': 'BEFORE' }); let latest, calls = 0
  const raw = ws.io.write
  ws.io.write = async (path, content) => { assert.equal(latest.turns[0].files[0].before, 'BEFORE'); assert.equal(latest.turns[0].files[0].pending, true); await raw(path, content) }
  const result = await runMobileAgent({ conversation: newConversation(), prompt: 'Edit', client: { complete: async messages => { assert.ok(!JSON.stringify(messages).includes('lifecycleRuns')); return calls++ === 0 ? write('code.txt', 'AFTER') : answer('Done') } }, environment: { workspace: ws.io, approve: async () => true }, signal: signal(), onUpdate() {}, checkpoint: async c => { latest = clone(c) } })
  assert.equal(result.turns[0].files[0].pending, false)
  assert.equal(result.turns[0].files[0].before, 'BEFORE')
  assert.equal(result.turns[0].files[0].after, 'AFTER')
})
test('restoration previews exact paths and synchronizes files and conversation while retaining unrelated edits', async () => {
  const { conversation, ws } = await edited(); ws.files.set('personal.txt', 'KEEP')
  const service = new MobileRestoreService(ws.io, journal()), plan = await service.preview(conversation, conversation.turns[0].id)
  assert.deepEqual(plan.files, [{ path: 'code.txt', changeType: 'restore', conflict: false }]); assert.equal(plan.available, true)
  let persisted
  const restored = await service.apply(conversation, plan.id, async c => { persisted = clone(c) })
  assert.equal(ws.files.get('code.txt'), 'ORIGINAL\n'); assert.equal(ws.files.get('personal.txt'), 'KEEP'); assert.equal(restored.messages.length, 0); assert.deepEqual(persisted, clone(restored))
})
test('personal changes block preview and changes after preview block application', async () => {
  const { conversation, ws } = await edited(); const service = new MobileRestoreService(ws.io, journal())
  ws.files.set('code.txt', 'MY PERSONAL EDIT'); const blocked = await service.preview(conversation, conversation.turns[0].id)
  assert.equal(blocked.available, false); assert.equal(blocked.files[0].conflict, true)
  ws.files.set('code.txt', 'CHANGED\n'); const plan = await service.preview(conversation, conversation.turns[0].id)
  ws.files.set('code.txt', 'A LATER PERSONAL EDIT')
  await assert.rejects(service.apply(conversation, plan.id, async () => {}), /manual-file-conflict/)
  assert.equal(ws.files.get('code.txt'), 'A LATER PERSONAL EDIT')
})
test('new files are removed on undo and a failed history save restores the prior file state', async () => {
  const { conversation, ws } = await edited({}, 'new.txt', 'NEW'), store = journal(), service = new MobileRestoreService(ws.io, store)
  const plan = await service.preview(conversation, conversation.turns[0].id); let fail = true
  await assert.rejects(service.apply(conversation, plan.id, async () => { if (fail) { fail = false; throw new Error('disk-full') } }), /disk-full/)
  assert.equal(ws.files.get('new.txt'), 'NEW'); assert.equal(await store.read(), null)
  const next = await service.preview(conversation, conversation.turns[0].id); await service.apply(conversation, next.id, async () => {}); assert.equal(ws.files.has('new.txt'), false)
})
test('pending write intents recognize a write that never occurred without overwriting personal content', async () => {
  const { conversation, ws } = await edited(); const turn = conversation.turns[0]; turn.files[0].pending = true; turn.files[0].previous = 'ORIGINAL\n'; ws.files.set('code.txt', 'ORIGINAL\n')
  const service = new MobileRestoreService(ws.io, journal()), plan = await service.preview(conversation, turn.id)
  assert.equal(plan.available, true); await service.apply(conversation, plan.id, async () => {}); assert.equal(ws.files.get('code.txt'), 'ORIGINAL\n')
})
test('an interrupted restoration rolls back on restart and refuses a personal edit made during interruption', async () => {
  const { conversation, ws } = await edited(), storage = journal()
  const restored = { ...conversation, messages: [], turns: [], state: 'idle' }
  const transaction = { version: 1, state: 'prepared', original: conversation, restored, files: [{ path: 'code.txt', before: 'ORIGINAL\n', after: 'CHANGED\n' }] }
  await storage.write(transaction); ws.files.set('code.txt', 'ORIGINAL\n')
  const service = new MobileRestoreService(ws.io, storage); let saved
  await service.recover(conversation, async c => { saved = c }); assert.equal(ws.files.get('code.txt'), 'CHANGED\n'); assert.equal(saved.messages.length, conversation.messages.length)
  await storage.write(transaction); ws.files.set('code.txt', 'MANUAL')
  await assert.rejects(service.recover(conversation, async () => {}), /manual-file-conflict/); assert.equal(ws.files.get('code.txt'), 'MANUAL')
})
test('project read-only and domain restrictions cannot be widened by conversation settings', async () => {
  const global = defaultSessionPolicy(), project = { ...global, readOnly: true, allowedDomains: ['safe.example'] }, c = { ...global, allowedDomains: ['other.example'] }
  const policy = effectiveSessionPolicy(global, project, c)
  assert.equal(policy.readOnly, true); assert.equal(policy.network, false)
  const ws = workspace(); let calls = 0
  const result = await runMobileAgent({ conversation: { ...newConversation(), sessionPolicy: c }, project: { sessionPolicy: project }, prompt: 'Write', client: { complete: async () => calls++ === 0 ? write('x', 'NO') : answer('Denied') }, environment: { workspace: ws.io, approve: async () => true, policy: global }, signal: signal(), onUpdate() {} })
  assert.equal(ws.files.size, 0); assert.ok(result.activity.some(e => e.eventType === 'protection_error'))
})
test('connector network policy blocks disallowed destinations before credentials or calls reach them', async () => {
  let calls = 0; const denied = []
  const fetcher = sessionNetwork(async () => { calls++; return new Response('OK') }, { ...defaultSessionPolicy(), allowedDomains: ['safe.example'] }, reason => denied.push(reason))
  await assert.rejects(fetcher('https://evil.example/data', { headers: { Authorization: 'private' } }), /project-network-policy/)
  await assert.rejects(fetcher('http://safe.example/data'), /project-network-policy/)
  await fetcher('https://safe.example/data'); assert.equal(calls, 1); assert.deepEqual(denied, ['domain-not-allowed', 'domain-not-allowed'])
})
test('hooks use stable connector ownership, dedupe aliases, persist claims and close once', async () => {
  const ws = workspace(), events = [], checkpoints = [], hook = { id: 'start', event: 'session_start', extensionId: 'service', tool: 'POST', arguments: {} }
  const policy = { ...defaultSessionPolicy(), hooks: [hook, { ...hook, id: 'alias' }, { ...hook, id: 'end', event: 'session_end' }] }
  const result = await runMobileAgent({ conversation: newConversation(), prompt: 'Hello', client: { complete: async () => answer('OK') }, environment: { workspace: ws.io, approve: async () => true, policy, prepareExtensions: async () => ({ instructions: '', tools: [{ type: 'function', function: { name: 'ext_7_api' } }], hookTools: [{ name: 'ext_7_api', extensionId: 'service', action: 'POST' }], execute: async call => { assert.ok(Object.values(checkpoints.at(-1).lifecycleRuns).includes('running')); events.push(call.function.name); return '{"ok":true}' }, close: async () => {} }) }, signal: signal(), onUpdate() {}, checkpoint: async c => checkpoints.push(clone(c)) })
  assert.deepEqual(events, ['ext_7_api', 'ext_7_api']); assert.equal(result.activity.filter(e => e.eventType === 'hook_finished').length, 2); assert.equal(result.activity.filter(e => e.eventType === 'session_closed').length, 1)
  assert.equal(result.metrics.length, 1); assert.equal(result.metrics[0].reportedCost, null); assert.equal(result.metrics[0].reportedDurationMs, null)
})
test('hooks cannot invoke another connector even if its temporary tool index matches', async () => {
  let called = false
  const hook = { id: 'start', event: 'session_start', extensionId: 'expected', tool: 'POST', arguments: {} }
  const result = await runMobileAgent({ conversation: newConversation(), prompt: 'Hi', client: { complete: async () => answer('OK') }, environment: { workspace: workspace().io, approve: async () => true, policy: { ...defaultSessionPolicy(), hooks: [hook] }, prepareExtensions: async () => ({ instructions: '', tools: [{ function: { name: 'ext_0_api' } }], hookTools: [{ name: 'ext_0_api', extensionId: 'other', action: 'POST' }], execute: async () => { called = true; return '{}' }, close: async () => {} }) }, signal: signal(), onUpdate() {} })
  assert.equal(called, false); assert.ok(result.activity.some(e => e.eventType === 'hook_error'))
})
test('Ask and Plan do not execute configured hooks or file writes', async () => {
  for (const mode of ['ask', 'plan']) {
    let hooks = 0
    const result = await runMobileAgent({ conversation: newConversation(mode), prompt: 'Hi', client: { complete: async () => answer('OK') }, environment: { workspace: workspace().io, approve: async () => true, policy: { ...defaultSessionPolicy(), hooks: [{ id: 'h', event: 'session_end', extensionId: 'a', tool: 'POST', arguments: {} }] }, prepareExtensions: async () => ({ instructions: '', tools: [{ function: { name: 'x' } }], hookTools: [{ name: 'x', extensionId: 'a', action: 'POST' }], execute: async () => { hooks++; return '{}' }, close: async () => {} }) }, signal: signal(), onUpdate() {} })
    assert.equal(hooks, 0); assert.ok(result.activity.some(e => e.eventType === 'hook_error'))
  }
})
test('concurrent execution on the same conversation is rejected before any duplicate prompt', async () => {
  const c = newConversation(); let started, finish
  const ready = new Promise(r => { started = r }), pending = new Promise(r => { finish = r })
  const input = { conversation: c, prompt: 'Hi', client: { complete: async () => { started(); await pending; return answer('OK') } }, environment: { workspace: workspace().io, approve: async () => true }, signal: signal(), onUpdate() {} }
  const first = runMobileAgent(input); await ready
  await assert.rejects(runMobileAgent(input), /conversation-running/); finish(); assert.equal((await first).state, 'completed')
})
test('long sessions compact once with one owner and keep visible history intact', async () => {
  const c = { ...newConversation(), messages: Array.from({ length: 6 }, (_, i) => ({ role: i % 2 ? 'assistant' : 'user', content: 'x'.repeat(25000) })) }; let compact = 0, normal = 0
  const result = await runMobileAgent({ conversation: c, prompt: 'Continue', client: { complete: async (messages, tools) => { if (messages[0].content.startsWith('Summarize')) { compact++; return answer('Retained goal') }; normal++; return answer('OK') } }, environment: { workspace: workspace().io, approve: async () => true }, signal: signal(), onUpdate() {} })
  assert.equal(result.state, 'completed'); assert.equal(compact, 1); assert.equal(normal, 1); assert.equal(result.messages.length, 8); assert.equal(result.activity.filter(e => e.eventType === 'compaction_completed').length, 1)
})
test('disabled compaction makes no summary call and remains resumable', async () => {
  const c = { ...newConversation(), messages: Array.from({ length: 6 }, (_, i) => ({ role: i % 2 ? 'assistant' : 'user', content: 'x'.repeat(25000) })) }; let calls = 0
  const result = await runMobileAgent({ conversation: c, prompt: 'Continue', client: { complete: async () => { calls++; return answer('NO') } }, environment: { workspace: workspace().io, approve: async () => true, policy: { ...defaultSessionPolicy(), autoCompact: false } }, signal: signal(), onUpdate() {} })
  assert.equal(result.error, 'context-limit'); assert.equal(calls, 0); assert.equal(result.messages.length, 7)
})
test('review has no mutation tools and findings refer only to real files and valid lines', async () => {
  const { conversation, ws } = await edited(); let toolsReceived
  const client = { complete: async (_messages, tools) => { toolsReceived = tools; return answer(JSON.stringify({ findings: [{ path: 'code.txt', line: 1, severity: 'warning', title: 'Concrete defect', detail: 'Explanation' }] })) } }
  const review = await reviewMobileChanges(conversation, conversation.turns[0].id, client, ws.io, signal())
  assert.deepEqual(toolsReceived, []); assert.equal(review.findings[0].path, 'code.txt'); assert.equal(ws.files.get('code.txt'), 'CHANGED\n')
  await assert.rejects(reviewMobileChanges(conversation, conversation.turns[0].id, { complete: async () => answer('{"findings":[{"path":"../secret","line":1,"severity":"warning","title":"NO","detail":"NO"}]}') }, ws.io, signal()), /invalid-review-location/)
})
test('unknown telemetry remains unavailable and never gains a currency or fabricated duration', () => {
  const fields = measurementRows({ harnessDurationMs: 50, reportedCost: 0.3, currency: 'XXX', tokens: { inputTokens: 0 }, private: 'SECRET' }, 'fr')
  assert.equal(fields.find(([label]) => label === 'Durée fournie par Bob')[1], 'Indisponible'); assert.match(fields.find(([label]) => label === 'Coût fourni par Bob')[1], /unité non précisée/)
  assert.equal(fields.find(([label]) => label === 'Tokens en entrée')[1], '0'); assert.ok(!JSON.stringify(fields).includes('SECRET'))
  assert.deepEqual(publicBobPayload('analysis', { thought: 'PRIVATE' }), undefined)
})
test('policy snapshots recover after a torn write and reject scripts, secrets and invalid domains', async () => {
  const files = new Map(), io = { read: async p => files.get(p) ?? null, write: async (p, s) => { files.set(p, s) } }, store = new SessionPolicyStore(io)
  await store.write(defaultSessionPolicy()); await store.write({ ...defaultSessionPolicy(), readOnly: true }); files.set('session-policy-0.json', '{torn')
  assert.equal((await new SessionPolicyStore(io).load()).readOnly, false)
  assert.throws(() => sessionPolicy({ ...defaultSessionPolicy(), allowedDomains: ['https://bad.example'] }))
  assert.throws(() => sessionPolicy({ ...defaultSessionPolicy(), hooks: [{ id: 'x', event: 'session_end', extensionId: 'a', tool: 'POST', arguments: { Authorization: 'NO' } }] }))
})
test('old histories stay valid and new restore data rejects path traversal and invalid boundaries', () => {
  const old = newConversation(); assert.equal(validSessionState(old), true)
  const invalid = { ...old, messages: [{ role: 'user', content: 'Hi' }], turns: [{ id: 't', messageIndex: 0, files: [{ path: '../outside', before: null, after: 'NO' }] }] }
  assert.equal(validSessionState(invalid), false)
})

test('non-text preimages cannot be overwritten by the text tool and malformed text cannot reach approval', async () => {
  const ws = workspace({ 'image.bin': '\u0000\ufffd' }); let calls = 0
  const result = await runMobileAgent({ conversation: newConversation(), prompt: 'Overwrite', client: { complete: async () => calls++ === 0 ? write('image.bin', 'NO') : answer('Blocked') }, environment: { workspace: ws.io, approve: async () => true }, signal: signal(), onUpdate() {} })
  assert.equal(ws.files.get('image.bin'), '\u0000\ufffd'); assert.ok(result.activity.some(e => e.eventType === 'tool_error'))
  let approval = 0; calls = 0
  await runMobileAgent({ conversation: newConversation(), prompt: 'Write', client: { complete: async () => calls++ === 0 ? write('invalid.txt', '\ud800') : answer('Blocked') }, environment: { workspace: ws.io, approve: async () => { approval++; return true } }, signal: signal(), onUpdate() {} })
  assert.equal(approval, 0); assert.equal(ws.files.has('invalid.txt'), false)
})
