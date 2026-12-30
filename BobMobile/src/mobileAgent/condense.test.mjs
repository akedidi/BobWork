import test from 'node:test'
import assert from 'node:assert/strict'
import { condenseMobileConversation } from './condense.ts'
import { runMobileAgent } from './engine.ts'
import { newConversation } from './types.ts'

const signal = () => new AbortController().signal
const reply = content => ({ message: { role: 'assistant', content }, usage: { promptTokens: 12, completionTokens: 5 }, finishReason: 'stop' })
const conversation = () => ({ ...newConversation(), state: 'completed', messages: [
  { role: 'user', content: 'Préparer le projet' }, { role: 'assistant', content: 'Première décision' },
  { role: 'user', content: 'Conserver les fichiers' }, { role: 'assistant', content: 'Accord conservé' },
] })

test('manual condensation preserves visible history, attachments, usage and the latest full exchange', async () => {
  const source = conversation(), before = structuredClone(source)
  source.messages[0].attachments = [{ id: 'a', path: 'projet.txt' }]
  before.messages[0].attachments = structuredClone(source.messages[0].attachments)
  let input
  const next = await condenseMobileConversation(source, { complete: async (messages, tools) => { input = messages; assert.deepEqual(tools, []); return reply('Objectif et décision conservés') } }, signal())
  assert.deepEqual(source, before)
  assert.deepEqual(next.messages, source.messages)
  assert.equal(next.contextFrom, 2)
  assert.equal(next.usage.promptTokens, 12)
  assert.match(input[1].content, /Première décision/)
  assert.equal(input[1].content.includes('Accord conservé'), false)
  let resumed
  await runMobileAgent({ client: { complete: async messages => { resumed = messages; return reply('Suite') } }, conversation: next, prompt: 'Continuer', environment: { workspace: {}, approve: async () => false }, signal: signal(), onUpdate() {} })
  assert.match(resumed[1].content, /Objectif et décision conservés/)
  assert.equal(resumed.at(-1).content, 'Continuer')
  assert.equal(resumed.some(m => m.content === 'Première décision'), false)
  assert.equal(resumed.some(m => m.content === 'Conserver les fichiers'), true)
})
test('an aborted, malformed or running condensation never changes saved context', async () => {
  const source = conversation(), before = structuredClone(source)
  for (const result of [{ ...reply('Bad'), finishReason: 'length' }, reply(''), { ...reply('Bad'), message: { role: 'assistant', content: 'Bad', tool_calls: [{}] } }]) {
    await assert.rejects(condenseMobileConversation(source, { complete: async () => result }, signal()), /invalid-response/)
    assert.deepEqual(source, before)
  }
  const controller = new AbortController()
  await assert.rejects(condenseMobileConversation(source, { complete: async () => { controller.abort(); return reply('Cancelled') } }, controller.signal), /cancelled/)
  assert.deepEqual(source, before)
  await assert.rejects(condenseMobileConversation({ ...source, state: 'running' }, { complete: async () => assert.fail() }, signal()), /invalid-request/)
})
test('a single exchange can be condensed, and a fully condensed history makes no extra model call', async () => {
  const source = conversation(); source.messages = source.messages.slice(0, 2)
  const next = await condenseMobileConversation(source, { complete: async () => reply('Mémoire') }, signal())
  assert.equal(next.contextFrom, 2)
  assert.equal(await condenseMobileConversation(next, { complete: async () => assert.fail() }, signal()), next)
})
test('init shows the authored command while the model receives its actionable mobile prompt', async () => {
  let sent
  const next = await runMobileAgent({ client: { complete: async messages => { sent = messages; return reply('Prêt') } }, conversation: newConversation(), prompt: 'Analyze workspace and prepare AGENTS.md', userText: '/init', environment: { workspace: {}, approve: async () => false }, signal: signal(), onUpdate() {} })
  assert.equal(next.messages[0].userText, '/init')
  assert.equal(next.title, '/init')
  assert.equal(sent.at(-1).content, 'Analyze workspace and prepare AGENTS.md')
})
