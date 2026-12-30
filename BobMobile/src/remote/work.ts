import { ApiError } from '../api.ts'
import { SessionStore } from '../mobileAgent/sessionStore.ts'
import { byteLength } from '../mobileAgent/tools.ts'
import type { HistoryFiles } from '../mobileAgent/history.ts'
import type { AgentMode } from '../mobileAgent/types.ts'

export type WorkState = 'starting' | 'running' | 'queued' | 'awaiting_approval' | 'awaiting_info' | 'completed' | 'failed' | 'interrupted' | 'cancelled' | 'paused' | 'draft' | 'expired'
export interface WorkSnapshot { id: string; conversationId: string; taskId?: string | null; state: WorkState; summary?: string | null; error?: string | null; canResume: boolean; updatedAt?: string | null; mode: AgentMode; executionTarget: 'desktop' }
export interface WorkReceipt {
 id: string; desktopId: string; desktopName: string; prompt: string; mode: AgentMode; resumeOf?: string
 createdAt: string; hostId?: string; delivery: 'pending' | 'unknown' | 'accepted'; snapshot?: WorkSnapshot
 lastCheckedAt?: string; issue?: 'offline' | 'unconfirmed' | 'not-found' | 'desktop-update' | 'different-desktop' | 'rejected'
}
export interface WorkApi {
 workCapabilities(): Promise<{ protocolVersion: number; desktopId: string; durableReceipts: boolean }>
 submitWork(id: string, input: { prompt: string; mode: AgentMode; resumeOf?: string }): Promise<WorkSnapshot>
 workStatus(id: string): Promise<WorkSnapshot>
 cancelTask(id: string): Promise<unknown>
}
const id = (v: unknown): v is string => typeof v === 'string' && /^[a-z0-9_-]{1,80}$/i.test(v)
const modes = ['agent', 'ask', 'plan']
export function workSnapshot(v: unknown): WorkSnapshot {
 const s = v as WorkSnapshot
 if (!s || !id(s.id) || !id(s.conversationId) || (s.taskId != null && !id(s.taskId)) || !['starting','running','queued','awaiting_approval','awaiting_info','completed','failed','interrupted','cancelled','paused','draft','expired'].includes(s.state) || !modes.includes(s.mode) || s.executionTarget !== 'desktop' || typeof s.canResume !== 'boolean' || (s.summary != null && (typeof s.summary !== 'string' || s.summary.length > 1000000)) || (s.error != null && (typeof s.error !== 'string' || s.error.length > 16000))) throw new Error('invalid-work-receipt')
 return s
}
function validate(value: unknown): WorkReceipt[] {
 if (!Array.isArray(value) || value.length > 200) throw new Error('work-storage')
 for (const r of value) {
  if (!r || !id(r.id) || !id(r.desktopId) || typeof r.desktopName !== 'string' || r.desktopName.length > 100 || typeof r.prompt !== 'string' || !r.prompt.trim() || byteLength(r.prompt) > 32000 || !modes.includes(r.mode) || !Number.isFinite(Date.parse(r.createdAt)) || !['pending','unknown','accepted'].includes(r.delivery) || (r.hostId !== undefined && !id(r.hostId)) || (r.resumeOf !== undefined && !id(r.resumeOf))) throw new Error('work-storage')
  if (r.snapshot && workSnapshot(r.snapshot).id !== r.id) throw new Error('work-storage')
 }
 if (new Set(value.map(r => r.id)).size !== value.length) throw new Error('work-storage')
 return value
}
/** Persist before network effects. Refresh only reads and never resubmits. */
export class WorkStore {
 private store: SessionStore<WorkReceipt[]>
 private queue: Promise<unknown> = Promise.resolve()
 private inFlight = new Set<string>()
 private apiFor: (desktopId: string) => Promise<WorkApi>
 private newId: () => string
 constructor(files: HistoryFiles, apiFor: (desktopId: string) => Promise<WorkApi>, newId: () => string) { this.store = new SessionStore(files, 'delegated-work', validate); this.apiFor=apiFor; this.newId=newId }
 async list() { return await this.store.read() ?? [] }
 private mutate<T>(fn: (items: WorkReceipt[]) => [WorkReceipt[], T]): Promise<T> {
  const result = this.queue.then(async () => { const [items, result] = fn(await this.list()); await this.store.write(items); return result })
  this.queue = result.catch(() => {}); return result
 }
 private async patch(key: string, patch: Partial<WorkReceipt>) { await this.mutate(items => [items.map(r => r.id === key ? { ...r, ...patch } : r), undefined]) }
 async enqueue(input: Pick<WorkReceipt, 'desktopId' | 'desktopName' | 'prompt' | 'mode'>, parent?: WorkReceipt) {
  const receipt: WorkReceipt = { ...input, prompt: input.prompt.trim(), id: this.newId(), createdAt: new Date().toISOString(), delivery: 'pending', ...(parent ? { resumeOf: parent.id, hostId: parent.hostId } : {}) }
  return this.mutate(items => {
   if (parent && (parent.desktopId !== input.desktopId || !parent.snapshot?.canResume)) throw new Error('work-cannot-resume')
   const next = [receipt, ...items]; validate(next); return [next, receipt]
  })
 }
 private async checkedApi(r: WorkReceipt) {
  const api = await this.apiFor(r.desktopId), capabilities = await api.workCapabilities()
  if (capabilities.protocolVersion !== 1 || capabilities.durableReceipts !== true || !id(capabilities.desktopId)) throw new Error('desktop-update')
  if (r.hostId && r.hostId !== capabilities.desktopId) throw new Error('different-desktop')
  if (!r.hostId) await this.patch(r.id, { hostId: capabilities.desktopId })
  return api
 }
 private issue(error: unknown, r: WorkReceipt): WorkReceipt['issue'] {
  if (error instanceof Error && error.message === 'different-desktop') return 'different-desktop'
  if ((error instanceof ApiError && error.status === 404) || (error instanceof Error && error.message === 'desktop-update')) return r.hostId ? 'not-found' : 'desktop-update'
  if (error instanceof ApiError && [400,403,409,422].includes(error.status ?? 0)) return 'rejected'
  return 'offline'
 }
 async submit(key: string) {
  if (this.inFlight.has(key)) return
  this.inFlight.add(key)
  try {
   const r = (await this.list()).find(r => r.id === key); if (!r || r.delivery === 'accepted') return
   const api = await this.checkedApi(r)
   await this.patch(key, { delivery: 'unknown', issue: undefined })
   const value = workSnapshot(await api.submitWork(key, { prompt: r.prompt, mode: r.mode, ...(r.resumeOf ? { resumeOf: r.resumeOf } : {}) }))
   if (value.id !== key) throw new Error('invalid-work-receipt')
   await this.patch(key, { delivery: 'accepted', snapshot: value, issue: undefined, lastCheckedAt: new Date().toISOString() })
  } catch (error) {
   const r = (await this.list()).find(r => r.id === key)
   if (r) await this.patch(key, { issue: this.issue(error, r) }); else throw error
  } finally { this.inFlight.delete(key) }
 }
 async refresh(key: string) {
  if (this.inFlight.has(key)) return
  this.inFlight.add(key)
  try {
   const r = (await this.list()).find(r => r.id === key); if (!r || r.delivery === 'pending') return
   const api = await this.checkedApi(r)
   const value = workSnapshot(await api.workStatus(key)); if (value.id !== key) throw new Error('invalid-work-receipt')
   await this.patch(key, { delivery: 'accepted', snapshot: value, issue: undefined, lastCheckedAt: new Date().toISOString() })
  } catch (error) {
   const r = (await this.list()).find(r => r.id === key)
   if (r) { const issue = this.issue(error, r); await this.patch(key, { issue: issue === 'not-found' && r.delivery === 'unknown' ? 'unconfirmed' : issue }) } else throw error
  } finally { this.inFlight.delete(key) }
 }
 async cancel(key: string) {
  const r = (await this.list()).find(r => r.id === key); if (!r?.snapshot?.taskId) throw new Error('work-not-started')
  const api = await this.checkedApi(r); await api.cancelTask(r.snapshot.taskId); await this.refresh(key)
 }
}
