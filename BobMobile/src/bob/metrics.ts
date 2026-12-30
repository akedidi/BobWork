import type { Language } from '../i18n'
import { bobFeatureCopy } from './copy.ts'
import { finite } from './features.ts'
export function publicBobPayload(kind: string, raw: unknown): Record<string, unknown> | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined
  const p = raw as Record<string, unknown>, out: Record<string, unknown> = {}
  if (kind === 'session_metrics') {
    for (const key of ['harnessDurationMs', 'reportedDurationMs', 'reportedCost', 'contextTokens', 'contextWindow', 'promptTokens', 'completionTokens']) out[key] = finite(p[key])
    if (typeof p.currency === 'string' && /^[A-Z]{3}$/.test(p.currency)) out.currency = p.currency
    if (p.tokens && typeof p.tokens === 'object') { const t = p.tokens as Record<string, unknown>; out.tokens = { inputTokens: finite(t.inputTokens), outputTokens: finite(t.outputTokens), cacheReadTokens: finite(t.cacheReadTokens), cacheWriteTokens: finite(t.cacheWriteTokens) } }
  } else if (kind === 'compaction_policy') {
    out.autoCompact = p.autoCompact === true; out.configuredByBobWork = p.configuredByBobWork === true; out.thresholdPercent = finite(p.thresholdPercent)
  } else if (['session_closed', 'compaction_completed', 'compaction_started', 'compaction_failed'].includes(kind)) {
    for (const key of ['owner', 'status']) if (typeof p[key] === 'string') out[key] = (p[key] as string).slice(0, 100)
  } else if (kind === 'user_input_required' && p.acp === true) {
    if (typeof p.id !== 'string' || p.id.length > 200 || typeof p.question !== 'string' || p.question.length > 64000) return undefined
    out.id = p.id; out.question = p.question; out.acp = true
    out.options = Array.isArray(p.options) ? p.options.filter(v => typeof v === 'string' && v.length < 10000).slice(0, 100) : []
  } else if (kind === 'user_input_resolved' && typeof p.id === 'string') { out.id = p.id.slice(0, 200) }
  else return undefined
  return out
}
export function measurementRows(raw: unknown, language: Language): [string, string][] {
  const p = publicBobPayload('session_metrics', raw) ?? {}, c = bobFeatureCopy(language)
  const tokens = p.tokens as Record<string, unknown> | undefined
  const count = (n: unknown) => finite(n) === null ? c.unknown : (n as number).toLocaleString(undefined, { maximumFractionDigits: 6 })
  const duration = (n: unknown) => finite(n) === null ? c.unknown : `${((n as number) / 1000).toLocaleString(undefined, { maximumFractionDigits: 2 })} s`
  const cost = finite(p.reportedCost), currency = typeof p.currency === 'string' && p.currency !== 'XXX' ? p.currency : c.unit
  return [[c.nativeDuration, duration(p.reportedDurationMs)], [c.observedDuration, duration(p.harnessDurationMs)], [c.cost, cost === null ? c.unknown : `${count(cost)} (${currency})`], [c.input, count(tokens?.inputTokens ?? p.promptTokens)], [c.output, count(tokens?.outputTokens ?? p.completionTokens)], [c.context, count(p.contextTokens)], [c.capacity, count(p.contextWindow)]]
}
