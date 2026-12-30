import type { AgentErrorCode, AgentMessage, MobileConversation, ToolCall } from './types.ts'

export interface PlanStep { step: string; status: 'pending' | 'in_progress' | 'completed' | 'blocked' }
export interface ExecutionPlan { steps: PlanStep[]; explanation?: string; revision: number; messageIndex: number }
export interface AgentResult { status: 'completed' | 'planned' | 'partial' | 'blocked' | 'failed' | 'interrupted'; pendingSteps: string[]; issues: string[]; files: string[]; messageIndex: number }

export function parsePlan(value: unknown): PlanStep[] | null {
  if (!Array.isArray(value) || !value.length || value.length > 20) return null
  const seen = new Set<string>()
  let running = 0
  for (const item of value) {
    if (!item || typeof item.step !== 'string' || !item.step.trim() || item.step.length > 500 || !['pending', 'in_progress', 'completed', 'blocked'].includes(item.status)) return null
    const key = item.step.trim().toLocaleLowerCase()
    if (seen.has(key)) return null
    seen.add(key)
    if (item.status === 'in_progress' && ++running > 1) return null
  }
  return value.map(({ step, status }) => ({ step: step.trim(), status }))
}

export function toolResultError(text: string): string | null {
  if (/^\s*ERROR:/i.test(text)) return text.trim().slice(0, 500)
  try {
    const value = JSON.parse(text)
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      if ((value.error !== undefined && value.error !== null && value.error !== false && value.error !== '') || value.isError === true || value.ok === false || value.success === false || ['error', 'failed', 'denied', 'cancelled'].includes(value.status)) return typeof value.error === 'string' ? value.error.slice(0, 500) : 'tool-failed'
    }
  } catch { /* Plain text is a valid tool result. */ }
  return null
}

function stable(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(stable)
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, entry]) => [key, stable(entry)]))
  return value
}
export function toolFingerprint(call: ToolCall): string {
  let args: unknown = call.function.arguments
  try { args = JSON.parse(call.function.arguments) } catch { /* Invalid arguments remain identifiable. */ }
  return JSON.stringify([call.function.name, stable(args)])
}

/** Only the current user turn contributes. Prior turns never suppress a fresh request. */
export function turnToolResults(messages: AgentMessage[], from: number): Map<string, { call: ToolCall; content: string; error: string | null }> {
  const pending = new Map<string, ToolCall>(), results = new Map<string, { call: ToolCall; content: string; error: string | null }>()
  for (const message of messages.slice(from)) {
    for (const call of message.tool_calls ?? []) pending.set(call.id, call)
    if (message.role === 'tool' && message.tool_call_id) {
      const call = pending.get(message.tool_call_id)
      if (call) results.set(toolFingerprint(call), { call, content: message.content ?? '', error: toolResultError(message.content ?? '') })
    }
  }
  return results
}

export function agentResult(conversation: MobileConversation, messageIndex: number, code?: AgentErrorCode): AgentResult {
  const currentPlan = conversation.executionPlan?.messageIndex === messageIndex ? conversation.executionPlan : undefined
  const pendingSteps = (currentPlan?.steps ?? []).filter(s => s.status !== 'completed').map(s => s.step)
  const results = [...turnToolResults(conversation.messages, messageIndex).values()]
  const issues = [...new Set(results.flatMap(r => r.error ? [r.error] : []))].slice(-20)
  const files = [...new Set(results.flatMap(r => { try { const v = JSON.parse(r.content); return r.call.function.name === 'write_file' && !r.error && v.written === true && typeof v.path === 'string' ? [v.path] : [] } catch { return [] } }))]
  const blocked = issues.some(i => /user-denied|read-only|tool-unavailable|policy|interrupted-before-result|previous-action-uncertain|manual-file-conflict/.test(i))
  const status = code ? code === 'cancelled' ? 'interrupted' : 'failed'
    : blocked ? 'blocked' : conversation.mode === 'plan' && !issues.length ? 'planned'
      : pendingSteps.length || issues.length ? 'partial' : 'completed'
  return { status, pendingSteps, issues, files, messageIndex }
}

export function canResumeConversation(c: MobileConversation): boolean {
  return (['failed', 'interrupted'].includes(c.state) || (c.state === 'completed' && c.result?.status === 'partial')) && c.messages.some(m => m.role === 'user')
    && !['storage', 'invalid-config', 'authentication', 'forbidden', 'quota', 'profile-unavailable'].includes(c.error ?? '')
}
