import test from 'node:test'
import assert from 'node:assert/strict'
import { MobileHistory } from './history.ts'
import { composeDraft, emptyComposeState, newCompose, MobileComposer } from './composer.ts'
import { detachProject, editProject, projectContext, validProject } from './projects.ts'
import { projectCopy } from './projectCopy.ts'
import { runMobileAgent } from './engine.ts'
import { newConversation } from './types.ts'

const input = { name: 'Voyage', description: 'Voyage en famille', instructions: 'Réponds en français. Budget : 2000 €.', color: '#5B6CF9', defaultMode: 'ask' }
const files = () => { const data = new Map(); return { data, read: async name => data.get(name) ?? null, write: async (name, text) => { data.set(name, text) } } }
const environment = { workspace: { list: async () => [], read: async () => '', write: async () => {} }, approve: async () => false }
const reply = { message: { role: 'assistant', content: 'D’accord' }, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: 'stop' }

test('legacy history migrates and projects survive ordinary saves and relaunches', async () => {
  const storage = files(), legacy = newConversation()
  storage.data.set('history-1.json', JSON.stringify({ version: 1, revision: 3, conversations: [legacy] }))
  const history = new MobileHistory(storage)
  assert.deepEqual(await history.load(), [legacy]); assert.deepEqual(history.getProjects(), [])
  const project = editProject(input), conversation = newConversation(project.defaultMode, project.id)
  await history.save([conversation, legacy], [project])
  await history.save([{ ...conversation, title: 'Paris' }, legacy])
  const next = new MobileHistory(storage), chats = await next.load()
  assert.deepEqual(next.getProjects(), [project]); assert.equal(chats[0].projectId, project.id)
  assert.equal(chats[0].mode, 'ask'); assert.equal(chats[1].projectId, undefined)
})

test('project updates and removal are atomic with chat associations; failed writes retain the last revision', async () => {
  const storage = files(), history = new MobileHistory(storage), project = editProject(input)
  await history.load()
  const chat = { ...newConversation('agent', project.id), messages: [{ role: 'user', content: 'Keep this' }] }
  await history.save([chat], [project])
  const edited = editProject({ ...input, name: 'Vacances', instructions: 'Nouveau budget' }, project)
  assert.equal(edited.id, project.id); assert.equal(edited.createdAt, project.createdAt)
  await history.save([chat], [edited])
  const writer = storage.write; storage.write = async () => { throw new Error('disk full') }
  await assert.rejects(history.save([detachProject(chat, project.id)], []))
  assert.equal(history.getProjects()[0].name, 'Vacances')
  storage.write = writer
  const reopened = new MobileHistory(storage); assert.deepEqual(await reopened.load(), [chat])
  await reopened.save([detachProject(chat, project.id)], [])
  const final = new MobileHistory(storage), chats = await final.load()
  assert.deepEqual(final.getProjects(), []); assert.equal(chats[0].projectId, undefined); assert.deepEqual(chats[0].messages, chat.messages)
})

test('queued checkpoints retain the latest project edit and corrupt snapshots recover the prior project and chats together', async () => {
  const storage = files(), history = new MobileHistory(storage), project = editProject(input)
  await history.load()
  const chat = newConversation('ask', project.id)
  const edited = editProject({ ...input, name: 'Updated' }, project)
  await Promise.all([history.save([chat], [project]), history.save([chat], [edited]), history.save([{ ...chat, title: 'Latest' }])])
  assert.equal(history.getProjects()[0].name, 'Updated')
  storage.data.set('history-1.json', '{broken')
  const next = new MobileHistory(storage)
  assert.equal((await next.load())[0].title, '')
  assert.equal(next.getProjects()[0].name, 'Updated')
})

test('project drafts, attachments and forks retain their association across restart', async () => {
  const project = editProject(input)
  const state = newCompose(emptyComposeState(), project.id, project.defaultMode)
  const draft = state.drafts[state.activeId]
  assert.equal(draft.conversation.projectId, project.id); assert.equal(draft.conversation.mode, 'ask')
  draft.prompt = 'Réserve un hôtel'
  draft.attachments = [{ id: 'doc', name: 'budget.txt', kind: 'document', path: 'budget.txt', mimeType: 'text/plain', size: 12 }]
  const storage = files(), composer = new MobileComposer(storage)
  await composer.load(); await composer.save(state)
  const restored = await new MobileComposer(storage).load()
  assert.deepEqual(restored, state)
  assert.equal(composeDraft({ ...draft.conversation, title: 'Branche', pinned: true }).conversation.projectId, project.id)
  const outside = newCompose(state); assert.equal(outside.drafts[outside.activeId].conversation.projectId, undefined)
})

test('current project instructions reach only its own model requests and edits apply on the next run', async () => {
  const project = editProject(input), other = editProject({ ...input, name: 'Other', instructions: 'OTHER-PRIVATE-CONTEXT' })
  let chat = newConversation('ask', project.id), seen = []
  const client = { complete: async messages => { seen.push(messages.map(m => m.content).join('\n')); return reply } }
  const run = (conversation, selected) => runMobileAgent({ client, conversation, project: selected, prompt: 'Bonjour', environment, signal: new AbortController().signal, onUpdate() {} })
  chat = await run(chat, project)
  const edited = editProject({ ...input, instructions: 'UPDATED-INSTRUCTIONS' }, project)
  chat = await run(chat, edited)
  assert.match(seen[0], /Budget : 2000/); assert.match(seen[1], /UPDATED-INSTRUCTIONS/)
  assert.doesNotMatch(seen[1], /Budget : 2000/)
  assert.ok(chat.messages.every(m => !m.content.includes('UPDATED-INSTRUCTIONS')))
  await run(chat, other); assert.doesNotMatch(seen[2], /OTHER-PRIVATE-CONTEXT/)
  assert.equal(projectContext(newConversation(), project), '')
  assert.equal(projectContext(chat), '')
})

test('invalid projects cannot poison history and localized project copy is complete', async () => {
  const storage = files(), history = new MobileHistory(storage), project = editProject(input)
  await history.load()
  for (const patch of [{ name: ' ' }, { instructions: 'x'.repeat(12001) }, { color: 'url(x)' }, { defaultMode: 'shell' }]) {
    assert.equal(validProject({ ...project, ...patch }), false)
    await assert.rejects(history.save([], [{ ...project, ...patch }]))
  }
  await assert.rejects(history.save([], [project, project]))
  for (const language of ['fr', 'en', 'es']) assert.deepEqual(Object.keys(projectCopy(language)), Object.keys(projectCopy('fr')))
})
