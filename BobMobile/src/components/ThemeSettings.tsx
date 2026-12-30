import React, { useState } from 'react'
import { Alert, Pressable, Text, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import type { Language } from '../i18n'
import { useTheme } from '../theme'

export function ThemeSettings({ language }: { language: Language }) {
  const { colors, preference, setPreference } = useTheme()
  const [busy, setBusy] = useState(false)
  const labels = { fr: ['Apparence', 'Système', 'Clair', 'Sombre', 'Impossible d’enregistrer le thème.'], en: ['Appearance', 'System', 'Light', 'Dark', 'Could not save the theme.'], es: ['Apariencia', 'Sistema', 'Claro', 'Oscuro', 'No se pudo guardar el tema.'] }[language]
  return <View style={{ gap: 12 }}><Text style={{ color: colors.text, fontSize: 16, fontWeight: '600' }}>{labels[0]}</Text><View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>{(['system', 'light', 'dark'] as const).map((value, i) => <Pressable key={value} testID={`theme-${value}`} accessibilityRole="radio" accessibilityState={{ selected: preference === value }} disabled={busy} onPress={() => { setBusy(true); void setPreference(value).catch(() => Alert.alert(labels[0]!, labels[4])).finally(() => setBusy(false)) }} style={{ flexGrow: 1, minHeight: 46, paddingHorizontal: 12, borderRadius: 14, flexDirection: 'row', justifyContent: 'center', alignItems: 'center', gap: 8, borderWidth: 1, borderColor: preference === value ? colors.text : colors.border, backgroundColor: preference === value ? colors.surfaceRaised : colors.background }}><Ionicons name={value === 'light' ? 'sunny-outline' : value === 'dark' ? 'moon-outline' : 'phone-portrait-outline'} size={18} color={colors.text} /><Text style={{ color: colors.text, fontSize: 13 }}>{labels[i + 1]}</Text></Pressable>)}</View></View>
}
