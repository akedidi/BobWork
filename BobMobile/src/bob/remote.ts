import type { BobApi } from '../api'
import type { BobFeatureBridge, BobFeatureStatus, ReviewView, RestoreView } from './features'
import { newId } from '../mobileAgent/types.ts'
export interface RemoteBobStatus {
  protocolVersion: number; installation: { installedVersion: string | null; availableVersion: string | null; previousVersion: string | null; rollbackAvailable: boolean; canManage: boolean }
  authentication: { native: { state: string }; automationReady: boolean; automationIssue?: string | null }; interactiveTransport: string; automationTransport: string; features: Record<string, boolean>
}
export interface BobOperation { state: 'running' | 'completed' | 'failed'; result?: unknown; error?: string }
export function remoteBobBridge(api: BobApi, cid?: string, onRestored?: (draft?: string) => Promise<void>, onEngineChanged?: () => Promise<void>): BobFeatureBridge {
  // Keep a request ID after a transport failure so retrying never starts the same operation twice.
  const pending = new Map<string, { requestId: string; operationId?: string }>()
  async function operation<T>(key: string, begin: (requestId: string) => Promise<{ operationId: string }>, signal: AbortSignal): Promise<T> {
    let request = pending.get(key)
    if (!request) { request = { requestId: newId() }; pending.set(key, request) }
    if (!request.operationId) request.operationId = (await begin(request.requestId)).operationId
    while (!signal.aborted) {
      let value: BobOperation
      try { value = await api.bobOperation(request.operationId) }
      catch (error) { if (error && typeof error === 'object' && 'status' in error && error.status === 404) { pending.delete(key); throw new Error('bob-operation-status-unavailable') } throw error }
      if (value.state === 'completed') { pending.delete(key); return value.result as T }
      if (value.state === 'failed') { pending.delete(key); throw new Error(value.error ?? 'bob-operation-failed') }
      await new Promise<void>((resolve, reject) => { const abort = () => { clearTimeout(timer); reject(new Error('cancelled')) }; const timer = setTimeout(() => { signal.removeEventListener('abort', abort); resolve() }, 800); signal.addEventListener('abort', abort, { once: true }); if (signal.aborted) abort() })
    }
    throw new Error('cancelled')
  }
  const conversation = () => { if (!cid) throw new Error('conversation-required'); return cid }
  return {
    async status(checkUpdates) {
      const s = await api.bobFeatures(checkUpdates)
      const i = s.installation
      return { kind: 'desktop', version: i.installedVersion, availableVersion: i.availableVersion, previousVersion: i.previousVersion, rollbackAvailable: i.rollbackAvailable, canInstall: i.canManage, transport: s.interactiveTransport, automationTransport: s.automationTransport, authenticated: s.authentication.native.state, automationReady: s.authentication.automationReady, note: s.authentication.automationIssue ?? undefined, features: { ...s.features, review: !!cid && !!s.features.review, restore: !!cid && !!s.features.restore } } satisfies BobFeatureStatus
    },
    references: () => api.bobReviewOptions(conversation()),
    async review(reference, include, signal) {
      const raw = await operation<{ id: string; findings: { path: string; line: number; severity: string; title: string; body: string }[]; files: ReviewView['files']; skipped: string[]; rejectedFindings: number }>(`review:${cid}:${reference}:${include}`, requestId => api.bobReview(conversation(), { requestId, reference, includeUncommitted: include }), signal)
      return { ...raw, findings: raw.findings.map(f => ({ ...f, detail: f.body })) }
    },
    async targets() { return (await api.bobRestoreTargets(conversation())).targets.map((id, index) => ({ id, label: `${index + 1}` })) },
    preview: id => api.bobRestorePreview(conversation(), id),
    async restore(plan) { const result = await api.bobRestore(conversation(), plan); await onRestored?.(result.draft) },
    async install(action, signal) { await operation(`installation:${action}`, requestId => api.bobInstallation({ requestId, action }), signal); await onEngineChanged?.() },
    async authenticate(action, signal) {
      if (action === 'cancel') { await api.bobAuthentication({ requestId: newId(), action }); return }
      await operation(`auth:${action}`, requestId => api.bobAuthentication({ requestId, action }), signal); await onEngineChanged?.()
    },
  }
}
