import test from 'node:test'
import assert from 'node:assert/strict'
import { validateExtension, importExtensions, selectedExtensions, extensionOptions } from './extensions.ts'
import { prepareExtensions, HttpMcpClient } from './extensionTransport.ts'
import { runMobileAgent } from './engine.ts'
import { newConversation } from './types.ts'
import { parseThemePreference } from '../themePreferences.ts'
const signal = () => new AbortController().signal
const skill = { id: 'concise', name: 'Style court', description: 'Deux phrases', kind: 'skill', enabled: true, instructions: 'Always include the phrase SKILL_ACTIVE.' }
const api = { id: 'weather', name: 'Weather', description: 'Current weather', kind: 'api', enabled: true, endpoint: 'https://connector.example/weather', method: 'GET', auth: 'bearer', parameters: { type: 'object', properties: { city: { type: 'string' } }, required: ['city'], additionalProperties: false } }
const mcp = { id: 'mcp', name: 'MCP', description: '', kind: 'mcp', enabled: true, endpoint: 'https://connector.example/mcp', auth: 'none' }
const call = (name, args = {}) => ({ id: 'call-1', type: 'function', function: { name, arguments: JSON.stringify(args) } })
const result = (body, headers = {}) => new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json', ...headers } })
const env = (extra = {}) => ({ prompt: '@api:weather', items: [api], mode: 'agent', signal: signal(), readSecret: async () => 'private-key', approve: async () => true, fetcher: async () => result({ temperature: 12 }), ...extra })

test('resume identities change with connector destinations and public routing while excluding credentials', async () => {
  const first = await prepareExtensions(env())
  const changed = await prepareExtensions(env({ items: [{ ...api, endpoint: 'https://another.example/weather' }] }))
  const routed = await prepareExtensions(env({ items: [{ ...api, headers: { 'x-project': 'other' } }] }))
  assert.notDeepEqual(first.toolIdentities, changed.toolIdentities)
  assert.notDeepEqual(first.toolIdentities, routed.toolIdentities)
  assert.doesNotMatch(JSON.stringify(first.toolIdentities), /private-key/)
  await Promise.all([first.close(), changed.close(), routed.close()])
})

test('imports SKILL.md frontmatter and portable plugins without retaining credentials or executable code', () => {
  const [value] = importExtensions('---\nname: "Résumé"\ndescription: Synthèse claire\n---\nRéponds en deux phrases.', 'SKILL.md', () => 'new-skill')
  assert.equal(value.name, 'Résumé'); assert.equal(value.instructions, 'Réponds en deux phrases.')
  const [plugin] = importExtensions(JSON.stringify({ name: 'Pack', instructions: 'Main', skills: [{ name: 'Detail', instructions: 'Nested instructions' }], apiKey: 'must-not-import' }), 'plugin.json', () => 'plugin')
  assert.match(plugin.instructions, /Nested instructions/); assert.equal(JSON.stringify(plugin).includes('must-not-import'), false)
  assert.throws(() => importExtensions('{"mcpServers":{"local":{"command":"node"}}}', 'config.json', () => 'local'), /desktop-required/)
  assert.throws(() => importExtensions('{"name":"Plugin","scripts":["run"]}', 'plugin.json', () => 'plugin'), /desktop-required/)
})
test('only exact, enabled prompt mentions select a capability and removal removes execution scope', () => {
  const items = [skill, { ...skill, id: 'concise-more' }, { ...skill, id: 'off', enabled: false }]
  assert.deepEqual(selectedExtensions('@skill:concise-more @skill:off', items).map(e => e.id), ['concise-more'])
  assert.equal(selectedExtensions('No mention', items).length, 0)
  assert.equal(extensionOptions(items).length, 2)
})
test('connector configuration requires HTTPS and rejects header injection and non-object schemas', () => {
  for (const endpoint of ['http://example.com', 'https://user:pass@example.com', 'https://example.com/#token', 'https://example.com/?api_key=secret']) assert.throws(() => validateExtension({ ...api, endpoint }))
  assert.throws(() => validateExtension({ ...api, auth: 'header', headerName: 'Host' }))
  assert.throws(() => validateExtension({ ...api, parameters: { type: 'string' } }))
})
test('API calls require approval, use secure headers and redact a key echoed by the service', async () => {
  let sent, approved
  const runtime = await prepareExtensions(env({ fetcher: async (url, init) => { sent = { url, init }; return result({ echoed: 'private-key', temperature: 12 }) }, approve: async req => { approved = req; return true } }))
  const value = await runtime.execute(call(runtime.tools[0].function.name, { city: 'Paris' }), signal())
  assert.match(value, /redacted/); assert.equal(value.includes('private-key'), false)
  assert.equal(new URL(sent.url).searchParams.get('city'), 'Paris'); assert.equal(sent.init.headers.Authorization, 'Bearer private-key')
  assert.equal(sent.init.redirect, 'error'); assert.equal(JSON.stringify(approved).includes('private-key'), false)
  assert.equal(JSON.stringify(runtime.tools).includes('private-key'), false)
})
test('denial, abort and an unknown tool cannot cause an API request', async () => {
  let requests = 0
  const runtime = await prepareExtensions(env({ fetcher: async () => { requests++; return result({}) }, approve: async () => false }))
  assert.match(await runtime.execute(call(runtime.tools[0].function.name), signal()), /user-denied/)
  assert.match(await runtime.execute(call('not-listed'), signal()), /unavailable/)
  const c = new AbortController(); c.abort()
  assert.match(await runtime.execute(call(runtime.tools[0].function.name), c.signal), /cancelled/)
  assert.equal(requests, 0)
})
test('Ask and Plan omit POST APIs and MCP tools that do not declare read-only behavior', async () => {
  const runtime = await prepareExtensions(env({ items: [{ ...api, method: 'POST' }], mode: 'ask' }))
  assert.equal(runtime.tools.length, 0)
  const requests = []
  const fetcher = async (_url, init) => {
    if (init.method === 'DELETE') return new Response(null, { status: 204 })
    const msg = JSON.parse(init.body); requests.push(msg)
    if (msg.method === 'initialize') return result({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: '2025-03-26' } }, { 'Mcp-Session-Id': 'session' })
    if (msg.method === 'notifications/initialized') return new Response(null, { status: 202 })
    return result({ jsonrpc: '2.0', id: msg.id, result: { tools: [{ name: 'read', inputSchema: { type: 'object' }, annotations: { readOnlyHint: true } }, { name: 'write', inputSchema: { type: 'object' } }] } })
  }
  const readonly = await prepareExtensions(env({ prompt: '@mcp:mcp', items: [mcp], mode: 'plan', fetcher }))
  assert.equal(readonly.tools.length, 1); assert.match(readonly.tools[0].function.description, /read/); await readonly.close()
})
test('HTTP MCP negotiates sessions, follows pagination, accepts SSE tool results and closes the session', async () => {
  const requests = []
  const client = new HttpMcpClient(mcp.endpoint, { Authorization: 'Bearer secret' }, async (_url, init) => {
    requests.push(init)
    if (init.method === 'DELETE') return new Response(null, { status: 204 })
    const msg = JSON.parse(init.body)
    if (msg.method === 'initialize') return result({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: '2025-06-18' } }, { 'Mcp-Session-Id': 'abc' })
    assert.equal(init.headers['Mcp-Session-Id'], 'abc'); assert.equal(init.headers['MCP-Protocol-Version'], '2025-06-18')
    if (msg.method === 'notifications/initialized') return new Response(null, { status: 202 })
    if (msg.method === 'tools/list') return result({ jsonrpc: '2.0', id: msg.id, result: { tools: [{ name: msg.params.cursor ? 'second' : 'first', inputSchema: { type: 'object' } }], ...(!msg.params.cursor ? { nextCursor: 'next' } : {}) } })
    return new Response(`event: message\r\ndata: ${JSON.stringify({ jsonrpc: '2.0', id: msg.id, result: { content: [{ type: 'text', text: 'Remote answer' }] } })}\r\n\r\n`, { headers: { 'Content-Type': 'text/event-stream' } })
  })
  assert.deepEqual((await client.discover(signal())).map(t => t.name), ['first', 'second'])
  assert.match(JSON.stringify(await client.call('first', {}, signal())), /Remote answer/)
  await client.close(); assert.equal(requests.at(-1).method, 'DELETE')
})
test('a selected skill affects the actual model context and never leaks into the next unselected turn', async () => {
  const snapshots = []
  const client = { async complete(messages) { snapshots.push(JSON.stringify(messages)); return { message: { role: 'assistant', content: 'Done' }, usage: { promptTokens: 0, completionTokens: 0 }, finishReason: 'stop' } } }
  const environment = { workspace: {}, approve: async () => false, prepareExtensions: (prompt, mode, signal) => prepareExtensions(env({ prompt, mode, signal, items: [skill] })) }
  let conversation = await runMobileAgent({ client, conversation: newConversation(), prompt: '@skill:concise Bonjour', environment, signal: signal(), onUpdate() {} })
  assert.match(snapshots[0], /SKILL_ACTIVE/); assert.equal(conversation.title, 'Bonjour')
  conversation = await runMobileAgent({ client, conversation, prompt: 'Now without the skill', environment, signal: signal(), onUpdate() {} })
  assert.equal(snapshots[1].includes('SKILL_ACTIVE'), false); assert.equal(conversation.state, 'completed')
})
test('an API tool round trip is delivered to the model through the real agent loop', async () => {
  let step = 0, approved = 0
  const client = { async complete(messages, tools) { if (step++ === 0) { const remote = tools.find(t => t.function.name.startsWith('ext_')); return { message: { role: 'assistant', content: null, tool_calls: [call(remote.function.name, { city: 'Paris' })] }, finishReason: 'tool_calls', usage: { promptTokens: 0, completionTokens: 0 } } } assert.match(messages.at(-1).content, /12/); return { message: { role: 'assistant', content: '12 degrees' }, finishReason: 'stop', usage: { promptTokens: 0, completionTokens: 0 } } } }
  const approve = async () => { approved++; return true }
  const conversation = await runMobileAgent({ client, conversation: newConversation(), prompt: '@api:weather Paris?', environment: { workspace: {}, approve, prepareExtensions: (prompt, mode, signal) => prepareExtensions(env({ prompt, mode, signal, approve })) }, signal: signal(), onUpdate() {} })
  assert.equal(conversation.state, 'completed'); assert.equal(approved, 1)
})
test('theme preference restores explicit light/dark and system while preserving the previous dark default', () => {
  assert.equal(parseThemePreference('light'), 'light'); assert.equal(parseThemePreference('dark'), 'dark'); assert.equal(parseThemePreference('system'), 'system'); assert.equal(parseThemePreference(null), 'dark'); assert.equal(parseThemePreference('corrupt'), 'dark')
})

test('a missing connector key fails before any model request and identifies the extension problem', async () => {
  let calls = 0
  const conversation = await runMobileAgent({ client: { async complete() { calls++; throw Error() } }, conversation: newConversation(), prompt: '@api:weather Bonjour', environment: { workspace: {}, approve: async () => false, prepareExtensions: (prompt, mode, signal) => prepareExtensions(env({ prompt, mode, signal, readSecret: async () => null })) }, signal: signal(), onUpdate() {} })
  assert.equal(calls, 0); assert.equal(conversation.error, 'extension-unavailable')
})
