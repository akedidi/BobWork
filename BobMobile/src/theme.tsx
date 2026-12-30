import React, { createContext, useContext, useEffect, useMemo, useState } from 'react'
import { Appearance, StyleSheet, useColorScheme } from 'react-native'
import * as SecureStore from 'expo-secure-store'
import { parseThemePreference, type ThemePreference } from './themePreferences'

export type ThemeColors = Record<keyof typeof darkColors, string>
const darkColors = {
  background: '#212121', surface: '#181818', surfaceRaised: '#303030', border: '#424242', userBubble: '#303030', composer: '#303030',
  text: '#F4F4F5', textMuted: '#A1A1AA', accent: '#6FA8E8', accentSoft: '#253849',
  success: '#34D399', danger: '#FB7185', warning: '#FBBF24', white: '#FFFFFF',
  button: '#F4F4F5', buttonText: '#181818', code: '#111111',
}
const lightColors: ThemeColors = {
  background: '#FFFFFF', surface: '#F8F8F8', surfaceRaised: '#F0F0F0', border: '#DDDDDF', userBubble: '#EAF3FC', composer: '#FAFAFA',
  text: '#171717', textMuted: '#62626B', accent: '#175EA8', accentSoft: '#E5EFFB',
  success: '#087F5B', danger: '#BA2542', warning: '#8A5800', white: '#FFFFFF',
  button: '#202020', buttonText: '#FFFFFF', code: '#F1F1F3',
}
export const THEME_KEY = 'bob_mobile_theme_v1'
const makeCommonStyles = (colors: ThemeColors) => StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.background },
  content: { paddingHorizontal: 18, paddingBottom: 28 },
  title: { color: colors.text, fontSize: 26, fontWeight: '800', letterSpacing: -0.5 },
  subtitle: { color: colors.textMuted, fontSize: 14, lineHeight: 21 },
  card: { backgroundColor: colors.surface, borderWidth: 1, borderColor: colors.border, borderRadius: 16, padding: 16 },
  label: { color: colors.textMuted, fontSize: 12, fontWeight: '700', marginBottom: 7 },
  input: { minHeight: 48, borderRadius: 12, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surfaceRaised, color: colors.text, paddingHorizontal: 14, fontSize: 15 },
  primaryButton: { minHeight: 48, borderRadius: 12, backgroundColor: colors.button, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 18 },
  primaryButtonText: { maxWidth: '100%', flexShrink: 1, color: colors.buttonText, fontWeight: '800', fontSize: 15, textAlign: 'center' },
  secondaryButton: { minHeight: 44, borderRadius: 12, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surfaceRaised, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 14 },
  secondaryButtonText: { maxWidth: '100%', flexShrink: 1, color: colors.text, fontWeight: '700', textAlign: 'center' },
  empty: { flex: 1, minHeight: 320, alignItems: 'center', justifyContent: 'center', padding: 30, gap: 10 },
  emptyTitle: { color: colors.text, fontSize: 19, fontWeight: '800', textAlign: 'center' },
  emptyText: { color: colors.textMuted, textAlign: 'center', lineHeight: 20 },
})

const ThemeContext = createContext({ preference: 'dark' as ThemePreference, scheme: 'dark' as 'light' | 'dark', colors: darkColors as ThemeColors, commonStyles: makeCommonStyles(darkColors), setPreference: async (_value: ThemePreference) => {} })
export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const system = useColorScheme()
  const [preference, setValue] = useState<ThemePreference>('dark')
  const [loaded, setLoaded] = useState(false)
  useEffect(() => { let active = true; void SecureStore.getItemAsync(THEME_KEY).then(value => { if (active) setValue(parseThemePreference(value)) }).catch(() => {}).finally(() => { if (active) setLoaded(true) }); return () => { active = false } }, [])
  const scheme = preference === 'system' ? system === 'light' ? 'light' : 'dark' : preference
  useEffect(() => { if (loaded) Appearance.setColorScheme(preference === 'system' ? 'unspecified' : preference) }, [preference, loaded])
  const value = useMemo(() => {
    const colors = scheme === 'light' ? lightColors : darkColors
    return { preference, scheme, colors, commonStyles: makeCommonStyles(colors), setPreference: async (next: ThemePreference) => { await SecureStore.setItemAsync(THEME_KEY, next); setValue(next) } }
  }, [preference, scheme])
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>
}
export const useTheme = () => useContext(ThemeContext)
export function useThemedStyles<T>(factory: (colors: ThemeColors) => T): T { const { colors } = useTheme(); return useMemo(() => factory(colors), [factory, colors]) }
