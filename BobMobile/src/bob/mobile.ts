import type { AgentClient, MobileConversation, Workspace } from '../mobileAgent/types'
import type { MobileRestoreService, SessionPolicy } from '../mobileAgent/session.ts'
import { reviewMobileChanges } from '../mobileAgent/session.ts'
import type { BobFeatureBridge } from './features'
export function mobileBobBridge(input: {
  version: string | null; conversation: () => MobileConversation | null; configured: () => boolean; client: () => AgentClient; workspace: () => Workspace; restoration: () => MobileRestoreService
  loadPolicy: () => Promise<SessionPolicy>; savePolicy: (p: SessionPolicy) => Promise<void>; persist: (c: MobileConversation) => Promise<void>; restored: (draft: string) => void
}): BobFeatureBridge {
  const current = () => { const c = input.conversation(); if (!c) throw new Error('conversation-required'); return c }
  let draft = ''
  return {
    async status() { const c = input.conversation(); return { kind: 'mobile', version: input.version, availableVersion: null, previousVersion: null, rollbackAvailable: false, canInstall: false, transport: 'IBM API · HTTPS', automationTransport: null, authenticated: c?.error === 'authentication' ? 'expired' : input.configured() ? 'configured' : 'missing', automationReady: null, features: { review: !!c?.turns?.length, restore: !!c?.turns?.length, nativeCompaction: false, mobileCompaction: true, hooks: true, protectedFiles: true, connectorNetwork: true, metrics: true, sessionMode: false, sessionInput: false, installation: false, nativeAuth: false }, policy: await input.loadPolicy(), metrics: c?.metrics } },
    async references() { const c = current(), turns = c.turns ?? []; return { references: turns.map(t => t.id), defaultReference: turns.at(-1)?.id ?? '', labels: Object.fromEntries(turns.map((t, i) => [t.id, `${i + 1} · ${(c.messages[t.messageIndex]?.userText ?? c.messages[t.messageIndex]?.content ?? '').slice(0, 80)}`])) } },
    async review(reference, _include, signal) {
      const before = current(), started = Date.now()
      const result = await reviewMobileChanges(before, reference, input.client(), input.workspace(), signal)
      if (signal.aborted || JSON.stringify(current()) !== JSON.stringify(before)) throw new Error('conversation-changed')
      const usage = result.usage
      const metrics = { source: 'bob_mobile_review', harnessDurationMs: Date.now() - started, reportedDurationMs: usage?.durationMs ?? null, reportedCost: usage?.cost ?? null, currency: usage?.currency ?? null, promptTokens: usage && usage.reported !== false ? usage.promptTokens : null, completionTokens: usage && usage.reported !== false ? usage.completionTokens : null }
      const messageIndex = before.messages.map((m, i) => m.role === 'user' ? i : -1).filter(i => i >= 0).at(-1)
      await input.persist({ ...before, usage: { promptTokens: before.usage.promptTokens + (usage?.promptTokens ?? 0), completionTokens: before.usage.completionTokens + (usage?.completionTokens ?? 0) }, metrics: [...(before.metrics ?? []), metrics], activity: [...(before.activity ?? []), { id: `${Date.now()}-review`, eventType: 'session_metrics', createdAt: new Date().toISOString(), messageIndex, content: JSON.stringify(metrics) }] })
      return result
    },
    async targets() { const c = current(); return input.restoration().targets(c).map((t, i) => ({ id: t.id, label: `${i + 1} · ${(c.messages[t.messageIndex]?.userText ?? c.messages[t.messageIndex]?.content ?? '').slice(0, 80)}` })) },
    async preview(id) { const view = await input.restoration().preview(current(), id); draft = view.draft; return view },
    async restore(plan) { await input.restoration().apply(current(), plan, input.persist); input.restored(draft) },
    savePolicy: input.savePolicy,
  }
}
