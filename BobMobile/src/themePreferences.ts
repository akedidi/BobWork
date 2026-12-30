export type ThemePreference = 'system' | 'light' | 'dark'
export function parseThemePreference(value: string | null): ThemePreference { return value === 'light' || value === 'system' ? value : 'dark' }
