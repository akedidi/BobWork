import { bobFeatureCopy } from '../bob/copy'
import { BobMeasurements } from './BobMeasurements'
import React, { useState } from 'react'
import { ActivityIndicator, Platform, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import { activityCopy, activityFailed, activityTime, activityTitle, isVisibleActivity, safeActivityDetail, type ActivityEvent } from '../activity'
import type { Language } from '../i18n'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'

export function ActivityTimeline({ events, language, running = false, error = false, onRetry, testID = 'activity', compact = false }: {
  events: ActivityEvent[]; language: Language; running?: boolean; error?: boolean; onRetry?: () => void; testID?: string; compact?: boolean
}) {
  const { colors } = useTheme(), styles = useThemedStyles(themedStyles), copy = activityCopy(language)
  const [expanded, setExpanded] = useState(false), [limit, setLimit] = useState(40)
  const [detailId, setDetailId] = useState<string | null>(null)
  const visible = events.filter(isVisibleActivity), latest = visible[visible.length - 1]
  if (!visible.length && !running && !error) return null
  return <View style={[styles.panel, compact && !expanded && styles.compactPanel]} testID={testID}>
    <Pressable testID={`${testID}-toggle`} accessibilityRole="button" accessibilityLabel={copy.title} accessibilityValue={{ text: String(visible.length) }} accessibilityState={{ expanded }} onPress={() => setExpanded(value => !value)} style={[styles.header, compact && !expanded && styles.compactHeader]}>
      {running ? <ActivityIndicator size="small" color={colors.accent} /> : <Ionicons name="list-outline" size={19} color={colors.textMuted} />}
      <View style={styles.flex}><Text style={[styles.title, compact && !expanded && styles.compactTitle]}>{copy.title} · {visible.length}</Text>{(!compact || expanded || running) && <Text style={styles.subtitle} numberOfLines={1}>{latest ? activityTitle(latest, language) : copy.empty}</Text>}</View>
      <Ionicons name={expanded ? 'chevron-up' : 'chevron-down'} size={17} color={colors.textMuted} />
    </Pressable>
    {error && <Pressable testID={`${testID}-retry`} accessibilityRole="button" onPress={onRetry} style={styles.retry}><Text style={styles.error}>{copy.loadFailed} · {copy.retry}</Text></Pressable>}
    {expanded && <ScrollView testID={`${testID}-steps`} style={styles.steps} nestedScrollEnabled keyboardShouldPersistTaps="handled">
      {visible.length > limit && <Pressable accessibilityRole="button" onPress={() => setLimit(value => value + 40)} style={styles.more}><Text style={styles.subtitle}>{copy.earlier} ({visible.length - limit})</Text></Pressable>}
      {visible.slice(-limit).map(event => {
        const failed = activityFailed(event), open = detailId === event.id
        let plan: { step: string; status: string }[] = []
        let detail = event.content || (event.payload ? JSON.stringify(event.payload) : activityTitle(event, language))
        try {
          const value = JSON.parse(detail)
          detail = JSON.stringify(value, null, 2)
          if (['update_plan', 'update_todo_list', 'todo_write'].includes(event.toolName ?? '') && Array.isArray(value?.plan)) plan = value.plan.filter((step: { step?: unknown; status?: unknown }) => typeof step?.step === 'string' && typeof step?.status === 'string')
        } catch { /* Plain-text command output remains readable. */ }
        return <View key={event.id} style={styles.event}>
          <Pressable testID={`${testID}-event-${event.id}`} accessibilityRole="button" accessibilityLabel={activityTitle(event, language)} accessibilityValue={{ text: activityTime(event, language) }} accessibilityState={{ expanded: open }} accessibilityHint={copy.details} onPress={() => setDetailId(open ? null : event.id)} style={styles.row}>
            <Ionicons name={failed ? 'alert-circle-outline' : event.eventType === 'tool_started' ? 'play-circle-outline' : 'checkmark-circle-outline'} size={15} color={failed ? colors.warning : colors.textMuted} />
            <Text style={[styles.eventTitle, failed && styles.error]}>{activityTitle(event, language)}</Text>
            <Text style={styles.time}>{activityTime(event, language)}</Text>
            <Ionicons name={open ? 'chevron-up' : 'chevron-down'} size={12} color={colors.textMuted} />
          </Pressable>
          {open && <View testID={`${testID}-detail-${event.id}`} style={styles.detail}>
            <Text selectable style={styles.subtitle}>{[event.toolName, event.createdAt ? new Date(event.createdAt).toLocaleString(language) : copy.unavailable].filter(Boolean).join(' · ')}</Text>
            {event.eventType === 'compaction_policy' && event.payload ? <Text style={styles.eventTitle}>{event.payload.configuredByBobWork ? bobFeatureCopy(language).privatePolicy : bobFeatureCopy(language).nativePolicy} · {String(event.payload.thresholdPercent ?? '—')} %</Text> : event.eventType === 'session_closed' && event.payload?.status && event.payload.status !== 'acknowledged' ? <Text style={styles.error}>{bobFeatureCopy(language).closureUnconfirmed}</Text> : event.eventType === 'session_metrics' ? <BobMeasurements language={language} value={event.payload ?? (() => { try { return JSON.parse(event.content ?? '{}') } catch { return {} } })()} /> : plan.length ? plan.map((step, index) => <View key={index} style={styles.planStep}><Ionicons name={step.status === 'completed' ? 'checkmark-circle' : step.status === 'in_progress' ? 'play-circle-outline' : 'ellipse-outline'} size={16} color={step.status === 'completed' ? colors.success : colors.textMuted} /><Text selectable style={styles.eventTitle}>{step.step}</Text></View>) : <Text selectable style={styles.code}>{safeActivityDetail(detail)}</Text>}
          </View>}
        </View>
      })}
      {running && <Text style={styles.pending}>{copy.live}…</Text>}
    </ScrollView>}
  </View>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  compactPanel: { borderWidth: 0, backgroundColor: 'transparent', marginVertical: 0 },
  compactHeader: { minHeight: 44, paddingVertical: 7, paddingHorizontal: 0 },
  compactTitle: { color: colors.textMuted, fontSize: 12, fontWeight: '400' },
  panel: { borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surface, borderRadius: 15, overflow: 'hidden', marginVertical: 9 },
  flex: { flex: 1, minWidth: 0 }, header: { flexDirection: 'row', alignItems: 'center', gap: 10, padding: 13, minHeight: 60 },
  title: { color: colors.text, fontSize: 13, fontWeight: '600', lineHeight: 21 }, subtitle: { color: colors.textMuted, fontSize: 12, lineHeight: 19 },
  steps: { maxHeight: 330, borderTopWidth: 1, borderTopColor: colors.border }, event: { borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: colors.border },
  row: { flexDirection: 'row', gap: 7, alignItems: 'center', paddingHorizontal: 11, paddingVertical: 12, minHeight: 48 },
  eventTitle: { flex: 1, minWidth: 0, color: colors.text, fontSize: 12, lineHeight: 19 }, time: { color: colors.textMuted, fontSize: 11, fontVariant: ['tabular-nums'] },
  error: { color: colors.warning }, detail: { padding: 12, paddingTop: 0, gap: 8 }, code: { color: colors.text, fontSize: 11, lineHeight: 18, fontFamily: Platform.OS === 'ios' ? 'Menlo' : 'monospace' },
  more: { minHeight: 44, alignItems: 'center', justifyContent: 'center' }, pending: { color: colors.accent, fontSize: 12, padding: 12 }, retry: { padding: 12 },
  planStep: { flexDirection: 'row', gap: 8, alignItems: 'center', paddingVertical: 5 },
})
