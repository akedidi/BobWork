import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { builtinSkillData } from './builtinSkillData.ts'
import { builtinSkills, retiredBuiltinSkillIds, builtinResourceTool, mergeBuiltinSkills, splitBuiltinSkills, readBuiltinResource } from './builtinSkills.ts'
import { parseExtensionSnapshot } from './extensionSnapshot.ts'
import { extensionOptions, importExtensions, selectedExtensions, validateExtension } from './extensions.ts'
import { prepareExtensions } from './extensionTransport.ts'
import { runMobileAgent } from './engine.ts'
import { newConversation } from './types.ts'

const root = fileURLToPath(new URL('../..', import.meta.url))
const creator = 'builtin-bob-work-skill-creator', meeting = 'builtin-bob-work-meeting-minutes'
const personal = { id: 'personal', kind: 'skill', name: 'My skill', description: '', instructions: 'Personal instruction', enabled: false }
const signal = () => new AbortController().signal
const call = (skill, path, extra = {}) => ({ id: 'resource-1', type: 'function', function: { name: 'read_skill_resource', arguments: JSON.stringify({ skill, path, ...extra }) } })
const setup = (prompt, items = mergeBuiltinSkills([])) => ({ prompt, items, mode: 'ask', signal: signal(), readSecret: async () => { throw Error('No credentials for bundled skills') }, approve: async () => { throw Error('No external request') }, fetcher: async () => { throw Error('No network') } })
const completion = message => ({ message, finishReason: message.tool_calls ? 'tool_calls' : 'stop', usage: { promptTokens: 0, completionTokens: 0 } })

test('ships only two explicit mobile essentials and their own Markdown resources', () => {
  execFileSync('python3', ['scripts/sync-builtin-skills.py', '--check'], { cwd: root })
  assert.deepEqual(builtinSkills.map(s => s.id), [creator, meeting])
  assert.deepEqual(Object.keys(builtinSkillData.families).sort(), ['meeting-minutes', 'skill-creator'])
  assert.equal(retiredBuiltinSkillIds.length, 86)
  assert.ok(retiredBuiltinSkillIds.every(id => !builtinSkills.some(s => s.id === id)))
  for (const item of mergeBuiltinSkills([])) validateExtension(item)
})

test('a library with all 87 old builtins disabled migrates without losing personal items or choices', () => {
  const snapshot = parseExtensionSnapshot(JSON.stringify({ version: 1, revision: 7, items: [personal], disabledBuiltinSkills: [...retiredBuiltinSkillIds, meeting] }))
  const library = mergeBuiltinSkills(snapshot.items, snapshot.disabled)
  assert.deepEqual(library[0], personal)
  assert.equal(library.find(s => s.id === meeting).enabled, false)
  assert.equal(library.find(s => s.id === creator).enabled, true)
  assert.deepEqual(extensionOptions(library).map(s => s.id), [creator])
  const saved = splitBuiltinSkills(library)
  assert.deepEqual(saved.custom, [personal]); assert.deepEqual(saved.disabled, [meeting])
  const reread = parseExtensionSnapshot(JSON.stringify({ version: 1, revision: 8, items: saved.custom, disabledBuiltinSkills: saved.disabled }))
  assert.deepEqual(mergeBuiltinSkills(reread.items, reread.disabled), library)
  const full = Array.from({ length: 100 }, (_, i) => ({ ...personal, id: `custom-${i}` }))
  assert.equal(mergeBuiltinSkills(full).length, 102)
})

test('retired builtin copies do not return as personal skills or prompt capabilities', () => {
  const old = { ...personal, id: retiredBuiltinSkillIds[0], enabled: true }
  const library = mergeBuiltinSkills([personal, old])
  assert.equal(library.some(s => s.id === old.id), false)
  assert.deepEqual(splitBuiltinSkills([personal, old]).custom, [personal])
  assert.deepEqual(selectedExtensions(`@skill:${old.id}`, library), [])
  for (const disabled of [[42], ['../invalid'], Array.from({ length: 1001 }, () => meeting)]) {
    assert.throws(() => parseExtensionSnapshot(JSON.stringify({ version: 1, revision: 1, items: [], disabledBuiltinSkills: disabled })))
  }
})

test('selected essentials can read only their own bundled resources', () => {
  const items = selectedExtensions(`@skill:${creator}`, mergeBuiltinSkills([]))
  const read = (path, extra) => JSON.parse(readBuiltinResource(call(creator, path, extra), items, signal()))
  const reference = read('references/portable-format.md')
  assert.match(reference.content, /A mobile skill is a set of instructions/)
  assert.equal(read('/references/portable-format.md').content, reference.content)
  assert.equal(read('../meeting-minutes/SKILL.md').error, 'invalid-skill-resource-arguments')
  assert.equal(read('/etc/passwd').error, 'skill-resource-not-found')
  assert.equal(read('__proto__').error, 'skill-resource-not-found')
  assert.equal(read('%2e%2e/secrets').error, 'invalid-skill-resource-arguments')
  assert.equal(read('SKILL.md', { limit: 0 }).error, 'invalid-skill-resource-arguments')
  const short = read('SKILL.md', { limit: 50 }); assert.equal(short.content.length, 50); assert.equal(short.next_offset, 50)
  assert.equal(JSON.parse(readBuiltinResource(call(meeting, 'SKILL.md'), items, signal())).error, 'skill-not-selected')
  assert.equal(JSON.parse(readBuiltinResource(call(retiredBuiltinSkillIds[0], 'SKILL.md'), items, signal())).error, 'skill-not-selected')
  const aborted = new AbortController(); aborted.abort()
  assert.equal(JSON.parse(readBuiltinResource(call(creator, 'SKILL.md'), items, aborted.signal)).error, 'cancelled')
})

test('essential selection reaches the agent with scoped resources and applies only to the selected turn', async () => {
  const contexts = [], offered = []
  let step = 0
  const client = { async complete(messages, tools) {
    contexts.push(messages); offered.push(tools.map(t => t.function.name))
    if (step++ === 0) return completion({ role: 'assistant', content: null, tool_calls: [call(creator, 'references/portable-format.md')] })
    if (step === 2) assert.match(messages.at(-1).content, /A mobile skill is a set of instructions/)
    return completion({ role: 'assistant', content: 'Done' })
  } }
  const environment = { workspace: {}, approve: async () => false, prepareExtensions: (prompt, mode, signal) => prepareExtensions({ ...setup(prompt), mode, signal }) }
  let conversation = await runMobileAgent({ client, conversation: newConversation('ask'), prompt: `@skill:${creator} Create a reusable summary workflow`, environment, signal: signal(), onUpdate() {} })
  assert.equal(conversation.state, 'completed')
  assert.ok(contexts[0].some(m => m.role === 'system' && m.content.includes('Skill Creator')))
  assert.ok(offered[0].includes('read_skill_resource')); assert.equal(offered[0].includes('write_file'), false)
  conversation = await runMobileAgent({ client, conversation, prompt: 'Without a skill', environment, signal: signal(), onUpdate() {} })
  assert.equal(offered.at(-1).includes('read_skill_resource'), false)
  assert.equal(contexts.at(-1).some(m => m.role === 'system' && (m.content || '').includes('Selected skill:')), false)
  assert.equal((await prepareExtensions(setup('No skill'))).instructions, '')
  assert.equal(builtinResourceTool([]), null)
})

test('Skill Creator can read its format and create an importable personal skill using approved workspace tools', async () => {
  const files = new Map(), approvals = []
  const content = '---\nname: short-summary\ndescription: Summarize supplied notes in three points.\n---\n\nUse three factual points.\n\n## Language\nReply in the user’s language.'
  let step = 0
  const client = { complete: async messages => {
    if (step++ === 0) return completion({ role: 'assistant', content: null, tool_calls: [call(creator, 'references/portable-format.md')] })
    if (step === 2) return completion({ role: 'assistant', content: null, tool_calls: [{ id: 'write-skill', type: 'function', function: { name: 'write_file', arguments: JSON.stringify({ path: 'skills/short-summary/SKILL.md', content }) } }] })
    assert.equal(JSON.parse(messages.at(-1).content).written, true)
    return completion({ role: 'assistant', content: 'Skill ready to import.' })
  } }
  const conversation = await runMobileAgent({ client, conversation: newConversation('agent'), prompt: `@skill:${creator} Create my summary skill`, signal: signal(), onUpdate() {}, environment: {
    workspace: { list: async () => [], read: async path => files.get(path), write: async (path, text) => { files.set(path, text) } },
    approve: async request => { approvals.push(request); return true },
    prepareExtensions: (prompt, mode, signal) => prepareExtensions({ ...setup(prompt), mode, signal }),
  } })
  assert.equal(conversation.state, 'completed'); assert.equal(approvals.length, 1)
  const [skill] = importExtensions(files.get('skills/short-summary/SKILL.md'), 'SKILL.md', () => 'created-personal')
  assert.equal(skill.name, 'short-summary'); assert.equal(skill.kind, 'skill'); assert.equal(skill.enabled, true)
  assert.equal(skill.id, 'created-personal')
})
