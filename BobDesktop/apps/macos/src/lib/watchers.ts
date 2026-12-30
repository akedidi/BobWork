import type { TaskApprovalSettings } from './taskPermissions'

export interface WatcherInput {
  name: string
  prompt: string
  triggerKind: 'system.wake'
  projectId?: string | null
  mode: 'ask' | 'plan' | 'agent' | 'orchestrator'
  minSleepSeconds: number
  cooldownSeconds: number
  once: boolean
  timezone: string
  taskApproval: TaskApprovalSettings
}
export interface Watcher extends WatcherInput {
  id: string
  state: 'active' | 'paused'
  lastEventAt?: string | null
  lastTriggeredAt?: string | null
  createdAt: string
  updatedAt: string
}
export interface WatcherRun {
  id: string
  watcherId: string
  eventId: string
  event: { kind: string; occurredAt: string; sleepSeconds?: number | null; source: string }
  state: string
  isTest: boolean
  conversationId?: string | null
  taskId?: string | null
  reason?: string | null
  createdAt: string
  endedAt?: string | null
}
export interface WatcherStatus {
  available: boolean
  source: string
  keepsRunningWhenWindowClosed: boolean
}
export const newWatcherInput = (): WatcherInput => ({
  name: '', prompt: '', triggerKind: 'system.wake', mode: 'ask', minSleepSeconds: 0,
  cooldownSeconds: 0, once: false,
  timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
  taskApproval: { autoApprovalEnabled: true, allowedPermissions: ['read', 'skill'] },
})
