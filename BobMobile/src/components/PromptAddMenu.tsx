import { Ionicons } from '@expo/vector-icons'
import React, { useEffect, useMemo, useRef, useState } from 'react'
import { InteractionManager, Keyboard, KeyboardAvoidingView, Modal, Platform, Pressable, SectionList, StyleSheet, Text, TextInput, useWindowDimensions, View } from 'react-native'
import { useSafeAreaInsets } from 'react-native-safe-area-context'
import type { TranslationKey } from '../i18n'
import { normalizePromptSearch } from '../promptAutocomplete'
import type { PromptCapabilityKind, PromptCapabilityOption } from '../promptCapabilities'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'

type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string
type MenuAction = 'file' | 'photo' | 'camera'
type IconName = React.ComponentProps<typeof Ionicons>['name']
type MenuSection = { key: PromptCapabilityKind; title: string; data: PromptCapabilityOption[] }

const CAPABILITY_SECTIONS: Array<{ kind: PromptCapabilityKind; label?: TranslationKey; title?: string }> = [
  { kind: 'skill', label: 'skills' }, { kind: 'plugin', label: 'plugins' },
  { kind: 'agent', label: 'agents' }, { kind: 'integration', label: 'integrations' },
  { kind: 'api', title: 'API' }, { kind: 'mcp', title: 'MCP' },
  { kind: 'db', label: 'databases' }, { kind: 'team', title: 'Teams' },
  { kind: 'workflow', title: 'Workflows' }, { kind: 'audio', title: 'Audio' },
]

function capabilityIcon(kind: PromptCapabilityKind): IconName {
  if (kind === 'mcp') return 'git-network-outline'
  if (kind === 'api') return 'code-slash-outline'
  if (kind === 'skill') return 'sparkles-outline'
  if (kind === 'integration') return 'link-outline'
  if (kind === 'agent') return 'person-outline'
  if (kind === 'db') return 'server-outline'
  if (kind === 'audio') return 'mic-outline'
  return 'extension-puzzle-outline'
}

export function PromptAddMenu({ visible, capabilities, initialKind, t, onClose, onAddFile, onAddPhoto, onCamera, onInsertCapability, onManageExtensions, onManageIntegrations, manageExtensionsLabel, manageIntegrationsLabel, onBeforeOpen }: {
  visible: boolean
  capabilities: PromptCapabilityOption[]
  initialKind?: PromptCapabilityKind
  t: Translate
  onClose: () => void
  onAddFile: () => void
  onAddPhoto: () => void
  onCamera: () => void
  onInsertCapability: (option: PromptCapabilityOption) => void
  onManageExtensions?: () => void
  onManageIntegrations?: () => void
  manageExtensionsLabel?: string
  manageIntegrationsLabel?: string
  onBeforeOpen?: () => void
}) {
  const { colors } = useTheme()
  const styles = useThemedStyles(themedStyles)
  const insets = useSafeAreaInsets()
  const { height } = useWindowDimensions()
  const [presented, setPresented] = useState(false)
  const prepareOpen = useRef(onBeforeOpen)
  prepareOpen.current = onBeforeOpen
  const [catalogOpen, setCatalogOpen] = useState(false)
  const [search, setSearch] = useState('')
  const pendingAction = useRef<(() => void) | null>(null)
  const finishDismiss = () => { const action = pendingAction.current; pendingAction.current = null; action?.() }

  useEffect(() => {
    if (visible) { setSearch(''); setCatalogOpen(Boolean(initialKind)) }
  }, [visible, initialKind])

  useEffect(() => {
    if (!visible) { setPresented(false); return }
    let active = true
    const show = () => { if (active) setPresented(true) }
    // A native sheet and a dismissing keyboard must not compete for the same
    // presentation/layout transition, especially on a folding display.
    const subscription = Keyboard.addListener('keyboardDidHide', show)
    prepareOpen.current?.()
    Keyboard.dismiss()
    if (Platform.OS !== 'ios' || !Keyboard.isVisible()) show()
    return () => { active = false; subscription.remove() }
  }, [visible])

  const sections = useMemo<MenuSection[]>(() => {
    const query = normalizePromptSearch(search.trim())
    return CAPABILITY_SECTIONS.filter(section => !initialKind || section.kind === initialKind).flatMap(section => {
      const title = section.label ? t(section.label) : section.title!
      const data = capabilities.filter(option => option.kind === section.kind && (!query || normalizePromptSearch(`${title} ${option.label} ${option.detail ?? ''}`).includes(query)))
      return data.length ? [{ key: section.kind, title, data }] : []
    })
  }, [capabilities, initialKind, search, t])

  const run = (action: () => void) => {
    Keyboard.dismiss()
    pendingAction.current = action
    onClose()
    if (Platform.OS !== 'ios') InteractionManager.runAfterInteractions(finishDismiss)
  }
  const actions: Array<{ id: MenuAction; label: string; accessibilityLabel: string; icon: IconName; onPress: () => void }> = [
    { id: 'camera', label: t('plusCamera'), accessibilityLabel: t('takePhoto'), icon: 'camera-outline', onPress: onCamera },
    { id: 'photo', label: t('plusPhotos'), accessibilityLabel: t('attachPhoto'), icon: 'images-outline', onPress: onAddPhoto },
    { id: 'file', label: t('files'), accessibilityLabel: t('attachFile'), icon: 'document-outline', onPress: onAddFile },
  ]

  return (
    <Modal visible={visible && presented} transparent animationType="slide" onRequestClose={onClose} onDismiss={finishDismiss}>
      <KeyboardAvoidingView style={styles.overlay} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
        <Pressable testID="prompt-add-dismiss" accessibilityRole="button" accessibilityLabel={t('cancel')} style={StyleSheet.absoluteFill} onPress={onClose} />
        <View testID="prompt-add-sheet" accessibilityViewIsModal style={[styles.sheet, { paddingBottom: Math.max(insets.bottom, 16) }]}>
          <View style={styles.handle} />
          {catalogOpen ? <View style={[styles.catalog, { height: Math.min(540, height * .72) }]}>
            <View style={styles.header}>
              <Pressable testID="prompt-tools-back" accessibilityRole="button" accessibilityLabel={t('back')} style={styles.headerButton} onPress={() => { Keyboard.dismiss(); setCatalogOpen(false); setSearch('') }}><Ionicons name="chevron-back" size={22} color={colors.text} /></Pressable>
              <Text style={styles.title} accessibilityRole="header">{t('plusTools')}</Text>
              <Pressable testID="prompt-add-close" accessibilityRole="button" accessibilityLabel={t('cancel')} style={styles.headerButton} onPress={onClose}><Ionicons name="close" size={21} color={colors.textMuted} /></Pressable>
            </View>
            <View style={styles.search}>
              <Ionicons name="search" size={18} color={colors.textMuted} />
              <TextInput testID="prompt-tools-search" accessibilityLabel={t('plusSearch')} value={search} onChangeText={setSearch} style={styles.searchInput} placeholder={t('plusSearch')} placeholderTextColor={colors.textMuted} autoCapitalize="none" autoCorrect={false} returnKeyType="search" />
            </View>
            <SectionList style={styles.list} sections={sections} keyExtractor={option => `${option.kind}:${option.id}`} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" stickySectionHeadersEnabled showsVerticalScrollIndicator={false}
              renderSectionHeader={({ section }) => <View style={styles.sectionHeader} accessibilityRole="header"><Text style={styles.sectionTitle}>{section.title}</Text></View>}
              renderItem={({ item }) => <Pressable testID={`prompt-capability-${item.kind}-${item.id}`} accessibilityRole="button" accessibilityLabel={item.label} accessibilityHint={item.detail || undefined} style={({ pressed }) => [styles.resourceRow, pressed && styles.pressed]} onPress={() => run(() => onInsertCapability(item))}>
                <Ionicons name={capabilityIcon(item.kind)} size={21} color={colors.text} /><Text style={styles.resourceName} numberOfLines={1}>{item.label}</Text>
              </Pressable>}
              ListEmptyComponent={<Text style={styles.empty}>{t('noCatalogResults')}</Text>}
            />
            {onManageExtensions && <Pressable testID="prompt-manage-extensions" accessibilityRole="button" style={({ pressed }) => [styles.manageRow, pressed && styles.pressed]} onPress={() => run(onManageExtensions)}><Ionicons name="options-outline" size={21} color={colors.textMuted} /><Text style={styles.manageText}>{manageExtensionsLabel ?? t('plusManage')}</Text><Ionicons name="chevron-forward" size={17} color={colors.textMuted} /></Pressable>}
            {onManageIntegrations && <Pressable testID="prompt-manage-integrations" accessibilityRole="button" style={({ pressed }) => [styles.manageRow, pressed && styles.pressed]} onPress={() => run(onManageIntegrations)}><Ionicons name="link-outline" size={21} color={colors.textMuted} /><Text style={styles.manageText}>{manageIntegrationsLabel ?? t('integrations')}</Text><Ionicons name="chevron-forward" size={17} color={colors.textMuted} /></Pressable>}
          </View> : <View testID="prompt-add-home">
            <View style={styles.quickActions}>{actions.map(action => <Pressable key={action.id} testID={`prompt-add-${action.id}`} accessibilityRole="button" accessibilityLabel={action.accessibilityLabel} style={({ pressed }) => [styles.quickAction, pressed && styles.pressed]} onPress={() => run(action.onPress)}>
              <Ionicons name={action.icon} size={27} color={colors.text} /><Text style={styles.quickLabel} numberOfLines={2}>{action.label}</Text>
            </Pressable>)}</View>
            <View style={styles.divider} />
            <Pressable testID="prompt-open-tools" accessibilityRole="button" style={({ pressed }) => [styles.toolsRow, pressed && styles.pressed]} onPress={() => setCatalogOpen(true)}><Ionicons name="extension-puzzle-outline" size={22} color={colors.text} /><Text style={styles.toolsLabel}>{t('plusTools')}</Text><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable>
          </View>}
        </View>
      </KeyboardAvoidingView>
    </Modal>
  )
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  overlay: { flex: 1, justifyContent: 'flex-end', backgroundColor: 'rgba(0,0,0,.32)' },
  sheet: { width: '100%', maxWidth: 560, maxHeight: '86%', alignSelf: 'center', backgroundColor: colors.surface, borderTopLeftRadius: 26, borderTopRightRadius: 26, paddingHorizontal: 18, paddingTop: 10 },
  handle: { width: 34, height: 4, borderRadius: 2, backgroundColor: colors.border, alignSelf: 'center', marginBottom: 18 },
  quickActions: { flexDirection: 'row', gap: 10 },
  quickAction: { flex: 1, minWidth: 0, minHeight: 92, paddingHorizontal: 6, paddingVertical: 16, gap: 10, alignItems: 'center', justifyContent: 'center', borderRadius: 16, backgroundColor: colors.surfaceRaised },
  quickLabel: { color: colors.text, fontSize: 14, fontWeight: '500', textAlign: 'center' },
  divider: { height: StyleSheet.hairlineWidth, backgroundColor: colors.border, marginTop: 18, marginBottom: 4 },
  toolsRow: { minHeight: 58, flexDirection: 'row', alignItems: 'center', gap: 14, paddingHorizontal: 8, paddingVertical: 12, borderRadius: 12 },
  toolsLabel: { flex: 1, color: colors.text, fontSize: 16, fontWeight: '500' },
  catalog: { flexShrink: 1 },
  header: { flexDirection: 'row', alignItems: 'center', marginTop: -10, marginBottom: 12 },
  headerButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  title: { flex: 1, color: colors.text, fontSize: 17, fontWeight: '600', textAlign: 'center' },
  search: { minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 12, marginBottom: 8, borderRadius: 12, backgroundColor: colors.surfaceRaised },
  searchInput: { flex: 1, minWidth: 0, color: colors.text, fontSize: 15, paddingVertical: 11 },
  list: { flex: 1 },
  sectionHeader: { minHeight: 32, justifyContent: 'center', paddingHorizontal: 8, backgroundColor: colors.surface },
  sectionTitle: { color: colors.textMuted, fontSize: 12, fontWeight: '500' },
  resourceRow: { minHeight: 50, flexDirection: 'row', alignItems: 'center', gap: 14, paddingHorizontal: 10, paddingVertical: 12, borderRadius: 10 },
  resourceName: { flex: 1, minWidth: 0, color: colors.text, fontSize: 15, fontWeight: '400' },
  manageRow: { minHeight: 54, paddingHorizontal: 10, paddingTop: 12, flexDirection: 'row', alignItems: 'center', gap: 14, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: colors.border },
  manageText: { flex: 1, color: colors.textMuted, fontSize: 14 },
  pressed: { backgroundColor: colors.border },
  empty: { paddingVertical: 28, color: colors.textMuted, fontSize: 14, textAlign: 'center' },
})
