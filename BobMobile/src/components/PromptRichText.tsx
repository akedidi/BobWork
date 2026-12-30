import React, { useMemo } from 'react'
import { StyleSheet, Text, View } from 'react-native'
import {
  humanizePromptCapabilityId,
  parsePromptCapabilities,
  promptCapabilityAppearance,
  PROMPT_CAPABILITY_LABELS,
  promptCapabilityKey,
  type PromptCapabilityOption,
} from '../promptCapabilities'
import { useTheme } from '../theme'

export function PromptRichText({
  value,
  capabilities,
  textColor,
}: {
  value: string
  capabilities: PromptCapabilityOption[]
  textColor: string
}) {
  const { scheme } = useTheme()
  const appearance = promptCapabilityAppearance(scheme)
  const catalog = useMemo(() => new Map(capabilities.map(item => [promptCapabilityKey(item), item])), [capabilities])
  const parts = useMemo(() => parsePromptCapabilities(value), [value])
  return (
    <View style={styles.content}>
      {parts.flatMap((part, index) => {
        if (part.type === 'capability') {
          const option = catalog.get(`${part.kind}:${part.id}`)
          const label = option?.label || humanizePromptCapabilityId(part.id)
          const color = appearance.colors[part.kind]
          return [
            <View key={`${part.kind}:${part.id}:${index}`} accessible style={[styles.capability, { backgroundColor: appearance.background }]} accessibilityLabel={`${PROMPT_CAPABILITY_LABELS[part.kind]} : ${label}`}>
              <Text style={[styles.label, { color }]} numberOfLines={1}>@{label}</Text>
            </View>,
          ]
        }
        return part.value.split(/(\s+)/).filter(Boolean).map((chunk, chunkIndex) => (
          <Text key={`text:${index}:${chunkIndex}`} selectable style={[styles.text, { color: textColor }]}>{chunk}</Text>
        ))
      })}
    </View>
  )
}

const styles = StyleSheet.create({
  content: { flexDirection: 'row', flexWrap: 'wrap', alignItems: 'baseline' },
  text: { fontSize: 16, lineHeight: 24 },
  capability: { minHeight: 24, maxWidth: '100%', flexDirection: 'row', alignItems: 'center', marginVertical: 1, paddingHorizontal: 6, borderRadius: 7 },
  label: { flexShrink: 1, fontSize: 16, lineHeight: 24, fontWeight: '500' },
})
