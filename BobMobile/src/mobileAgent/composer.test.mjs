import test from 'node:test'
import assert from 'node:assert/strict'
import { MobileComposer, attachCompose, compactCompose, composeDraft, discardCompose, emptyComposeState, hasDraft, newCompose, updateCompose, updateComposeFor, validComposeState } from './composer.ts'
import { newConversation } from './types.ts'

const attachment = { id: 'document-1', name: 'Projet.pdf', path: 'import-1.txt', originalPath: 'import-1.pdf', kind: 'document', mimeType: 'application/pdf', size: 450 }
function storage() {
  const slots = new Map()
  const files = { async read(name) { return slots.get(name) ?? null }, async write(name, value) { slots.set(name, value) } }
  return { slots, files }
}
function prepared() { return updateCompose(emptyComposeState(), { prompt: 'Analyse @skill:synthese ', attachments: [attachment] }) }

test('restart restores text, raw mentions, attachment workspace, mode and selected conversation', async () => {
  const { files } = storage()
  let state = newCompose({ ...emptyComposeState(), mode: 'plan' })
  const id = state.activeId
  state = updateCompose(state, { prompt: 'Analyse @skill:synthese ', attachments: [attachment] })
  await new MobileComposer(files).save(state)
  const restored = await new MobileComposer(files).load()
  assert.deepEqual(restored, state)
  assert.equal(restored.drafts[id].conversation.mode, 'plan')
  assert.equal(restored.drafts[id].conversation.id, id)
})

test('new chat parks the previous unsent draft and selecting it retains its files', () => {
  const first = prepared(), id = first.activeId
  const second = updateCompose(newCompose(first), { prompt: 'Un autre message' })
  assert.notEqual(second.activeId, id)
  assert.deepEqual(second.drafts[id], first.drafts[id])
  const restored = { ...second, activeId: id }
  assert.equal(restored.drafts[restored.activeId].attachments[0].originalPath, 'import-1.pdf')
})

test('editing a second conversation never inherits attachments from the first', () => {
  const first = prepared(), id = first.activeId
  const second = updateCompose({ ...first, activeId: 'existing-chat' }, { prompt: 'Message indépendant' })
  assert.equal(second.drafts['existing-chat'].attachments.length, 0)
  assert.equal(second.drafts['existing-chat'].conversation.id, 'existing-chat')
  assert.deepEqual(second.drafts[id].attachments, [attachment])
})

test('consuming or deleting one draft retains other drafts and the current selection', () => {
  const first = prepared(), id = first.activeId
  const second = updateCompose(newCompose(first), { prompt: 'Brouillon conservé' })
  const sent = discardCompose(second, id)
  assert.equal(sent.activeId, second.activeId)
  assert.equal(sent.drafts[id], undefined)
  assert.equal(sent.drafts[second.activeId].prompt, 'Brouillon conservé')
})

test('fork drafts carry a workspace identity without duplicating the message history', () => {
  const conversation = { ...newConversation(), messages: [{ role: 'user', content: 'ancien échange' }], contextSummary: 'memory', contextFrom: 1, state: 'completed' }
  const draft = composeDraft(conversation, 'Modification', [attachment])
  assert.equal(draft.conversation.id, conversation.id)
  assert.deepEqual(draft.conversation.messages, [])
  assert.equal(draft.conversation.contextSummary, undefined)
  assert.equal(validComposeState({ activeId: conversation.id, mode: 'agent', drafts: { [conversation.id]: draft } }), true)
})

test('empty abandoned drafts are pruned while the current empty workspace is kept', () => {
  const first = newCompose(emptyComposeState())
  const second = newCompose(first)
  assert.deepEqual(Object.keys(compactCompose(second).drafts), [second.activeId])
  assert.equal(hasDraft(second.drafts[second.activeId]), false)
  assert.equal(hasDraft({ ...second.drafts[second.activeId], attachments: [attachment] }), true)
})

test('a torn latest snapshot recovers the previous complete draft', async () => {
  const { files, slots } = storage(), composer = new MobileComposer(files)
  const first = prepared()
  await composer.save(first)
  await composer.save(updateCompose(first, { prompt: 'Plus récent' }))
  slots.set('composer-0.json', '{"version":1,')
  assert.deepEqual(await new MobileComposer(files).load(), first)
})

test('an unreadable slot recovers the other valid snapshot', async () => {
  const { files } = storage(), first = prepared()
  await new MobileComposer(files).save(first)
  const broken = { ...files, async read(name) { if (name === 'composer-0.json') throw Error('disk'); return files.read(name) } }
  assert.deepEqual(await new MobileComposer(broken).load(), first)
})

test('unrecoverable storage fails visibly instead of silently replacing drafts with an empty file', async () => {
  const { files, slots } = storage()
  slots.set('composer-0.json', 'bad'); slots.set('composer-1.json', 'bad')
  await assert.rejects(new MobileComposer(files).load(), error => error.code === 'storage')
  assert.equal(slots.get('composer-0.json'), 'bad')
})

test('overlapping saves capture their call-time values and survive restart in order', async () => {
  const { files } = storage(), composer = new MobileComposer(files), first = prepared()
  const one = composer.save(first)
  const second = updateCompose(first, { prompt: 'Dernière version' })
  const two = composer.save(second)
  second.drafts[second.activeId].prompt = 'mutation après la sauvegarde'
  await Promise.all([one, two])
  assert.equal((await new MobileComposer(files).load()).drafts[first.activeId].prompt, 'Dernière version')
})

test('a failed write can be retried without poisoning the save queue', async () => {
  const { files } = storage(); let fail = true
  const composer = new MobileComposer({ ...files, async write(name, value) { if (fail) { fail = false; throw Error('disk full') }; await files.write(name, value) } })
  const state = prepared()
  await assert.rejects(composer.save(state))
  await composer.save(state)
  assert.deepEqual(await new MobileComposer(files).load(), state)
})

test('invalid attachment paths, oversized prompts and mismatched workspace IDs cannot be saved', async () => {
  const { files } = storage()
  for (const patch of [{ prompt: 'x'.repeat(32_001) }, { attachments: [{ ...attachment, path: '../another-chat.txt' }] }, { attachments: Array(5).fill(attachment) }]) {
    await assert.rejects(new MobileComposer(files).save(updateCompose(prepared(), patch)), error => error.code === 'storage')
  }
  const state = prepared(); state.drafts[state.activeId].conversation.id = 'different-workspace'
  assert.equal(validComposeState(state), false)
})


test('a delayed rich-editor event cannot overwrite the newly selected draft', () => {
  const first = prepared()
  const second = updateCompose(newCompose(first), { prompt: 'Message actuel' })
  const late = updateComposeFor(second, first.activeId, { prompt: 'Ancienne saisie différée' })
  assert.strictEqual(late, second)
  assert.equal(late.drafts[second.activeId].prompt, 'Message actuel')
})

test('an attachment finishing after navigation returns to its original workspace', () => {
  const first = prepared()
  const second = updateCompose(newCompose(first), { prompt: 'Autre discussion' })
  const result = attachCompose(second, first.drafts[first.activeId].conversation, { ...attachment, id: 'late-file', path: 'late.txt' })
  assert.equal(result.activeId, second.activeId)
  assert.equal(result.drafts[second.activeId].attachments.length, 0)
  assert.equal(result.drafts[first.activeId].attachments.at(-1).path, 'late.txt')
})
