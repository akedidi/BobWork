import test from 'node:test'
import assert from 'node:assert/strict'

import {
  approvalGroupFromActionType,
  forbiddenTaskPermissionIds,
  getVisibleTaskPermissions,
  groupsForMode,
  permissionStatusLabel,
  sanitizeTaskApproval,
} from './taskPermissions.ts'

test('Ask permissions cannot grant edits, commands, todos or mode switching', () => {
  const ask = getVisibleTaskPermissions(
    groupsForMode('ask'),
    forbiddenTaskPermissionIds({ mcpEnabled: true, subagentsEnabled: true }),
  ).map(item => item.id)
  assert.deepEqual(ask, ['read', 'mcp', 'skill', 'subagent'])

  const agentWithoutMcp = getVisibleTaskPermissions(
    groupsForMode('agent'),
    forbiddenTaskPermissionIds({ mcpEnabled: false, subagentsEnabled: false }),
  ).map(item => item.id)
  assert.ok(!agentWithoutMcp.includes('mcp'))
  assert.ok(!agentWithoutMcp.includes('subagent'))
  assert.ok(!agentWithoutMcp.includes('subtask'))
})

test('ICA runtime no longer hides permissions vs Bob', () => {
  const orchestrator = getVisibleTaskPermissions(
    groupsForMode('agent'),
    forbiddenTaskPermissionIds({ mcpEnabled: true, subagentsEnabled: true, icaRuntime: true }),
  ).map(item => item.id)
  assert.deepEqual(orchestrator, ['read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode'])
})

test('maps approval action types to composer groups', () => {
  assert.equal(approvalGroupFromActionType('bob.execute.edit'), 'edit')
  assert.equal(approvalGroupFromActionType('spawn_subagent'), 'subagent')
  assert.equal(approvalGroupFromActionType('unknown'), null)
})

test('status labels reflect checkbox and auto-approve', () => {
  assert.equal(permissionStatusLabel(true, true), 'permStatusAuto')
  assert.equal(permissionStatusLabel(true, false), 'permStatusAsk')
  assert.equal(permissionStatusLabel(false, true), 'permStatusAsk')
})

test('sanitize drops invisible permissions and disables auto-approve when empty', () => {
  const sanitized = sanitizeTaskApproval(
    { autoApprovalEnabled: true, allowedPermissions: ['read', 'mcp'] },
    ['read'],
  )
  assert.deepEqual(sanitized, { autoApprovalEnabled: true, allowedPermissions: ['read'] })
  assert.deepEqual(
    sanitizeTaskApproval({ autoApprovalEnabled: true, allowedPermissions: ['mcp'] }, ['read']),
    { autoApprovalEnabled: false, allowedPermissions: [] },
  )
})

for (const mode of ['plan', 'planning']) {
  test(`${mode} allows planning documents and Explore without command execution`, () => {
    const ids = getVisibleTaskPermissions(groupsForMode(mode)).map(item => item.id)
    assert.deepEqual(ids, ['read', 'edit', 'mcp', 'skill', 'todo', 'subagent', 'mode'])
    assert.ok(!ids.includes('execute'))
    assert.ok(!ids.includes('subtask'))
  })
}

test('desktop and mobile built-in mode groups remain identical', async () => {
  const { readFileSync } = await import('node:fs')
  const source = readFileSync(new URL('../../BobDesktop/apps/macos/src/lib/agnoModes.ts', import.meta.url), 'utf8')
  for (const mode of ['ask', 'plan', 'orchestrator']) {
    const groups = source.split(`slug: '${mode}'`)[1].split('groups: [')[1].split(']')[0]
      .match(/'[^']+'/g).map(value => value.slice(1, -1))
    assert.deepEqual(groupsForMode(mode), groups)
  }
})
