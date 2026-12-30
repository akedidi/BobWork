import React from 'react'
import { Text, View } from 'react-native'
import type { Language } from '../i18n'
import { useTheme } from '../theme'
import buildInfo from '../buildInfo.generated.json'

const labels = {
  fr: { title: 'À propos de Bob Mobile', version: 'Version', build: 'Compilation', date: 'Compilé le', unknown: 'Non disponible' },
  en: { title: 'About Bob Mobile', version: 'Version', build: 'Build', date: 'Built on', unknown: 'Unavailable' },
  es: { title: 'Acerca de Bob Mobile', version: 'Versión', build: 'Compilación', date: 'Compilado el', unknown: 'No disponible' },
}

/** Embedded metadata identifies this app, including in Desktop-connected mode. */
export function ApplicationInfoCard({ language }: { language: Language }) {
  const { colors, commonStyles } = useTheme()
  const copy = labels[language]
  const timestamp = buildInfo.builtAt ? Date.parse(buildInfo.builtAt) : NaN
  const rows = [
    [copy.version, buildInfo.version],
    [copy.build, buildInfo.buildId ?? copy.unknown],
    [copy.date, Number.isFinite(timestamp) ? new Date(timestamp).toLocaleString(language, { dateStyle: 'medium', timeStyle: 'long' }) : copy.unknown],
  ]
  return <View testID="app-build-info" style={[commonStyles.card, { gap: 10, marginBottom: 18 }]}>
    <Text accessibilityRole="header" style={{ color: colors.text, fontSize: 16, fontWeight: '600' }}>{copy.title}</Text>
    {rows.map(([label, value]) => <View key={label} style={{ gap: 3 }}>
      <Text style={{ color: colors.textMuted, fontSize: 12 }}>{label}</Text>
      <Text selectable style={{ color: colors.text, fontSize: 13 }}>{value}</Text>
    </View>)}
  </View>
}
