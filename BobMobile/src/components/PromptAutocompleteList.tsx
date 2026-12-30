import { Ionicons } from '@expo/vector-icons'
import React from 'react'
import { Pressable, ScrollView, StyleSheet, Text, View } from 'react-native'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import type { PromptAutocompleteItem } from '../promptAutocomplete'
import { promptCapabilityAppearance } from '../promptCapabilities'

function itemIcon(item: PromptAutocompleteItem) {
  if (item.kind === 'slash') return 'terminal-outline' as const
  if (item.kind === 'db') return 'server-outline' as const
  if (item.kind === 'mcp') return 'git-network-outline' as const
  if (item.kind === 'skill') return 'sparkles-outline' as const
  if (item.kind === 'integration') return 'link-outline' as const
  if (item.kind === 'agent') return 'person-outline' as const
  if (item.kind === 'team') return 'people-outline' as const
  if (item.kind === 'workflow') return 'git-branch-outline' as const
  if (item.kind === 'api') return 'code-slash-outline' as const
  return 'extension-puzzle-outline' as const
}

export function PromptAutocompleteList({
  items,
  title,
  onSelect,
}: {
  items: PromptAutocompleteItem[]
  title: string
  onSelect: (item: PromptAutocompleteItem) => void
}) {
  const { colors, scheme } = useTheme()
  const styles = useThemedStyles(themedStyles)

  if (items.length === 0) return null
  return (
    <View style={styles.popover} accessibilityRole="menu">
      <Text style={styles.title}>{title}</Text>
      <ScrollView style={styles.list} keyboardShouldPersistTaps="always" nestedScrollEnabled>
        {items.map(item => {
          const color = item.kind === 'slash' ? colors.text : promptCapabilityAppearance(scheme).colors[item.kind]
          return <Pressable testID={`prompt-autocomplete-${item.id}`} key={item.id} style={({ pressed }) => [styles.row, pressed && styles.pressed]} onPress={() => onSelect(item)} accessible accessibilityRole="button" accessibilityLabel={item.label} accessibilityHint={item.subtitle}>
            <View style={styles.icon}><Ionicons name={itemIcon(item)} size={16} color={color} /></View>
            <View style={styles.text}>
              <Text style={styles.label} numberOfLines={1}>{item.label}</Text>
              <Text style={styles.subtitle} numberOfLines={1}>{item.subtitle}</Text>
            </View>
          </Pressable>
        })}
      </ScrollView>
    </View>
  )
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  popover: { maxHeight: 238, marginBottom: 8, overflow: 'hidden', borderRadius: 18, borderWidth: StyleSheet.hairlineWidth, borderColor: colors.border, backgroundColor: colors.surface },
  title: { paddingHorizontal: 16, paddingTop: 12, paddingBottom: 6, color: colors.textMuted, fontSize: 12, fontWeight: '500' },
  list: { maxHeight: 200 },
  row: { minHeight: 52, flexDirection: 'row', alignItems: 'center', gap: 11, paddingHorizontal: 14, paddingVertical: 7 },
  icon: { width: 28, height: 28, alignItems: 'center', justifyContent: 'center' },
  text: { flex: 1, minWidth: 0 },
  label: { color: colors.text, fontSize: 14, fontWeight: '500' },
  subtitle: { color: colors.textMuted, fontSize: 11, marginTop: 2 },
  pressed: { backgroundColor: colors.surfaceRaised },
})
