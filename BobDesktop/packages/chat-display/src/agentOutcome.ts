/** Shared interpretation of public runtime events. Approval is not completion. */
export type SessionExecutionStatus = 'completed' | 'failed' | 'cancelled' | 'awaiting_approval'
export function sessionExecutionStatus(event: { success?: unknown; cancelled?: unknown; awaitingPermission?: unknown; error?: unknown }): SessionExecutionStatus {
  if (event.cancelled === true) return 'cancelled'
  if (event.awaitingPermission === true) return 'awaiting_approval'
  if (event.success !== true || (typeof event.error === 'string' && !!event.error.trim())) return 'failed'
  return 'completed'
}
