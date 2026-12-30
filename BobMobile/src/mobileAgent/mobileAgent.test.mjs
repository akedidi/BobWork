import test from 'node:test'
import assert from 'node:assert/strict'
import http from 'node:http'
import { once } from 'node:events'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { DEFAULT_CONFIG, MobileAgentError, MobileBobClient, readCompletionStream, selectProfile, validateConfig } from './client.ts'
import { closePendingTools, MAX_AGENT_TURNS, recoverConversation, runMobileAgent } from './engine.ts'
import { MobileHistory } from './history.ts'
import { executeMobileTool, MAX_FILE_BYTES, mobileTools, workspacePath } from './tools.ts'
import { newConversation } from './types.ts'
import { mobileCopy, mobileErrorText } from './copy.ts'
import { isMobileAgentLink } from './navigation.ts'

const config = { ...DEFAULT_CONFIG, apiKey: 'test-key-not-a-secret' }
const usage = { promptTokens: 10, completionTokens: 5 }
const call = (name, args, id = 'call-1') => ({ id, type: 'function', function: { name, arguments: JSON.stringify(args) } })
const answer = (content = 'Done', calls) => ({ message: { role: 'assistant', content, ...(calls ? { tool_calls: calls } : {}) }, usage, finishReason: calls?.length ? 'tool_calls' : 'stop' })
const profile = { instances: [{ instance_id: 'instance-1', instance_status: 'active', teams: [{ id: 'team-1' }] }] }
const json = (value, status = 200) => new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } })
const frame = value => `data: ${JSON.stringify(value)}\n\n`
const wireAnswer = content => ({ choices: [{ message: { role: 'assistant', content }, finish_reason: 'stop' }], usage: { prompt_tokens: 10, completion_tokens: 5 } })

function memoryEnvironment(overrides = {}) {
  const files = new Map()
  return {
    files,
    workspace: {
      list: async () => [...files.keys()].map(name => ({ name, directory: false })),
      read: async name => { if (!files.has(name)) throw new Error('missing'); return files.get(name) },
      write: async (name, content) => { files.set(name, content) },
    },
    approve: async () => true,
    ...overrides,
  }
}

async function run(client, environment = memoryEnvironment(), extra = {}) {
  return runMobileAgent({ client, environment, conversation: newConversation(), prompt: 'Create a file', signal: new AbortController().signal, onUpdate() {}, ...extra })
}

test('real HTTP/SSE exchange runs a file tool, returns its result to the model, and saves recoverable history', async t => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'bob-mobile-agent-'))
  t.after(() => fs.rm(directory, { recursive: true, force: true }))
  const requests = []
  const server = http.createServer(async (req, res) => {
    try {
      assert.equal(req.headers.authorization, 'apikey test-key-not-a-secret')
      assert.equal(req.headers['user-agent'], 'bob-mobile/0.1.0')
      assert.equal(req.headers['x-platform-name'], 'bob-mobile')
      if (req.url === '/admin/v1/profile') { res.setHeader('Content-Type', 'application/json'); res.end(JSON.stringify(profile)); return }
      assert.equal(req.url, '/inference/v1/chat/completions')
      assert.equal(req.headers['x-team-id'], 'team-1')
      assert.equal(req.headers['x-instance-id'], 'instance-1')
      let raw = ''; for await (const chunk of req) raw += chunk
      const body = JSON.parse(raw); requests.push(body)
      assert.equal(body.stream, true)
      assert.equal(body.model, 'premium-ide')
      res.setHeader('Content-Type', 'text/event-stream')
      if (requests.length === 1) {
        res.write(frame({ choices: [{ delta: { tool_calls: [{ index: 0, id: 'tool-live', type: 'function', function: { name: 'write_file', arguments: '{"path":"résumé.md",' } }] } }] }))
        res.write(frame({ choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: '"content":"Bonjour 👋"}' } }] }, finish_reason: 'tool_calls' }] }))
      } else {
        const result = body.messages.at(-1)
        assert.equal(result.role, 'tool')
        assert.equal(result.tool_call_id, 'tool-live')
        assert.equal(JSON.parse(result.content).written, true)
        assert.equal(await fs.readFile(path.join(directory, 'résumé.md'), 'utf8'), 'Bonjour 👋')
        res.write(frame({ choices: [{ delta: { content: 'Le fichier résumé.md est prêt.' }, finish_reason: 'stop' }] }))
      }
      res.write(frame({ choices: [], usage: { prompt_tokens: 10, completion_tokens: 5 } }))
      res.end('data: [DONE]\n\n')
    } catch (error) { res.statusCode = 500; res.end(JSON.stringify({ error: String(error) })) }
  })
  server.listen(0, '127.0.0.1'); await once(server, 'listening')
  t.after(() => new Promise(resolve => { server.closeAllConnections(); server.close(resolve) }))
  const port = server.address().port
  const client = new MobileBobClient(config, (url, init) => fetch(`http://127.0.0.1:${port}${new URL(url).pathname}`, init))
  const approvals = []
  const environment = {
    workspace: { list: async () => [], read: name => fs.readFile(path.join(directory, name), 'utf8'), write: (name, content) => fs.writeFile(path.join(directory, name), content) },
    approve: async request => { approvals.push(request); return true },
  }
  const history = new MobileHistory({ read: async name => fs.readFile(path.join(directory, name), 'utf8').catch(() => null), write: (name, content) => fs.writeFile(path.join(directory, name), content) })
  await history.load()
  const result = await run(client, environment, { checkpoint: conversation => history.save([conversation]) })
  assert.equal(result.state, 'completed')
  assert.equal(requests.length, 2)
  assert.deepEqual(approvals, [{ name: 'write_file', path: 'résumé.md', content: 'Bonjour 👋' }])
  assert.equal(result.messages.at(-1).content, 'Le fichier résumé.md est prêt.')
  assert.deepEqual(result.usage, { promptTokens: 20, completionTokens: 10 })
  const restored = await new MobileHistory({ read: async name => fs.readFile(path.join(directory, name), 'utf8').catch(() => null), write: async () => {} }).load()
  assert.deepEqual(restored, [JSON.parse(JSON.stringify(result))])
})

test('SSE parser handles byte-split UTF-8, CRLF, comment frames and streaming tool arguments', async () => {
  const text = ': keepalive\r\n\r\n' + frame({ choices: [{ delta: { content: 'été 👋' } }] }).replaceAll('\n', '\r\n')
    + frame({ choices: [{ delta: { tool_calls: [{ index: 0, id: 'a', function: { name: 'read_file', arguments: '{"pa' } }] } }] })
    + frame({ choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: 'th":"a.txt"}' } }] }, finish_reason: 'tool_calls' }] }) + 'data: [DONE]\n\n'
  const bytes = new TextEncoder().encode(text)
  const response = new Response(new ReadableStream({ start(controller) { for (const byte of bytes) controller.enqueue(Uint8Array.of(byte)); controller.close() } }))
  let draft = ''
  const result = await readCompletionStream(response, text => { draft += text })
  assert.equal(draft, 'été 👋')
  assert.deepEqual(result.message.tool_calls, [call('read_file', { path: 'a.txt' }, 'a')])
})

test('a truncated model stream cannot execute its partial file write', async () => {
  const env = memoryEnvironment()
  const client = new MobileBobClient(config, async url => url.endsWith('/profile') ? json(profile) : new Response(frame({ choices: [{ delta: { tool_calls: [{ index: 0, id: 'bad', function: { name: 'write_file', arguments: '{"path":"a.txt","content":"partial"}' } }] } }] }), { headers: { 'Content-Type': 'text/event-stream' } }))
  const result = await run(client, env)
  assert.equal(result.error, 'invalid-response')
  assert.equal(env.files.size, 0)
})

test('denied file writes return an error to the model without writing', async () => {
  const env = memoryEnvironment({ approve: async () => false })
  let turns = 0
  const result = await run({ complete: async messages => {
    if (turns++ === 0) return answer(null, [call('write_file', { path: 'a.txt', content: 'new' })])
    assert.equal(JSON.parse(messages.at(-1).content).error, 'user-denied')
    return answer('The write was rejected.')
  } }, env)
  assert.equal(result.state, 'completed')
  assert.equal(env.files.size, 0)
})

test('read-only modes reject an unsolicited write even when a model requests it', async () => {
  for (const mode of ['ask', 'plan']) {
    let approved = false, turns = 0
    const env = memoryEnvironment({ approve: async () => { approved = true; return true } })
    const result = await run({ complete: async () => turns++ === 0 ? answer(null, [call('write_file', { path: 'x', content: 'bad' })]) : answer('Read only') }, env, { conversation: newConversation(mode) })
    assert.equal(result.state, 'completed')
    assert.equal(approved, false)
    assert.equal(env.files.size, 0)
    assert.equal(mobileTools(mode).some(t => t.function.name === 'write_file'), false)
  }
})

test('cancellation at approval cannot perform the write and closes pending tool IDs', async () => {
  const controller = new AbortController()
  const env = memoryEnvironment({ approve: async () => { controller.abort(); return true } })
  const result = await run({ complete: async () => answer(null, [call('write_file', { path: 'x', content: 'bad' })]) }, env, { signal: controller.signal })
  assert.equal(result.state, 'interrupted')
  assert.equal(result.error, 'cancelled')
  assert.equal(env.files.size, 0)
  assert.equal(result.messages.at(-1).tool_call_id, 'call-1')
  assert.equal(JSON.parse(result.messages.at(-1).content).error, 'cancelled')
})

test('a process restart closes all unanswered tools before another user turn', () => {
  const c = newConversation()
  c.state = 'running'
  c.messages = [answer(null, [call('get_current_time', {}, 'a'), call('list_files', {}, 'b')]).message, { role: 'tool', tool_call_id: 'a', content: '{}' }]
  const recovered = recoverConversation(c)
  assert.equal(recovered.state, 'interrupted')
  assert.equal(recovered.messages.at(-1).tool_call_id, 'b')
  assert.equal(recovered.messages.filter(m => m.tool_call_id === 'a').length, 1)
  assert.deepEqual(closePendingTools(recovered.messages, 'again'), recovered.messages)
})

test('a failed initial checkpoint prevents model calls and file operations', async () => {
  let requests = 0
  const result = await run({ complete: async () => { requests++; return answer() } }, undefined, { checkpoint: async () => { throw new MobileAgentError('storage') } })
  assert.equal(requests, 0)
  assert.equal(result.error, 'storage')
})

test('the agent enforces a turn limit and leaves a resumable tool transcript', async () => {
  let turns = 0
  const result = await run({ complete: async () => answer(null, [call('get_current_time', {}, `call-${++turns}`)]) })
  assert.equal(turns, MAX_AGENT_TURNS)
  assert.equal(result.error, 'turn-limit')
  assert.equal(result.messages.at(-1).role, 'tool')
})

test('an oversized conversation fails before a model request', async () => {
  const c = newConversation(); c.messages.push({ role: 'user', content: 'x'.repeat(120_001) })
  let called = false
  const result = await run({ complete: async () => { called = true; return answer() } }, undefined, { conversation: c })
  assert.equal(called, false)
  assert.equal(result.error, 'context-limit')
})

test('output truncation cannot execute tool calls from the truncated completion', async () => {
  const env = memoryEnvironment()
  const result = await run({ complete: async () => ({ ...answer(null, [call('write_file', { path: 'x', content: 'truncated' })]), finishReason: 'length' }) }, env)
  assert.equal(result.error, 'output-limit')
  assert.equal(env.files.size, 0)
  assert.equal(result.messages.at(-1).role, 'tool')
})

test('workspace paths cannot escape the conversation or use encoded traversal', () => {
  for (const name of ['/etc/passwd', '../a', 'a/../b', '..', '.', 'a//b', 'file:///x', 'a\\b', '%2e%2e/x', 'a/%252e/b', 'a\0b', 'a\nb', ' a', 'a/ b', 'a/']) assert.throws(() => workspacePath(name), name)
  assert.equal(workspacePath('', true), '')
  assert.equal(workspacePath('dossier/résumé été.md'), 'dossier/résumé été.md')
})

test('UTF-8 file limits apply before requesting approval', async () => {
  let approved = false
  const env = memoryEnvironment({ approve: async () => { approved = true; return true } })
  const result = JSON.parse(await executeMobileTool(call('write_file', { path: 'large.txt', content: '👋'.repeat(MAX_FILE_BYTES / 4 + 1) }), 'agent', env, new AbortController().signal))
  assert.equal(result.error, 'invalid-file-content-or-size')
  assert.equal(approved, false)
})

test('model requests for a desktop terminal do not execute anything', async () => {
  const result = await executeMobileTool(call('execute_command', { command: 'ls' }), 'agent', memoryEnvironment(), new AbortController().signal)
  assert.equal(JSON.parse(result).error, 'tool-unavailable-on-phone')
})

test('Cloudflare HTML is reported safely and a successful profile does not pass the model test', async () => {
  const client = new MobileBobClient(config, async url => url.endsWith('/profile') ? json(profile) : new Response('<html>Cloudflare secret-value</html>', { status: 403, headers: { 'Content-Type': 'text/html' } }))
  await assert.rejects(client.verify(new AbortController().signal), error => error.code === 'gateway-blocked' && !error.message.includes('secret-value'))
})

test('inference-only keys may continue when the administration API denies access', async () => {
  const client = new MobileBobClient(config, async url => url.endsWith('/profile') ? json({}, 403) : json(wireAnswer('OK')))
  await client.verify(new AbortController().signal)
})

test('JSON completions, usage and explicit team selection are supported', async () => {
  const client = new MobileBobClient({ ...config, teamId: 'team-1' }, async (url, init) => {
    if (url.endsWith('/profile')) return json(profile)
    assert.equal(init.headers['x-team-id'], 'team-1')
    return json(wireAnswer('OK'))
  })
  const result = await client.complete([{ role: 'user', content: 'Hello' }], [], new AbortController().signal, () => {})
  assert.equal(result.message.content, 'OK')
  assert.deepEqual(result.usage, { ...usage, reported: true })
  assert.throws(() => selectProfile(profile, { ...config, teamId: 'unknown' }), error => error.code === 'profile-unavailable')
})

test('regional profile data cannot redirect credentials outside IBM', async () => {
  const urls = []
  const client = new MobileBobClient(config, async url => { urls.push(url); return url.endsWith('/profile') ? json({ instances: [{ ...profile.instances[0], region_domain: 'steal.example.org' }] }) : json(wireAnswer('OK')) })
  await client.verify(new AbortController().signal)
  assert.equal(new URL(urls.at(-1)).origin, config.gatewayUrl)
})

test('missing or invalid token counts remain unreported instead of appearing as measured zero', async () => {
  for (const counts of [undefined, { prompt_tokens: -1, completion_tokens: 3 }, { prompt_tokens: 2, completion_tokens: 1e400 }]) {
    const client = new MobileBobClient(config, async url => url.endsWith('/profile') ? json(profile) : json({ ...wireAnswer('OK'), usage: counts }))
    const result = await client.complete([{ role: 'user', content: 'Hello' }], [], new AbortController().signal, () => {})
    assert.equal(result.usage.reported, false)
  }
})

test('invalid tool-call IDs and malformed JSON cannot reach tool execution', async () => {
  const client = new MobileBobClient(config, async url => url.endsWith('/profile') ? json(profile) : json({ choices: [{ message: { tool_calls: [{ function: { name: 'write_file', arguments: '{}' } }] }, finish_reason: 'tool_calls' }] }))
  const result = await run(client)
  assert.equal(result.error, 'invalid-response')
  const result2 = await executeMobileTool({ ...call('read_file', {}), function: { name: 'read_file', arguments: 'invalid' } }, 'agent', memoryEnvironment(), new AbortController().signal)
  assert.equal(JSON.parse(result2).error, 'invalid-tool-arguments')
})

test('configuration rejects plain HTTP, path injection and header newlines', () => {
  for (const input of [{ gatewayUrl: 'http://localhost' }, { gatewayUrl: 'https://a.test/path' }, { gatewayUrl: 'https://user:pw@a.test' }, { apiKey: 'x\r\nX-Extra: bad' }, { apiKey: '' }]) assert.throws(() => validateConfig({ ...config, ...input }), error => error.code === 'invalid-config')
})

test('journal recovers the previous snapshot after an interrupted write', async () => {
  const files = new Map()
  const store = new MobileHistory({ read: async name => files.get(name) ?? null, write: async (name, content) => { files.set(name, content) } })
  await store.load()
  const first = newConversation()
  await store.save([first])
  await store.save([{ ...first, title: 'new' }])
  files.set('history-0.json', '{"version":1,"revision":2,"conversations":[')
  const recovered = await new MobileHistory({ read: async name => files.get(name) ?? null, write: async () => {} }).load()
  assert.equal(recovered[0].title, '')
})

test('concurrent history saves are ordered and a failed save does not poison the queue', async () => {
  const files = new Map(); let shouldFail = true
  const store = new MobileHistory({ read: async name => files.get(name) ?? null, write: async (name, text) => { if (shouldFail) { shouldFail = false; throw new Error('disk full') }; files.set(name, text) } })
  await store.load()
  const c = newConversation()
  const first = store.save([{ ...c, title: 'one' }])
  const second = store.save([{ ...c, title: 'two' }])
  await assert.rejects(first); await second
  assert.equal((await store.load())[0].title, 'two')
})

test('corrupt history is surfaced instead of silently replacing user data', async () => {
  const store = new MobileHistory({ read: async () => '{broken', write: async () => assert.fail('must not write') })
  await assert.rejects(store.load(), error => error.code === 'storage')
})

test('mobile labels and error messages are available in all supported languages', () => {
  const keys = Object.keys(mobileCopy('fr')).sort()
  for (const lang of ['fr', 'en', 'es']) {
    assert.deepEqual(Object.keys(mobileCopy(lang)).sort(), keys)
    assert.ok(Object.values(mobileCopy(lang)).every(Boolean))
    assert.ok(mobileErrorText(lang, 'gateway-blocked').includes('403'))
  }
})

test('mobile navigation accepts only the intended app link and never imports URL credentials', () => {
  assert.equal(isMobileAgentLink('bobmobile://mobile'), true)
  assert.equal(isMobileAgentLink('bobmobile://mobile/'), true)
  for (const url of [null, '', 'https://mobile', 'bobmobile://other', 'bobmobile://user:password@mobile', 'bobmobile://mobile?key=secret', 'bobmobile://mobile#token=secret', 'bobmobile://mobile/file.txt']) assert.equal(isMobileAgentLink(url), false)
})
