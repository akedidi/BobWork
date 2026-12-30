import React, { useContext, useState } from 'react'
import { ActivityIndicator, Alert, Keyboard, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import { AppContext } from '../context/AppContext'
import type { Language } from '../i18n'
import { desktopCopy } from '../remote/copy'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'

export function DesktopPicker({ language, selected, compact = false, onSelected, onForgetActive, onAdd }: { language: Language; selected: boolean; compact?: boolean; onSelected: (id: string) => void; onForgetActive: (id: string) => void; onAdd: () => void }) {
  const { colors, commonStyles } = useTheme(), styles = useThemedStyles(themedStyles), copy = desktopCopy(language)
  const { ready, desktopLibraryError, retryDesktops, desktops, activeDesktopId, connected, switchingDesktop, renameDesktop, removeDesktop } = useContext(AppContext)
  const [editingId, setEditingId] = useState<string | null>(null), [name, setName] = useState(''), [busy, setBusy] = useState(false), [error, setError] = useState('')
  const disabled = busy || switchingDesktop
  async function work(action: () => Promise<void>) { if (disabled) return; setBusy(true); setError(''); try { await action() } catch { setError(copy.error) } finally { setBusy(false) } }
  return <>
    <Text style={styles.heading}>{copy.title}</Text>
    {!ready && <ActivityIndicator accessibilityLabel={copy.loading} color={colors.textMuted} />}
    <ScrollView testID="desktop-list" style={[styles.list, compact && { maxHeight: 220 }]} keyboardShouldPersistTaps="handled">
      {[...desktops].sort((a, b) => b.lastUsedAt.localeCompare(a.lastUsedAt)).map(profile => {
        const current = selected && activeDesktopId === profile.id
        return <View key={profile.id} style={[styles.card, current && styles.selected]}>
          <View style={styles.row}>
            <Pressable testID={`desktop-select-${profile.id}`} accessibilityRole="button" accessibilityLabel={profile.name} accessibilityState={{ selected: current, disabled }} disabled={disabled} style={styles.choice} onPress={() => onSelected(profile.id)}>
              <Ionicons name="laptop-outline" size={24} color={colors.text} />
              <View style={styles.flex}><Text style={styles.name} numberOfLines={1}>{profile.name}</Text><Text style={styles.host} numberOfLines={1}>{new URL(profile.serverUrl).host}</Text><Text style={[styles.status, current && { color: connected ? colors.success : colors.warning }]}>{current ? connected ? copy.connected : copy.offline : copy.saved}</Text></View>
              {current && <Ionicons name="checkmark" size={21} color={colors.text} />}
            </Pressable>
            <Pressable testID={`desktop-manage-${profile.id}`} accessibilityRole="button" accessibilityLabel={`${copy.manage} ${profile.name}`} disabled={disabled} style={styles.manage} onPress={() => { Keyboard.dismiss(); setEditingId(editingId === profile.id ? null : profile.id); setName(profile.name); setError('') }}><Ionicons name="ellipsis-horizontal" size={22} color={colors.textMuted} /></Pressable>
          </View>
          {editingId === profile.id && <View style={styles.editor}>
            <TextInput testID="desktop-name-edit" accessibilityLabel={copy.name} style={commonStyles.input} value={name} onChangeText={setName} editable={!disabled} maxLength={60} autoCorrect={false} />
            <View style={styles.buttons}><Pressable testID="desktop-rename-save" accessibilityRole="button" disabled={disabled || !name.trim()} style={styles.button} onPress={() => void work(async () => { await renameDesktop(profile.id, name); Keyboard.dismiss(); setEditingId(null) })}><Text style={styles.name}>{copy.save}</Text></Pressable><Pressable testID="desktop-forget" accessibilityRole="button" disabled={disabled} style={styles.button} onPress={() => Alert.alert(copy.forget, copy.forgetDescription, [{ text: copy.cancel, style: 'cancel' }, { text: copy.forget, style: 'destructive', onPress: () => { if (selected && activeDesktopId === profile.id) onForgetActive(profile.id); else void work(async () => { await removeDesktop(profile.id); setEditingId(null) }) } }])}><Text style={styles.danger}>{copy.forget}</Text></Pressable></View>
          </View>}
        </View>
      })}
      {desktopLibraryError && <View><Text accessibilityRole="alert" style={styles.danger}>{copy.unavailable}</Text><Pressable accessibilityRole="button" style={styles.button} onPress={retryDesktops}><Text style={styles.name}>{copy.retry}</Text></Pressable></View>}
      {ready && !desktopLibraryError && !desktops.length && <Text style={styles.help}>{copy.empty}</Text>}
    </ScrollView>
    {!!error && <Text accessibilityRole="alert" style={styles.danger}>{error}</Text>}
    {disabled && <ActivityIndicator testID="desktop-switching" color={colors.textMuted} />}
    <Pressable testID="connect-desktop" accessibilityRole="button" disabled={disabled || !ready || desktopLibraryError} style={styles.add} onPress={onAdd}><Ionicons name="add-circle-outline" size={23} color={colors.text} /><Text style={styles.name}>{copy.add}</Text><Ionicons name="qr-code-outline" size={20} color={colors.textMuted} /></Pressable>
    {!compact && <Text style={styles.help}>{copy.help}</Text>}
  </>
}
const themedStyles = (colors: ThemeColors) => StyleSheet.create({ heading: { color: colors.textMuted, fontSize: 13, fontWeight: '600', marginTop: 14, marginBottom: 8, paddingHorizontal: 12 }, list: { flexGrow: 0, maxHeight: 330 }, card: { borderRadius: 16, marginBottom: 5 }, selected: { backgroundColor: colors.surfaceRaised }, row: { flexDirection: 'row', alignItems: 'center' }, choice: { flex: 1, flexDirection: 'row', gap: 13, alignItems: 'center', padding: 14, minHeight: 82 }, flex: { flex: 1 }, name: { color: colors.text, fontSize: 15, fontWeight: '600' }, host: { color: colors.textMuted, fontSize: 11, marginTop: 3 }, status: { color: colors.textMuted, fontSize: 11, marginTop: 4 }, manage: { width: 44, minHeight: 48, justifyContent: 'center', alignItems: 'center' }, editor: { paddingHorizontal: 14, paddingBottom: 14, gap: 8 }, buttons: { flexDirection: 'row', flexWrap: 'wrap', gap: 10 }, button: { paddingVertical: 12, paddingRight: 12 }, danger: { color: colors.danger, fontSize: 13 }, add: { minHeight: 50, flexDirection: 'row', alignItems: 'center', gap: 12, padding: 14 }, help: { fontSize: 12, lineHeight: 18, color: colors.textMuted, paddingHorizontal: 14, paddingBottom: 10 } })
