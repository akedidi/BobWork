import test from 'node:test'
import assert from 'node:assert/strict'
import { parseConnectionLink } from '../api.ts'
import { groupConversations } from '../ui/conversationGroups.ts'
import { proCopy } from '../ui/proCopy.ts'
import { DEFAULT_CONFIG, MobileBobClient } from './client.ts'
import { runMobileAgent } from './engine.ts'
import { MobileHistory } from './history.ts'
import { executeMobileTool } from './tools.ts'
import { newConversation } from './types.ts'

const config = { ...DEFAULT_CONFIG, apiKey: 'test-only-key' }
const attachment = { id: 'image-1', name: 'photo.jpg', path: 'image-1.jpg', kind: 'image', mimeType: 'image/jpeg', size: 40 }
const response = value => new Response(JSON.stringify(value), { headers: { 'Content-Type': 'application/json' } })
const result = content => ({ message: { role: 'assistant', content }, finishReason: 'stop', usage: { promptTokens: 10, completionTokens: 3 } })
const environment = { workspace: { list: async () => [], read: async () => '', write: async () => {} }, approve: async () => false }

test('pairing accepts HTTPS and explicit local networks while rejecting URL and header injection', () => {
  for (const link of ['https://bob.example/#token=private-key', 'http://127.0.0.1:8787/#token=test', 'http://192.168.1.10:5200/#token=test', 'http://bob.local:5200/#key=test']) assert.ok(parseConnectionLink(link).accessToken)
  for (const link of ['javascript:alert(1)#token=x', 'file:///etc/passwd#token=x', 'http://public.example/#token=x', 'https://name:password@bob.example/#token=x', 'https://bob.example/#token=a%0Db', 'https://bob.example/\n#token=x']) assert.throws(() => parseConnectionLink(link))
  assert.deepEqual(parseConnectionLink('https://bob.example/base/#token=abc'), { serverUrl: 'https://bob.example/base', accessToken: 'abc' })
})

test('sidebar search, pinned grouping and archives stay independent', () => {
  const now = new Date(2026, 11, 18, 15)
  const rows = [
    { id: 'a', title: 'Budget', preview: 'Compte rendu client', updatedAt: new Date(2026, 11, 18, 10).toISOString(), pinned: true },
    { id: 'b', title: 'Document', updatedAt: new Date(2026, 11, 17, 10).toISOString() },
    { id: 'c', title: 'Archive', updatedAt: now.toISOString(), archived: true },
  ]
  assert.deepEqual(groupConversations(rows, '', false, now).map(group => group.key), ['pinned', 'yesterday'])
  assert.equal(groupConversations(rows, 'CLIENT', false, now)[0].rows[0].id, 'a')
  assert.equal(groupConversations(rows, '', true, now)[0].rows[0].id, 'c')
})

test('image attachments become model image parts without leaking local metadata', async () => {
  let body
  // Inference-scoped profile endpoints may omit the instance list entirely.
  const fetcher = async (url, init) => { if (url.endsWith('/profile')) return response({}); body = JSON.parse(init.body); return response({ choices: [{ message: { content: 'An image' }, finish_reason: 'stop' }] }) }
  const actual = new MobileBobClient(config, fetcher, { resolveImage: async () => 'data:image/jpeg;base64,AA==' })
  await actual.complete([{ role: 'user', content: 'Describe this', userText: 'Describe this', attachments: [attachment] }], [], new AbortController().signal, () => {})
  assert.equal(body.messages[0].content[1].image_url.url, 'data:image/jpeg;base64,AA==')
  assert.equal(body.messages[0].attachments, undefined)
  assert.equal(body.messages[0].userText, undefined)
  assert.equal(body.messages[0].content[0].text, 'Describe this')
})

test('an image-only prompt is accepted and its attachment persists in the transcript', async () => {
  const c = await runMobileAgent({ conversation: newConversation(), client: { complete: async () => result('Image described') }, prompt: '', attachments: [attachment], environment, signal: new AbortController().signal, onUpdate() {} })
  assert.equal(c.state, 'completed')
  assert.equal(c.title, 'photo.jpg')
  assert.deepEqual(c.messages[0].attachments, [attachment])
  assert.equal(c.messages[0].userText, '')
})

test('document references reach the agent while the original prompt stays available for display and editing', async () => {
  const a = { ...attachment, id: 'doc', kind: 'document', mimeType: 'application/pdf', name: 'report.pdf', path: 'report.pdf.txt', truncated: true }
  const c = await runMobileAgent({ conversation: newConversation(), client: { complete: async messages => { assert.match(messages.at(-1).content, /read_file: report.pdf.txt/); return result('Summary') } }, prompt: 'Résume ceci', attachments: [a], environment, signal: new AbortController().signal, onUpdate() {} })
  assert.equal(c.messages[0].userText, 'Résume ceci')
  assert.match(c.messages[0].content, /truncated/)
})

test('partial assistant text survives a cancellation', async () => {
  const controller = new AbortController()
  const c = await runMobileAgent({ conversation: newConversation(), client: { complete: async (_messages, _tools, _signal, onText) => { onText('Début de réponse'); controller.abort(); throw new Error('aborted') } }, prompt: 'Long response', environment, signal: controller.signal, onUpdate() {} })
  assert.equal(c.state, 'interrupted')
  assert.equal(c.messages.at(-1).content, 'Début de réponse')
  assert.equal(c.messages.at(-1).interrupted, true)
})

test('long conversations compact their working context without deleting visible history', async () => {
  const source = newConversation()
  for (let i = 0; i < 16; i++) source.messages.push({ role: i % 2 === 0 ? 'user' : 'assistant', content: `Turn ${i}: ${'x'.repeat(10_000)}` })
  let requests = 0
  const c = await runMobileAgent({ conversation: source, client: { complete: async (messages, tools) => { requests++; if (requests === 1) { assert.match(messages[0].content, /Summarize/); assert.equal(tools.length, 0); return result('User goal and file decisions') }; assert.ok(JSON.stringify(messages).length < 120_000); return result('Continued') } }, prompt: 'Continue', environment, signal: new AbortController().signal, onUpdate() {} })
  assert.equal(c.state, 'completed')
  assert.equal(requests, 2)
  assert.equal(c.messages.length, source.messages.length + 2)
  assert.equal(c.contextSummary, 'User goal and file decisions')
  assert.ok(c.contextFrom > 0)
})

test('file reads expose paging rather than silently exceeding the context budget', async () => {
  const content = 'abc'.repeat(20_000)
  const env = { ...environment, workspace: { ...environment.workspace, read: async () => content } }
  const call = args => ({ id: 'read', type: 'function', function: { name: 'read_file', arguments: JSON.stringify({ path: 'large.txt', ...args }) } })
  const first = JSON.parse(await executeMobileTool(call({}), 'ask', env, new AbortController().signal))
  assert.equal(first.content.length, 30_000)
  assert.equal(first.next_offset, 30_000)
  const second = JSON.parse(await executeMobileTool(call({ offset: first.next_offset }), 'ask', env, new AbortController().signal))
  assert.equal(first.content + second.content, content)
  assert.equal(second.truncated, false)
})

test('history preserves attachments and archive flags while rejecting unsafe stored paths', async () => {
  const files = new Map()
  const storage = { read: async name => files.get(name) ?? null, write: async (name, value) => { files.set(name, value) } }
  const history = new MobileHistory(storage); await history.load()
  const c = { ...newConversation(), pinned: true, archived: true, messages: [{ role: 'user', content: 'Photo', attachments: [attachment] }] }
  await history.save([c])
  assert.deepEqual((await new MobileHistory(storage).load())[0], c)
  await assert.rejects(history.save([{ ...c, messages: [{ role: 'user', content: 'Photo', attachments: [{ ...attachment, path: '../secret' }] }] }]))
})

test('the professional interface has complete French, English and Spanish labels', () => {
  const keys = Object.keys(proCopy('fr')).sort()
  for (const language of ['fr', 'en', 'es']) { assert.deepEqual(Object.keys(proCopy(language)).sort(), keys); assert.ok(Object.values(proCopy(language)).every(value => typeof value === 'string' && value.trim())) }
})

test('the Duo layout follows the current window and keeps compact and accessible windows usable', async () => {
  const { chatLayout } = await import('../ui/adaptiveLayout.ts')
  assert.equal(chatLayout(402, 874).expanded, false)
  assert.equal(chatLayout(466, 678).expanded, false)
  assert.equal(chatLayout(669, 951).expanded, true)
  assert.equal(chatLayout(951, 669).expanded, true)
  assert.equal(chatLayout(874, 402).expanded, false)
  assert.equal(chatLayout(669, 951, 1.8).expanded, false)
  assert.ok(669 - chatLayout(669, 951).sidebarWidth >= 400)
})
