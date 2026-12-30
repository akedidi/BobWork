import test from 'node:test'
import assert from 'node:assert/strict'
import { DEFAULT_CONFIG, DEFAULT_ICA_CONFIG, MobileBobClient, configProvider, validateConfig, completionTokenParameter } from './client.ts'
import { MobileConfigStore, MOBILE_CONFIG_KEY } from './configStore.ts'
import { providerCopy } from './providerCopy.ts'
import { runMobileAgent } from './engine.ts'
import { newConversation } from './types.ts'
import { installRuntimeCompatibility } from './runtimeCompatibility.ts'
import { Annotation, StateGraph, START, END } from '@langchain/langgraph/web'

const config = { ...DEFAULT_ICA_CONFIG, apiKey: 'test-only-ica-key' }
const json = (data, status = 200) => new Response(JSON.stringify(data), { status, headers: { 'Content-Type': 'application/json' } })
const signal = () => new AbortController().signal

test('ICA uses Bearer authentication, lists actual models and never probes Bob administration', async () => {
  const requests = []
  const client = new MobileBobClient(config, async (url, init) => {
    requests.push(url)
    assert.equal(init.headers.Authorization, 'Bearer test-only-ica-key')
    assert.equal(init.headers['x-team-id'], undefined)
    assert.equal(init.redirect, 'error')
    if (url.endsWith('/models')) return json({ data: [{ id: 'z-model' }, { id: 'a-model' }, { id: 'z-model' }, { id: '' }] })
    assert.equal(url, 'https://api.servicesessentials.ibm.com/v1/chat/completions')
    const body = JSON.parse(init.body)
    assert.equal(body.model, config.model)
    assert.equal(body.max_tokens, 4096)
    assert.equal(body.parallel_tool_calls, undefined)
    return json({ choices: [{ message: { content: 'ICA fonctionne' }, finish_reason: 'stop' }], usage: { prompt_tokens: 11, completion_tokens: 3 } })
  })
  assert.deepEqual(await client.listModels(signal()), ['a-model', 'z-model'])
  let text = ''
  const answer = await client.complete([{ role: 'user', content: 'Bonjour' }], [], signal(), part => { text += part })
  assert.equal(text, 'ICA fonctionne')
  assert.equal(answer.usage.promptTokens, 11)
  assert.equal(requests.length, 2)
})

test('ICA normalizes its API base while legacy Bob configurations keep the original protocol', () => {
  assert.equal(validateConfig({ ...config, gatewayUrl: config.gatewayUrl + '/' }).gatewayUrl, config.gatewayUrl)
  assert.equal(configProvider({ ...config, provider: undefined }), 'ica')
  assert.equal(configProvider({ ...DEFAULT_CONFIG, apiKey: 'test-key' }), 'bob')
  for (const gatewayUrl of ['http://example.com/v1', 'https://a:b@example.com/v1', 'https://example.com/v1?key=bad']) {
    assert.throws(() => validateConfig({ ...config, gatewayUrl }), { code: 'invalid-config' })
  }
  assert.throws(() => validateConfig({ ...config, provider: 'unknown' }), { code: 'invalid-config' })
})

test('ICA reasoning models use the completion token field without retrying a rejected request', async () => {
  for (const model of ['gpt-5.1', 'gpt-6.1-sol', 'o3-mini']) assert.equal(completionTokenParameter(model), 'max_completion_tokens')
  for (const model of ['gemini-3.5-flash', 'claude-sonnet-5-5', 'ibm/granite-4-h-small']) assert.equal(completionTokenParameter(model), 'max_tokens')
  const client = new MobileBobClient({ ...config, model: 'gpt-6.1-sol' }, async (_url, init) => {
    const body = JSON.parse(init.body)
    assert.equal(body.max_completion_tokens, 4096)
    assert.equal(body.max_tokens, undefined)
    return json({ choices: [{ message: { content: 'OK' }, finish_reason: 'stop' }] })
  })
  await client.verify(signal())
})

test('ICA rejects an invalid catalogue and reports rejected credentials without server body or key', async () => {
  const malformed = new MobileBobClient(config, async () => json({ data: [] }))
  await assert.rejects(malformed.listModels(signal()), { code: 'invalid-response' })
  const rejected = new MobileBobClient(config, async () => json({ error: 'untrusted server body' }, 401))
  await assert.rejects(rejected.verify(signal()), error => error.code === 'authentication' && !error.message.includes(config.apiKey) && !error.message.includes('untrusted'))
})

test('secure profiles preserve a legacy Bob key when saving ICA and permit switching back', async () => {
  const legacy = { ...DEFAULT_CONFIG, apiKey: 'test-bob-key', model: 'premium-ide' }
  const files = new Map([[MOBILE_CONFIG_KEY, JSON.stringify(legacy)]])
  const storage = { getItemAsync: async key => files.get(key) ?? null, setItemAsync: async (key, value) => { files.set(key, value) }, deleteItemAsync: async key => { files.delete(key) } }
  const store = new MobileConfigStore(storage)
  assert.deepEqual(await store.load(), legacy)
  assert.equal(await store.loadProvider('ica'), null)
  await store.save(config)
  assert.deepEqual(await store.load(), config)
  assert.deepEqual(await store.loadProvider('bob'), legacy)
  await store.save(await store.loadProvider('bob'))
  assert.deepEqual(await store.load(), legacy)
  assert.deepEqual(await store.loadProvider('ica'), config)
  await store.forget()
  assert.equal(await store.load(), null)
  assert.equal(await store.loadProvider('bob'), null)
  assert.deepEqual(await store.loadProvider('ica'), config)
})

test('ICA settings have complete labels in all supported languages', () => {
  for (const lang of ['fr', 'en', 'es']) {
    assert.deepEqual(Object.keys(providerCopy(lang)), Object.keys(providerCopy('fr')))
    assert.ok(Object.values(providerCopy(lang)).every(text => text.trim()))
  }
})

test('removing the displayed inactive credential keeps the active provider connected', async () => {
  const files = new Map()
  const store = new MobileConfigStore({ getItemAsync: async key => files.get(key) ?? null, setItemAsync: async (key, value) => { files.set(key, value) }, deleteItemAsync: async key => { files.delete(key) } })
  await store.save({ ...DEFAULT_CONFIG, apiKey: 'test-only-bob-key' })
  await store.save(config)
  await store.forget('bob')
  assert.deepEqual(await store.load(), config)
  assert.equal(await store.loadProvider('bob'), null)
  assert.deepEqual(await store.loadProvider('ica'), config)
})

test('LangGraph cancellation waits for an in-flight file write before releasing the conversation', async () => {
  let started, finishWrite
  const writing = new Promise(resolve => { started = resolve })
  const gate = new Promise(resolve => { finishWrite = resolve })
  const controller = new AbortController()
  let writes = 0, resolved = false
  const run = runMobileAgent({
    conversation: newConversation(), prompt: 'Create a file', signal: controller.signal, onUpdate() {},
    client: { complete: async () => ({ message: { role: 'assistant', content: null, tool_calls: [{ id: 'write', type: 'function', function: { name: 'write_file', arguments: JSON.stringify({ path: 'a.txt', content: 'allowed' }) } }] }, finishReason: 'tool_calls', usage: { promptTokens: 1, completionTokens: 1 } }) },
    environment: { approve: async () => true, workspace: { list: async () => [], read: async () => '', write: async () => { started(); await gate; writes++ } } },
  }).then(result => { resolved = true; return result })
  await writing
  controller.abort()
  await new Promise(resolve => setTimeout(resolve, 10))
  assert.equal(resolved, false)
  finishWrite()
  const result = await run
  assert.equal(result.state, 'interrupted')
  assert.equal(writes, 1)
  assert.equal(result.turns.at(-1).files[0].pending, false)
})

test('the native compatibility layer runs LangGraph when AbortSignal lacks throwIfAborted', async () => {
  const original = Object.getOwnPropertyDescriptor(AbortSignal.prototype, 'throwIfAborted')
  try {
    delete AbortSignal.prototype.throwIfAborted
    installRuntimeCompatibility()
    const state = Annotation.Root({ ok: Annotation() })
    const graph = new StateGraph(state).addNode('check', () => ({ ok: true })).addEdge(START, 'check').addEdge('check', END).compile()
    assert.deepEqual(await graph.invoke({ ok: false }, { callbacks: [] }), { ok: true })
    const controller = new AbortController()
    controller.signal.throwIfAborted()
    const reason = new Error('cancelled')
    controller.abort(reason)
    assert.throws(() => controller.signal.throwIfAborted(), error => error === reason)
  } finally { if (original) Object.defineProperty(AbortSignal.prototype, 'throwIfAborted', original) }
})
