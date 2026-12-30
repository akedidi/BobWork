import { Ionicons } from '@expo/vector-icons'
import * as Clipboard from 'expo-clipboard'
import React, { useEffect, useImperativeHandle, useRef, useState } from 'react'
import { ActivityIndicator, Alert, KeyboardAvoidingView, Platform, Pressable, ScrollView, Share, StyleSheet, Switch, Text, TextInput, View } from 'react-native'
import type { Language } from '../i18n'
import { extensionCopy } from '../mobileAgent/extensionCopy'
import { integrationUxCopy } from '../mobileAgent/integrationUxCopy'
import { isIntegration } from '../mobileAgent/integrationCatalog'
import { validateExtension, type MobileExtension } from '../mobileAgent/extensions'
import { pickExtensions, saveExtensions } from '../mobileAgent/extensionStore'
import { newId } from '../mobileAgent/types'
import { builtinSkill, builtinSkills } from '../mobileAgent/builtinSkills'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { pasteSkillText } from '../ui/skillText'

export function MobileExtensionsScreen({ visible, language, items, onChange, onClose, onIntegrations, ref }: { ref?: React.Ref<{ back: () => void }>; visible: boolean; language: Language; items: MobileExtension[]; onChange: (items: MobileExtension[]) => void; onClose: () => void; onIntegrations: () => void }) {
  const { colors, commonStyles } = useTheme(), styles = useThemedStyles(themedStyles), copy = extensionCopy(language)
  const [editing, setEditing] = useState<MobileExtension | null>(null), [search, setSearch] = useState(''), [busy, setBusy] = useState(false), [error, setError] = useState('')
  const [descriptionOpen, setDescriptionOpen] = useState(false), [selection, setSelection] = useState({ start: 0, end: 0 })
  const instructionsRef = useRef<TextInput>(null)
  const lock = useRef(false), bundled = editing ? builtinSkill(editing.id) : undefined
  const back = () => { if (!busy) editing ? setEditing(null) : onClose() }
  useImperativeHandle(ref, () => ({ back }))
  useEffect(() => { if (!visible) { setEditing(null); setSearch(''); setError('') } }, [visible])
  const edit = (item?: MobileExtension) => { setEditing(item ?? { id: newId(), name: '', description: '', kind: 'skill', enabled: true, instructions: '' }); setDescriptionOpen(Boolean(item?.description)); setSelection({ start: item?.instructions?.length ?? 0, end: item?.instructions?.length ?? 0 }); setError('') }
  const patch = (value: Partial<MobileExtension>) => setEditing(current => current ? { ...current, ...value } : null)
  async function commit(next: MobileExtension[]) { await saveExtensions(next); onChange(next) }
  async function save() {
    if (!editing || bundled || lock.current) return
    lock.current = true; setBusy(true); setError('')
    try {
      let item: MobileExtension
      try { item = validateExtension(editing) } catch { setError(copy.invalid); return }
      await commit([...items.filter(value => value.id !== item.id), item]); setEditing(null); setSearch('')
    } catch { setError(copy.storage) } finally { lock.current = false; setBusy(false) }
  }
  function paste(text: string) {
    if (!editing || bundled || busy) return
    if (!text) { setError(copy.pasteEmpty); return }
    try {
      const result = pasteSkillText(editing.instructions ?? '', text, selection)
      patch({ instructions: result.text }); setSelection(result.selection); setError(''); instructionsRef.current?.focus()
    } catch { setError(copy.tooLong) }
  }
  async function pasteClipboard() {
    try { paste(await Clipboard.getStringAsync()) } catch { setError(copy.pasteFailed) }
  }
  async function toggle(item: MobileExtension, enabled: boolean) {
    if (lock.current) return
    lock.current = true; setBusy(true)
    try { await commit(items.map(value => value.id === item.id ? { ...value, enabled } : value)) } catch { Alert.alert(copy.title, copy.storage) } finally { lock.current = false; setBusy(false) }
  }
  async function importFile() {
    if (lock.current) return
    lock.current = true; setBusy(true)
    try {
      const imported = await pickExtensions()
      if (imported.some(isIntegration)) { Alert.alert(copy.title, integrationUxCopy(language).noImport); return }
      if (imported.length) { await commit([...items, ...imported]); if (imported.length === 1) edit(imported[0]) }
    } catch { Alert.alert(copy.title, copy.importFailed) } finally { lock.current = false; setBusy(false) }
  }
  function remove(item: MobileExtension) {
    Alert.alert(copy.remove, copy.removeConfirm, [{ text: copy.cancel, style: 'cancel' }, { text: copy.remove, style: 'destructive', onPress: () => {
      if (lock.current) return
      lock.current = true; setBusy(true)
      void commit(items.filter(value => value.id !== item.id)).then(() => setEditing(null)).catch(() => Alert.alert(copy.title, copy.storage)).finally(() => { lock.current = false; setBusy(false) })
    } }])
  }
  const field = (label: string, value: string, onChangeText: (value: string) => void, id: string) => <View style={styles.field}><Text style={commonStyles.label}>{label}</Text><TextInput testID={id} accessibilityLabel={label} style={commonStyles.input} value={value} onChangeText={onChangeText} editable={!busy} maxLength={id === 'extension-name' ? 100 : 1000} autoCapitalize="sentences" autoCorrect={false} placeholder={id === 'extension-name' ? copy.skillNameHint : undefined} placeholderTextColor={colors.textMuted} /></View>
  if (!visible) return null
  const list = items.filter(item => !isIntegration(item) && `${item.name} ${item.description}`.toLocaleLowerCase().includes(search.toLocaleLowerCase()))
  return <KeyboardAvoidingView testID="skills-screen" style={styles.flex} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
    <View style={styles.header}><Pressable testID="extensions-close" accessibilityRole="button" accessibilityLabel={editing ? copy.cancel : copy.close} style={styles.iconButton} onPress={back}><Ionicons name={editing ? 'chevron-back' : 'close'} size={24} color={colors.text} /></Pressable><Text style={styles.title} numberOfLines={1}>{editing ? editing.name || copy.addSkill : 'Skills'}</Text>{!editing ? <Pressable testID="extension-add" accessibilityRole="button" accessibilityLabel={copy.addSkill} style={styles.iconButton} disabled={busy} onPress={() => edit()}><Ionicons name="add" color={colors.text} size={25} /></Pressable> : !bundled && <Pressable testID="extension-save-button" accessibilityRole="button" accessibilityLabel={copy.save} style={styles.save} disabled={busy || !editing.name.trim() || !editing.instructions?.trim()} onPress={() => void save()}>{busy ? <ActivityIndicator color={colors.accent} /> : <Text style={[styles.saveText, (!editing.name.trim() || !editing.instructions?.trim()) && styles.disabled]}>{copy.save}</Text>}</Pressable>}</View>
    <ScrollView key={editing?.id ?? 'library'} testID="extensions-content" contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled">
      {editing ? bundled ? <><Text testID="builtin-skill-info" style={styles.hint}>{copy.builtinDetail}</Text><Text style={styles.label}>{bundled.group}</Text><Text style={styles.hint}>{editing.description}</Text><Text testID="builtin-skill-instructions" selectable style={styles.instructions}>{editing.instructions}</Text></> : <>
        <Text style={styles.hint}>{copy.createHint}</Text>
        {field(copy.skillName, editing.name, name => patch({ name }), 'extension-name')}
        <View style={styles.field}>
          <View style={styles.instructionsHeading}><Text style={[commonStyles.label, styles.flex]}>{copy.skillInstructions}</Text><View pointerEvents={busy ? 'none' : 'auto'}>{Clipboard.isPasteButtonAvailable ? <Clipboard.ClipboardPasteButton testID="extension-paste" accessibilityLabel={copy.paste} acceptedContentTypes={['plain-text']} style={styles.paste} backgroundColor={colors.surfaceRaised} foregroundColor={colors.text} onPress={data => { if (data.type === 'text') paste(data.text) }} /> : <Pressable testID="extension-paste" accessibilityRole="button" accessibilityLabel={copy.paste} style={styles.paste} disabled={busy} onPress={() => void pasteClipboard()}><Text style={styles.saveText}>{copy.paste}</Text></Pressable>}</View></View>
          <TextInput ref={instructionsRef} testID="extension-instructions" accessibilityLabel={copy.skillInstructions} style={[commonStyles.input, styles.multiline]} value={editing.instructions ?? ''} onChangeText={instructions => { patch({ instructions }); setError('') }} selection={selection} onSelectionChange={event => setSelection(event.nativeEvent.selection)} multiline editable={!busy} autoCapitalize="none" autoCorrect={false} placeholder={copy.skillTextHint} placeholderTextColor={colors.textMuted} />
        </View>
        {error ? <Text accessibilityRole="alert" style={{ color: colors.danger }}>{error}</Text> : null}
        <Pressable testID="extension-description-toggle" accessibilityRole="button" accessibilityState={{ expanded: descriptionOpen }} style={styles.optional} onPress={() => setDescriptionOpen(value => !value)}><Text style={styles.hint}>{copy.optionalDescription}</Text><Ionicons name={descriptionOpen ? 'chevron-up' : 'chevron-down'} size={16} color={colors.textMuted} /></Pressable>
        {descriptionOpen && field(copy.description, editing.description, description => patch({ description }), 'extension-description')}
        {items.some(value => value.id === editing.id) && <Pressable accessibilityRole="button" style={styles.delete} disabled={busy} onPress={() => remove(editing)}><Text style={{ color: colors.danger }}>{copy.remove}</Text></Pressable>}
      </> : <>
        <Pressable testID="extension-create" accessibilityRole="button" style={commonStyles.primaryButton} disabled={busy} onPress={() => edit()}><Text style={commonStyles.primaryButtonText}>{copy.addSkill}</Text></Pressable>
        <Text testID="skill-create-hint" style={styles.hint}>{copy.createHint}</Text>
        <Text testID="builtin-skills-summary" style={styles.hint}>{copy.builtinSummary.replace('{count}', String(builtinSkills.length))}</Text>
        <TextInput testID="extensions-search" accessibilityLabel={copy.search} autoCorrect={false} autoCapitalize="none" style={commonStyles.input} value={search} onChangeText={setSearch} placeholder={copy.search} placeholderTextColor={colors.textMuted} />
        {list.map(item => <View key={item.id} style={styles.row}><Pressable testID={`extension-edit-${item.id}`} accessibilityRole="button" accessibilityLabel={item.name} style={styles.rowCopy} disabled={busy} onPress={() => edit(item)}><Ionicons name={item.kind === 'plugin' ? 'extension-puzzle-outline' : 'sparkles-outline'} color={colors.accent} size={23} /><View style={styles.flex}><Text style={styles.label}>{item.name}</Text><Text style={styles.hint} numberOfLines={2}>{item.description}</Text></View></Pressable><Switch accessibilityLabel={`${item.name} · ${item.enabled ? copy.enabled : copy.disabled}`} testID={`extension-toggle-${item.id}`} value={item.enabled} disabled={busy} onValueChange={value => void toggle(item, value)} trackColor={{ false: colors.border, true: colors.accent }} /></View>)}
        <Text style={styles.hint}>{copy.importHint}</Text><Pressable testID="extension-import" accessibilityRole="button" style={commonStyles.secondaryButton} disabled={busy} onPress={() => void importFile()}><Text style={commonStyles.secondaryButtonText}>{copy.import}</Text></Pressable><Pressable style={commonStyles.secondaryButton} onPress={() => void Share.share({ title: 'Skills', message: JSON.stringify({ version: 1, extensions: items.filter(item => !isIntegration(item) && !builtinSkill(item.id)).map(validateExtension) }, null, 2) })}><Text style={commonStyles.secondaryButtonText}>{copy.export}</Text></Pressable>
        <Pressable testID="extensions-integrations" accessibilityRole="button" style={styles.row} onPress={onIntegrations}><Ionicons name="link-outline" color={colors.accent} size={23} /><View style={styles.flex}><Text style={styles.label}>{language === 'en' ? 'Integrations' : language === 'es' ? 'Integraciones' : 'Intégrations'}</Text><Text style={styles.hint}>{language === 'en' ? 'Services, APIs, MCP and databases' : language === 'es' ? 'Servicios, API, MCP y bases de datos' : 'Services, API, MCP et bases de données'}</Text></View><Ionicons name="chevron-forward" color={colors.textMuted} size={18} /></Pressable>
      </>}
    </ScrollView>
  </KeyboardAvoidingView>
}
const themedStyles = (colors: ThemeColors) => StyleSheet.create({ flex: { flex: 1 }, header: { minHeight: 66, flexDirection: 'row', alignItems: 'center', gap: 9, paddingHorizontal: 12, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.border }, iconButton: { minWidth: 44, minHeight: 44, alignItems: 'center', justifyContent: 'center' }, title: { flex: 1, fontSize: 21, fontWeight: '700', color: colors.text }, save: { minHeight: 44, minWidth: 80, alignItems: 'center', justifyContent: 'center' }, saveText: { color: colors.accent, fontWeight: '600', fontSize: 14 }, disabled: { opacity: .4 }, content: { padding: 22, gap: 18, paddingBottom: 48 }, hint: { fontSize: 12, lineHeight: 19, color: colors.textMuted }, label: { fontSize: 15, fontWeight: '600', color: colors.text }, instructionsHeading: { flexDirection: 'row', alignItems: 'center', gap: 8 }, paste: { width: 110, height: 44, alignItems: 'center', justifyContent: 'center' }, optional: { minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 8 }, row: { flexDirection: 'row', alignItems: 'center', gap: 10, borderWidth: 1, borderColor: colors.border, borderRadius: 16, padding: 14 }, rowCopy: { flex: 1, flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 44 }, field: { gap: 7 }, multiline: { minHeight: 240, paddingTop: 12, textAlignVertical: 'top' }, instructions: { color: colors.text, fontSize: 14, lineHeight: 22 }, delete: { minHeight: 44, padding: 16, alignItems: 'center' } })
