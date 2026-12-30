import React from 'react'
import { Text, View } from 'react-native'
import type { Language } from '../i18n'
import { measurementRows } from '../bob/metrics'
import { useTheme } from '../theme'
export function BobMeasurements({ value, language }: { value: unknown; language: Language }) {
  const { colors } = useTheme()
  return <View testID="bob-measurements" style={{ gap: 6, paddingVertical: 8 }}>{measurementRows(value, language).map(([label, amount]) => <View key={label} style={{ flexDirection: 'row', gap: 8 }}><Text style={{ color: colors.textMuted, flex: 1, fontSize: 12 }}>{label}</Text><Text selectable style={{ color: colors.text, fontSize: 12 }}>{amount}</Text></View>)}</View>
}
