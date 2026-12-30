import React, { Fragment } from 'react'
import { View } from 'react-native'
import { useMarkdown } from 'react-native-marked'
import { normalizeAssistantMarkdown } from '../markdown'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'

export function MobileAgentMarkdown({ value }: { value: string }) {
  const { colors, commonStyles, scheme } = useTheme()

  const elements = useMarkdown(normalizeAssistantMarkdown(value), {
    colorScheme: scheme,
    theme: { colors: { text: colors.text, link: colors.accent, code: colors.text, border: colors.border } },
    styles: {
      text: { color: colors.text, fontSize: 16, lineHeight: 24 },
      paragraph: { marginTop: 0, marginBottom: 8 },
      code: { backgroundColor: colors.code, padding: 10, borderRadius: 8, marginVertical: 6 },
      codespan: { backgroundColor: colors.code, color: colors.text },
    },
  })
  return <View>{elements.map((element, index) => <Fragment key={index}>{element}</Fragment>)}</View>
}
