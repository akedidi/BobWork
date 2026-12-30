import { safeActivityDetail } from '../activity'
import React, { useState } from 'react'
import { Pressable, Text, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import type { Language } from '../i18n'
import type { MobileConversation } from '../mobileAgent/types'
import { qualityCopy } from '../mobileAgent/qualityCopy'
import { useTheme } from '../theme'

/** Only the explicit user-facing plan, verified files and outcome are shown. */
export function AgentRunSummary({ conversation, language }: { conversation: MobileConversation; language: Language }) {
  const { colors } = useTheme(), copy = qualityCopy(language)
  const [expanded, setExpanded] = useState(false)
  const result = conversation.result, plan = conversation.executionPlan
  if (!plan && (!result || (result.status === 'completed' && !result.files.length))) return null
  const label = result ? copy[result.status] : copy.planRunning
  const pending = result?.status !== 'planned' && !!(result?.pendingSteps.length || result?.issues.length)
  return <View testID="agent-run-summary" style={{ marginHorizontal: 20, marginVertical: 12, padding: 14, borderWidth: 1, borderColor: colors.border, borderRadius: 16, gap: 10 }}>
    <Pressable testID="agent-run-summary-toggle" accessibilityRole="button" accessibilityState={{ expanded }} accessibilityLabel={`${copy.title} · ${label}`} onPress={() => setExpanded(v => !v)} style={{ minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 10 }}><Ionicons name={pending ? 'alert-circle-outline' : result?.status === 'completed' ? 'checkmark-circle-outline' : 'list-outline'} size={21} color={pending ? colors.warning : colors.textMuted} /><Text style={{ flex: 1, color: colors.text, fontSize: 15 }}>{copy.title} · {label}</Text><Ionicons name={expanded ? 'chevron-up' : 'chevron-down'} size={17} color={colors.textMuted} /></Pressable>
    {!!plan && <Text style={{ color: colors.textMuted }}>{plan.steps.filter(s => s.status === 'completed').length}/{plan.steps.length} · {result?.status === 'planned' ? copy.planned : copy.planDone}</Text>}
    {(expanded || pending) && <>
      {!!plan && plan.steps.map((step, index) => <View key={`${index}-${step.step}`} style={{ flexDirection: 'row', gap: 8 }}><Text style={{ color: colors.textMuted }}>{step.status === 'completed' ? '✓' : step.status === 'blocked' ? '!' : step.status === 'in_progress' ? '◉' : '○'}</Text><Text style={{ color: colors.text, flex: 1 }}>{step.step} · {step.status === 'completed' ? copy.planDone : step.status === 'blocked' ? copy.planBlocked : step.status === 'in_progress' ? copy.planRunning : copy.planPending}</Text></View>)}
      {!!result?.issues.length && <Text accessibilityRole="alert" style={{ color: colors.warning }}>{copy.issues} · {result.issues.map(issue => issue === 'user-denied' ? copy.blocked : issue === 'previous-action-uncertain' || issue === 'manual-file-conflict' ? copy.resumeHint : safeActivityDetail(issue)).join(', ')}</Text>}
      {!!result?.files.length && <Text style={{ color: colors.textMuted }}>{result.files.join('\n')}</Text>}
    </>}
  </View>
}
