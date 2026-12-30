import { describe, expect, it } from 'vitest'
import {
  DEFAULT_TASK_APPROVAL,
  forbiddenTaskPermissionIds,
  getVisibleTaskPermissions,
  sanitizeTaskApproval,
  approvalGroupFromActionType,
  isComposerPermissionAction,
  taskPermissionIdsForMode,
} from './taskPermissions'

describe('taskPermissions', () => {
  it('scopes submitted approvals while preserving execution preferences', () => {
    const preferences = { ...DEFAULT_TASK_APPROVAL, allowedPermissions: [...DEFAULT_TASK_APPROVAL.allowedPermissions] }
    const ask = sanitizeTaskApproval(preferences, taskPermissionIdsForMode('ask'))
    expect(ask.allowedPermissions).toEqual(['read', 'mcp', 'skill', 'subagent'])
    const plan = sanitizeTaskApproval(preferences, taskPermissionIdsForMode('plan'))
    expect(plan.allowedPermissions).not.toContain('execute')
    expect(plan.allowedPermissions).not.toContain('subtask')
    expect(preferences.allowedPermissions).toContain('execute')
  })
  it('filters permissions by mode groups', () => {
    const visible = getVisibleTaskPermissions({
      slug: 'plan',
      name: 'Plan',
      groups: ['read'],
      builtin: true,
      source: 'test',
    })
    expect(visible.map(item => item.id)).toEqual(['read'])
  })

  it('shows the same checklist for ICA and Bob (mode does not hide Edit)', () => {
    const forbidden = forbiddenTaskPermissionIds({
      mcpEnabled: true,
      subagentsEnabled: true,
      icaRuntime: true,
    })
    // Full agent groups — same surface for Agno Ask/Plan/Orchestrator and Bob Agent.
    const visible = getVisibleTaskPermissions({
      slug: 'agent',
      name: 'Agent',
      groups: ['read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode'],
      builtin: true,
      source: 'defaults',
    }, forbidden)
    expect(visible.map(item => item.id)).toEqual([
      'read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode',
    ])
    expect(forbidden).toEqual([])
  })

  it('still hides MCP / subagents when those settings are off', () => {
    const forbidden = forbiddenTaskPermissionIds({
      mcpEnabled: false,
      subagentsEnabled: false,
      icaRuntime: true,
    })
    expect(forbidden).toEqual(['mcp', 'subagent', 'subtask'])
  })

  it('sanitizes allowed permissions against visible ids', () => {
    expect(sanitizeTaskApproval(
      { autoApprovalEnabled: true, allowedPermissions: ['read', 'execute'] },
      ['read'],
    )).toEqual({ autoApprovalEnabled: true, allowedPermissions: ['read'] })

    expect(sanitizeTaskApproval(
      DEFAULT_TASK_APPROVAL,
      [],
    )).toEqual({ autoApprovalEnabled: false, allowedPermissions: [] })
  })

  it('maps Bob Shell action types to composer groups', () => {
    expect(approvalGroupFromActionType('file.write')).toBe('edit')
    expect(approvalGroupFromActionType('execute_command')).toBe(null)
    expect(approvalGroupFromActionType('command.execute')).toBe('execute')
    expect(isComposerPermissionAction('mcp.connect')).toBe(true)
    expect(isComposerPermissionAction('computer.use')).toBe(false)
  })
})
