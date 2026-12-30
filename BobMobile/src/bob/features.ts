import type { SessionPolicy, SessionMetrics } from '../mobileAgent/session'
export interface BobFeatureStatus {
  kind: 'mobile' | 'desktop'; version: string | null; availableVersion: string | null; previousVersion: string | null; rollbackAvailable: boolean; canInstall: boolean
  transport: string; automationTransport: string | null; authenticated: string; automationReady: boolean | null; features: Record<string, boolean>; policy?: SessionPolicy; metrics?: SessionMetrics[]; note?: string
}
export interface RestoreTarget { id: string; label: string }
export interface RestoreView { id: string; available: boolean; draft?: string; reason?: string | null; messagesToRemove?: number; files: { path: string; changeType: string; conflict: boolean; reason?: string | null }[] }
export interface ReviewView { id: string; findings: { path: string; line: number; severity: string; title: string; detail: string; side?: string }[]; files: { path: string; oldText: string | null; newText: string | null }[]; rejectedFindings?: number; skipped?: string[] }
export interface BobFeatureBridge {
  status(checkUpdates: boolean, signal: AbortSignal): Promise<BobFeatureStatus>
  references(signal: AbortSignal): Promise<{ references: string[]; defaultReference: string; labels?: Record<string, string> }>
  review(reference: string, includeUncommitted: boolean, signal: AbortSignal): Promise<ReviewView>
  targets(signal: AbortSignal): Promise<RestoreTarget[]>
  preview(target: string, signal: AbortSignal): Promise<RestoreView>
  restore(plan: string, signal: AbortSignal): Promise<void>
  install?(action: 'install' | 'rollback', signal: AbortSignal): Promise<void>
  authenticate?(action: 'connect' | 'disconnect' | 'cancel', signal: AbortSignal): Promise<void>
  savePolicy?(policy: SessionPolicy): Promise<void>
}
export function finite(value: unknown): number | null { return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null }
