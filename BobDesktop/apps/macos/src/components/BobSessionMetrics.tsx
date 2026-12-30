import { useT } from '../i18n'

export function nativeNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined
}

/** Numeric fields are supplied by the adapter; never display history or estimates. */
export function BobSessionMetrics({ payload }: { payload: Record<string, unknown> }) {
  const t = useT()
  const unavailable = t('chat.activity.unavailable')
  const duration = (value: unknown) => {
    const n = nativeNumber(value)
    return n === undefined ? unavailable : `${(n / 1000).toLocaleString(undefined, { maximumFractionDigits: 2 })} s`
  }
  const format = (value: unknown) => {
    const n = nativeNumber(value)
    return n === undefined ? unavailable : n.toLocaleString(undefined, { maximumFractionDigits: 6 })
  }
  const tokens = payload.tokens && typeof payload.tokens === 'object' ? payload.tokens as Record<string, unknown> : {}
  const currency = typeof payload.currency === 'string' && payload.currency !== 'XXX' && /^[A-Z]{3}$/.test(payload.currency)
    ? payload.currency : t('chat.activity.unspecifiedCurrency')
  const rows = [
    [t('chat.activity.reportedDuration'), duration(payload.reportedDurationMs)],
    [t('chat.activity.harnessDuration'), duration(payload.harnessDurationMs)],
    [t('chat.activity.reportedCost'), nativeNumber(payload.reportedCost) === undefined ? unavailable : `${format(payload.reportedCost)} (${currency})`],
    ...['inputTokens', 'outputTokens', 'cacheReadTokens', 'cacheWriteTokens'].map(key => [t(`chat.activity.${key}`), format(tokens[key])]),
    ...['contextTokens', 'contextWindow'].map(key => [t(`chat.activity.${key}`), format(payload[key])]),
  ]
  return <dl className="bob-session-metrics" style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1fr) auto', gap: '4px 12px', margin: '8px 0', fontSize: 12 }}>
    {rows.map(([label, value]) => <div key={label} style={{ display: 'contents' }}><dt>{label}</dt><dd style={{ margin: 0 }}>{value}</dd></div>)}
  </dl>
}

export function BobSessionClosure({ payload }: { payload: Record<string, unknown> }) {
  const t = useT()
  const status = payload.status === 'acknowledged' ? 'acknowledged' : payload.status === 'unsupported' ? 'unsupported' : 'unconfirmed'
  return <p>{t('chat.activity.closureStatus')} : {t(`chat.activity.${status}`)}</p>
}

export function BobCompactionPolicy({ payload }: { payload: Record<string, unknown> }) {
  const t = useT()
  const threshold = nativeNumber(payload.thresholdPercent)
  return <div><p>{t(payload.configuredByBobWork ? 'chat.activity.compactionPrivate' : 'chat.activity.compactionShared')}</p>
    <p>{t(payload.autoCompact ? 'chat.activity.automaticEnabled' : 'chat.activity.automaticDisabled')}{threshold === undefined ? '' : ` · ${t('chat.activity.compactionThreshold')} : ${threshold.toLocaleString()} %`}</p>
  </div>
}
