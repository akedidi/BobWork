import test from 'node:test'
import assert from 'node:assert/strict'
import { activityCopy, activityTime, activityTitle, liveActivity, mergeActivity, safeActivityDetail, taskActivity } from '../activity.ts'
import { conversationActivity, conversationDisplayRows, activityAnchors } from './activity.ts'
import { runMobileAgent, recoverConversation } from './engine.ts'
import { MobileHistory } from './history.ts'
import { executeMobileTool, mobileTools } from './tools.ts'
import { newConversation } from './types.ts'

const usage = { promptTokens: 1, completionTokens: 1 }
const call = (name, args, id) => ({ id, type: 'function', function: { name, arguments: JSON.stringify(args) } })
const completion = (...calls) => ({ message: { role: 'assistant', content: calls.length ? null : 'Terminé.', ...(calls.length ? { tool_calls: calls } : {}) }, finishReason: calls.length ? 'tool_calls' : 'stop', usage })
const environment = () => ({ workspace: { list: async () => [], read: async () => 'SAMPLE-421', write: async () => {} }, approve: async () => false, now: () => new Date('2026-12-21T23:22:00.000Z') })

test('activity follows its own answer or interrupted turn without hiding file cards', () => {
  const conversation = { ...newConversation(), messages: [
    { role: 'user', content: 'Write a note' },
    { role: 'assistant', content: null, tool_calls: [call('write_file', {}, 'w')] },
    { role: 'tool', tool_call_id: 'w', content: '{"written":true,"path":"note.md"}' },
    { role: 'assistant', content: 'The note is ready.' },
    { role: 'user', content: 'Interrupted before an answer' },
  ] }
  const rows = conversationDisplayRows(conversation)
  assert.deepEqual(rows.map(row => row.index), [0, 2, 3, 4])
  assert.deepEqual([...activityAnchors(rows)], [[3, 0], [4, 4]])
})

test('live journal precedes execution, preserves repeated reads, denial, timestamps and immutable checkpoints after restart', async () => {
  let turn = 0
  const snapshots = [], files = new Map(), history = new MobileHistory({ read: async name => files.get(name) ?? null, write: async (name, text) => { files.set(name, text) } })
  const env = environment()
  env.workspace.read = async () => {
    assert.equal(snapshots.at(-1).activity.at(-1).eventType, 'tool_started')
    return 'SAMPLE-421'
  }
  const result = await runMobileAgent({
    conversation: newConversation(), prompt: 'Lire et créer', signal: new AbortController().signal, environment: env,
    client: { complete: async () => turn++ === 0 ? completion(call('read_file', { path: 'sample.txt' }, 'read-1'), call('read_file', { path: 'sample.txt' }, 'read-2'), call('write_file', { path: 'note.md', content: 'x' }, 'write')) : completion() },
    onUpdate: snapshot => snapshots.push(snapshot), checkpoint: snapshot => history.save([snapshot]),
  })
  assert.equal(result.state, 'completed')
  assert.deepEqual(result.activity.map(event => event.eventType), ['session_started', 'run_started', 'tool_started', 'tool_finished', 'tool_started', 'tool_finished', 'tool_started', 'protection_error', 'tool_error', 'result_evaluated', 'run_finished', 'session_metrics', 'session_closed'])
  assert.equal(result.activity.filter(event => event.toolName === 'read_file').length, 4)
  assert.ok(result.activity.every(event => event.createdAt === '2026-12-21T23:22:00.000Z' && event.messageIndex === 0))
  assert.equal(snapshots[0].activity.length, 2)
  assert.deepEqual((await history.load())[0], JSON.parse(JSON.stringify(result)))
  assert.equal(conversationActivity(result).get(0).length, 13)
  assert.match(activityTitle(result.activity[3], 'fr'), /Fichier lu : sample.txt/)
  assert.match(result.activity[8].content, /user-denied/)
  assert.deepEqual(conversationDisplayRows(result).map(row => row.message.role), ['user', 'assistant'])
})

test('a cancelled pending tool is closed once in both transcript and durable activity', async () => {
  const controller = new AbortController()
  const env = environment(); env.approve = async () => { controller.abort(); return false }
  const result = await runMobileAgent({ conversation: newConversation(), prompt: 'Écrire', client: { complete: async () => completion(call('write_file', { path: 'note.md', content: 'x' }, 'write')) }, environment: env, signal: controller.signal, onUpdate() {} })
  assert.equal(result.state, 'interrupted')
  assert.deepEqual(result.activity.map(event => event.eventType), ['session_started', 'run_started', 'tool_started', 'tool_error', 'run_interrupted', 'session_metrics', 'session_closed'])
  const running = { ...result, state: 'running', activity: result.activity.slice(0, 3), messages: result.messages.slice(0, -1) }
  const recovered = recoverConversation(running)
  assert.equal(recovered.activity.filter(event => event.eventType === 'tool_error').length, 1)
  assert.deepEqual(recoverConversation(recovered), recovered)
  const reused = { ...running, activity: [{ ...running.activity[2], id: 'old-start', messageIndex: 0 }, { ...running.activity[2], id: 'old-end', eventType: 'tool_finished', messageIndex: 0 }, { ...running.activity[2], id: 'new-start', messageIndex: 2 }] }
  assert.equal(recoverConversation(reused).activity.filter(event => event.eventType === 'tool_error' && event.messageIndex === 2).length, 1)
})

test('legacy tools remain inspectable with unknown time instead of fabricated timestamps', () => {
  const old = { ...newConversation(), messages: [{ role: 'user', content: 'Lire' }, completion(call('read_file', { path: 'old.txt' }, 'r')).message, { role: 'tool', tool_call_id: 'r', content: '{"path":"old.txt","content":"OLD-123"}' }] }
  const steps = conversationActivity(old).get(0)
  assert.equal(steps.length, 2)
  assert.equal(activityTime(steps[0], 'fr'), '—')
  assert.match(steps[1].content, /OLD-123/)
})

test('live and persisted history reconcile one occurrence at a time without losing repeated or newer actions', () => {
  const wire = { sessionId: 's', conversationId: 'c', taskId: 't', eventType: 'tool_finished', title: 'Fichier lu : a.py', toolName: 'read_file', content: '{"path":"a.py"}' }
  const live = [0, 1, 2].map(index => liveActivity(wire, `live-${index}`, `2026-12-21T23:22:0${index}.000Z`))
  const saved = live.slice(0, 2).map((event, index) => taskActivity({ ...event, id: `saved-${index}`, type: event.eventType, sequence: index, createdAt: event.createdAt }))
  assert.deepEqual(mergeActivity(saved, live).map(event => event.id), ['saved-0', 'saved-1', 'live-2'])
  assert.equal(mergeActivity(saved, [...live, liveActivity(wire, 'live-later', '2026-12-21T23:25:00Z')]).length, 4)
  const finished = { ...wire, eventType: 'run_finished', title: null, toolName: null, content: null, payload: { mode: 'agent' } }
  assert.equal(mergeActivity([taskActivity({ id: 'done', taskId: 't', type: 'run_finished', sequence: 5, createdAt: live[0].createdAt })], [liveActivity(finished, 'live-done', live[0].createdAt)]).length, 1)
})

test('plans are validated in all modes and reach the visible activity as real tool results', async () => {
  const plan = [{ step: 'Lire le fichier', status: 'in_progress' }]
  for (const mode of ['agent', 'ask', 'plan']) {
    assert.ok(mobileTools(mode).some(tool => tool.function.name === 'update_plan'))
    assert.deepEqual(JSON.parse(await executeMobileTool(call('update_plan', { plan }, 'plan'), mode, environment(), new AbortController().signal)), { plan })
  }
  assert.equal(JSON.parse(await executeMobileTool(call('update_plan', { plan: [{ step: '', status: 'finished' }] }, 'bad'), 'plan', environment(), new AbortController().signal)).error, 'invalid-plan')
  assert.equal(activityTitle({ eventType: 'tool_finished', toolName: 'update_plan' }, 'fr'), 'Plan mis à jour')
})

test('journal details redact credentials and omit reasoning tokens; all supported locales have labels', () => {
  const secret = 'bob_prod_example_' + 'x'.repeat(50)
  const detail = safeActivityDetail({ Authorization: 'apikey ' + secret, nested: { apiKey: secret, password: secret }, output: 'api_key="' + secret + '"' })
  assert.ok(!detail.includes(secret))
  assert.equal(mergeActivity([], [{ id: 'r', eventType: 'analysis', content: 'hidden' }]).length, 0)
  for (const language of ['fr', 'en', 'es']) assert.deepEqual(Object.keys(activityCopy(language)), Object.keys(activityCopy('fr')))
})
