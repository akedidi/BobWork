import { safeActivityDetail, type ActivityEvent } from '../activity.ts'
import type { MobileConversation, ToolCall } from './types.ts'

/** Old conversations retain their tool details without inventing historical times. */
export function conversationActivity(conversation: MobileConversation): Map<number, ActivityEvent[]> {
  const groups = new Map<number, ActivityEvent[]>()
  const recordedTurns = new Set(conversation.activity?.map(event => event.messageIndex))
  for (const event of conversation.activity ?? []) {
    if (event.messageIndex === undefined) continue
    const events = groups.get(event.messageIndex) ?? []
    events.push(event); groups.set(event.messageIndex, events)
  }
  let user = -1
  const calls = new Map<string, ToolCall>()
  conversation.messages.forEach((message, index) => {
    if (message.role === 'user') { user = index; calls.clear() }
    if (user < 0 || recordedTurns.has(user)) return
    const events = groups.get(user) ?? []
    for (const call of message.tool_calls ?? []) {
      calls.set(call.id, call)
      events.push({ id: `legacy-${index}-${call.id}`, eventType: 'tool_started', messageIndex: user, toolName: call.function.name, content: safeActivityDetail(call.function.arguments), callId: call.id })
    }
    if (message.role === 'tool' && message.tool_call_id) {
      const call = calls.get(message.tool_call_id)
      let failed = false
      try { const value = JSON.parse(message.content ?? '{}'); failed = Boolean(value?.error || value?.isError) } catch { /* Plain-text tool response. */ }
      events.push({ id: `legacy-${index}`, eventType: failed ? 'tool_error' : 'tool_finished', messageIndex: user, toolName: call?.function.name, content: safeActivityDetail(message.content ?? ''), callId: message.tool_call_id })
    }
    if (events.length) groups.set(user, events)
  })
  return groups
}

export function conversationDisplayRows(conversation: MobileConversation) {
  return conversation.messages.map((message, index) => ({ message, index })).filter(({ message }) => {
    if (message.role === 'user') return true
    if (message.role === 'assistant') return Boolean(message.content?.trim())
    if (message.role !== 'tool') return false
    try { const result = JSON.parse(message.content ?? '{}'); return result?.written === true && typeof result.path === 'string' } catch { return false }
  })
}

/** Keep each turn's activity beside its last visible message, after the answer. */
export function activityAnchors(rows: { message: { role: string }; index: number }[]): Map<number, number> {
  const anchors = new Map<number, number>()
  let user = -1, last = -1
  for (const row of rows) {
    if (row.message.role === 'user') {
      if (user >= 0 && last >= 0) anchors.set(last, user)
      user = row.index
    }
    last = row.index
  }
  if (user >= 0 && last >= 0) anchors.set(last, user)
  return anchors
}

