import { SidebarProjects, type SidebarProjectNavigation } from './SidebarProjects'
import { sidebarHistoryRows } from '../ui/sidebarProjects'
import { DesktopPicker } from './DesktopPicker'
import { desktopCopy } from '../remote/copy'
import { AppContext } from '../context/AppContext'
import { LongWorkSheet } from './LongWorkSheet'
import { workCopy } from '../remote/workCopy'
import type { AgentMode } from '../mobileAgent/types'
import { Ionicons } from '@expo/vector-icons'
import React, { useContext, useEffect, useImperativeHandle, useMemo, useRef, useState, createContext } from 'react'
import { ActivityIndicator, Alert, Image, InteractionManager, Keyboard, KeyboardAvoidingView, Modal, PanResponder, Platform, Pressable, ScrollView, StyleSheet, Text, TextInput, useWindowDimensions, View } from 'react-native'
import { SafeAreaProvider, SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context'
import type { Language } from '../i18n'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { groupConversations, type ChatRow } from '../ui/conversationGroups'
import { proCopy } from '../ui/proCopy'
import { chatLayout } from '../ui/adaptiveLayout'

type Icon = React.ComponentProps<typeof Ionicons>['name']
export interface ChatNavItem { id: string; label: string; icon: Icon; onPress: () => void; count?: number }
export interface ChatScaffoldHandle { openHistory: () => void; openSpaces: () => void }
export interface HeaderModel { label: string; subtitle?: string; accessibilityLabel: string; onPress: () => void; disabled?: boolean }
export const ChatHeaderModelContext = createContext<React.Dispatch<React.SetStateAction<HeaderModel | null>> | null>(null)
export interface ChatScaffoldProps {
  workDraft?: { prompt: string; mode: AgentMode }
  ref?: React.Ref<ChatScaffoldHandle>
  language: Language
  space: 'mobile' | 'remote'
  connected?: boolean
  remoteName?: string
  conversations: ChatRow[]
  activeId?: string | null
  busy?: boolean
  onSelect: (id: string) => void
  onNew: () => void
  onSwitch: (space: 'mobile' | 'remote') => void
  onSettings: () => void
  onConnectDesktop: () => void
  onRename?: (id: string, title: string) => Promise<void>
  onPin?: (id: string, pinned: boolean) => Promise<void>
  onArchive?: (id: string, archived: boolean) => Promise<void>
  onDelete?: (id: string) => Promise<void>
  onLoadArchived?: () => Promise<ChatRow[]>
  onSearch?: (query: string) => Promise<ChatRow[]>
  projectNavigation?: SidebarProjectNavigation
  navigation?: ChatNavItem[]
  headerAction?: React.ReactNode
  headerModel?: HeaderModel
  children: React.ReactNode
}

export function ChatScaffold(props: ChatScaffoldProps) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const [registeredModel, setRegisteredModel] = useState<HeaderModel | null>(null)
  const [workOpen, setWorkOpen] = useState(false)
  const model = props.headerModel ?? registeredModel
  const remote = useContext(AppContext)
  const remoteName = remote?.desktops.find(p => p.id === remote.activeDesktopId)?.name || props.remoteName
  const insets = useSafeAreaInsets()
  const copy = proCopy(props.language)
  const { width, height, fontScale } = useWindowDimensions()
  const layout = chatLayout(width, height, fontScale)
  const [keyboardOpen, setKeyboardOpen] = useState(false)
  useEffect(() => {
    const show = Keyboard.addListener('keyboardDidShow', () => setKeyboardOpen(true))
    const hide = Keyboard.addListener('keyboardDidHide', () => setKeyboardOpen(false))
    return () => { show.remove(); hide.remove() }
  }, [])
  const [expandedProjectIds, setExpandedProjectIds] = useState<string[]>([])
  useEffect(() => { const id = props.projectNavigation?.activeProjectId; if (id) setExpandedProjectIds(current => current.includes(id) ? current : [...current, id]) }, [props.projectNavigation?.activeProjectId])
  const [sidebarHidden, setSidebarHidden] = useState(false)
  const docked = layout.expanded && !sidebarHidden
  const [panel, setPanel] = useState<'drawer' | 'spaces' | 'actions' | 'rename' | 'tools' | null>(null)
  useImperativeHandle(props.ref, () => ({
    openHistory() { Keyboard.dismiss(); setArchived(false); setQuery(''); if (layout.expanded) setSidebarHidden(false); else setPanel('drawer') },
    openSpaces() { Keyboard.dismiss(); setPanel('spaces') },
  }))
  const [query, setQuery] = useState('')
  const [searchFocused, setSearchFocused] = useState(false)
  const [archived, setArchived] = useState(false)
  const [archiveRows, setArchiveRows] = useState<ChatRow[]>([])
  const [searchRows, setSearchRows] = useState<ChatRow[] | null>(null)
  const [loading, setLoading] = useState(false)
  const [actionRow, setActionRow] = useState<ChatRow | null>(null)
  const [title, setTitle] = useState('')
  const [actionBusy, setActionBusy] = useState(false)
  const rows = archived && props.onLoadArchived ? archiveRows : searchRows ?? props.conversations
  const groups = useMemo(() => groupConversations(props.projectNavigation ? sidebarHistoryRows(rows, props.projectNavigation.projects, query, archived) : rows, searchRows ? '' : query, archived), [archived, query, rows, searchRows, props.projectNavigation])

  useEffect(() => {
    if (!props.onSearch || !query.trim() || archived || (panel !== 'drawer' && !docked)) { setSearchRows(null); return }
    let cancelled = false
    const timer = setTimeout(() => { setLoading(true); void props.onSearch!(query.trim()).then(rows => { if (!cancelled) setSearchRows(rows) }).catch(() => { if (!cancelled) setSearchRows([]) }).finally(() => { if (!cancelled) setLoading(false) }) }, 250)
    return () => { cancelled = true; clearTimeout(timer); setLoading(false) }
  }, [archived, docked, panel, props.onSearch, query])

  useEffect(() => {
    if (layout.expanded && panel === 'drawer') { setPanel(null); setSidebarHidden(false) }
  }, [layout.expanded, panel])

  async function showArchive() {
    const next = !archived
    setArchived(next); setQuery('')
    if (next && props.onLoadArchived) {
      setLoading(true)
      try { setArchiveRows(await props.onLoadArchived()) } catch { Alert.alert(copy.archived, copy.failure) }
      finally { setLoading(false) }
    }
  }
  const pendingAction = useRef<(() => void) | null>(null)
  const finishDismiss = () => { const action = pendingAction.current; pendingAction.current = null; action?.() }
  const closeThen = (action: () => void) => {
    Keyboard.dismiss()
    if (!panel) { action(); return }
    pendingAction.current = action; setPanel(null)
    if (Platform.OS !== 'ios') InteractionManager.runAfterInteractions(finishDismiss)
  }
  async function action(work: () => Promise<void>) {
    if (actionBusy) return
    setActionBusy(true)
    try { await work(); setPanel(null) }
    catch { Alert.alert(copy.title, copy.failure) }
    finally { setActionBusy(false) }
  }
  function confirmDelete() {
    if (!actionRow || !props.onDelete) return
    const row = actionRow
    Alert.alert(copy.delete, copy.deleteConfirm, [{ text: copy.cancel, style: 'cancel' }, { text: copy.delete, style: 'destructive', onPress: () => void action(() => props.onDelete!(row.id)) }])
  }
  function item(icon: Icon, label: string, onPress: () => void, options: { danger?: boolean; testID?: string } = {}) {
    return <Pressable testID={options.testID} accessibilityRole="button" accessibilityLabel={label} style={({ pressed }) => [styles.menuItem, pressed && styles.pressed]} onPress={onPress} disabled={actionBusy}>
      <Ionicons name={icon} size={21} color={options.danger ? colors.danger : colors.text} /><Text style={[styles.menuLabel, options.danger && { color: colors.danger }]}>{label}</Text>
    </Pressable>
  }

  const drawerSwipe = useMemo(() => PanResponder.create({
    onMoveShouldSetPanResponder: (_, g) => !docked && g.dx < -12 && Math.abs(g.dx) > Math.abs(g.dy) * 1.5,
    onPanResponderRelease: (_, g) => { if (!actionBusy && (g.dx < -60 || g.vx < -.7)) setPanel(null) },
  }), [docked, actionBusy])
  const sidebar = <>
          <View testID="history-header" {...drawerSwipe.panHandlers} style={styles.drawerTop}><View style={styles.brandRow}><Image source={require('../../assets/bob-avatar.png')} style={styles.avatar} /><Text style={styles.drawerBrand}>Bob</Text></View><Pressable testID="history-close" accessibilityRole="button" accessibilityLabel={copy.close} style={styles.iconButton} onPress={() => { if (docked) setSidebarHidden(true); else setPanel(null) }}><Ionicons name="close" size={23} color={colors.textMuted} /></Pressable></View>
          {item('create-outline', copy.newChat, () => closeThen(props.onNew), { testID: 'sidebar-new' })}
          <View style={styles.search}><Ionicons name="search" size={18} color={colors.textMuted} /><TextInput testID="history-search" onFocus={() => setSearchFocused(true)} onBlur={() => setSearchFocused(false)} accessibilityLabel={copy.search} value={query} onChangeText={setQuery} placeholder={copy.search} placeholderTextColor={colors.textMuted} style={styles.searchInput} autoCorrect={false} />{query ? <Pressable accessibilityRole="button" accessibilityLabel={copy.close} onPress={() => setQuery('')}><Ionicons name="close-circle" size={17} color={colors.textMuted} /></Pressable> : null}</View>
          <ScrollView testID="history-content" keyboardShouldPersistTaps="handled" contentContainerStyle={styles.drawerContent}>
            {!query && item('time-outline', workCopy(props.language).title, () => closeThen(() => setWorkOpen(true)), { testID: 'sidebar-long-work' })}
            {!query && props.navigation?.map(nav => nav.id === 'projects' && props.projectNavigation ? <SidebarProjects key={nav.id} language={props.language} navigation={props.projectNavigation} activeId={props.activeId} expandedIds={expandedProjectIds} onToggle={id => setExpandedProjectIds(current => current.includes(id) ? current.filter(value => value !== id) : [...current, id])} onAll={() => closeThen(nav.onPress)} onCreate={() => closeThen(props.projectNavigation!.onCreate)} onOpen={id => closeThen(() => props.projectNavigation!.onOpen(id))} onNew={id => closeThen(() => props.projectNavigation!.onNewConversation(id))} onConversation={id => closeThen(() => props.onSelect(id))} onConversationActions={row => { setActionRow(row); setTitle(row.title); setPanel('actions') }} /> : <React.Fragment key={nav.id}>{item(nav.icon, `${nav.label}${nav.count ? ` · ${nav.count}` : ''}`, () => closeThen(nav.onPress), { testID: `sidebar-${nav.id}` })}</React.Fragment>)}
            <Pressable accessibilityRole="button" testID="history-archive-filter" style={styles.archiveToggle} onPress={() => void showArchive()}><Text style={styles.sectionLabel}>{archived ? copy.archived : copy.recent}</Text><Ionicons name={archived ? 'chatbubbles-outline' : 'archive-outline'} size={17} color={colors.textMuted} /></Pressable>
            {loading && <ActivityIndicator color={colors.textMuted} style={{ padding: 12 }} />}
            {groups.map(group => <View key={group.key} style={styles.group}><Text style={styles.groupTitle}>{copy[group.key]}</Text>{group.rows.map(row => <Pressable accessibilityRole="button" testID={`conversation-${row.id}`} key={row.id} accessibilityLabel={row.title || copy.newChat} accessibilityHint={row.draft ? copy.draft : undefined} accessibilityValue={row.draft ? { text: copy.draft } : undefined} accessibilityState={{ selected: props.activeId === row.id }} style={({ pressed }) => [styles.chatRow, props.activeId === row.id && styles.selected, pressed && styles.pressed]} onPress={() => closeThen(() => props.onSelect(row.id))} onLongPress={() => { setActionRow(row); setTitle(row.title); setPanel('actions') }}><Text style={styles.chatTitle} numberOfLines={1}>{row.title || copy.newChat}</Text>{row.draft && <Text testID={`draft-${row.id}`} style={styles.draftLabel}>{copy.draft}</Text>}{row.running ? <ActivityIndicator size="small" color={colors.textMuted} /> : row.pinned ? <Ionicons name="pin" size={13} color={colors.textMuted} /> : null}</Pressable>)}</View>)}
            {!loading && !groups.length && (query || archived || !props.projectNavigation?.projects.some(project => project.conversations.length)) && <Text style={styles.emptyHistory}>{query ? copy.noResults : copy.noChats}</Text>}
          </ScrollView>
          <View style={styles.drawerFooter}>{item('laptop-outline', desktopCopy(props.language).title, () => setPanel('spaces'), { testID: 'sidebar-desktops' })}{item('person-circle-outline', copy.account, () => closeThen(props.onSettings), { testID: 'sidebar-settings' })}</View>
  </>

  return <View testID="chat-layout" style={styles.screen}>
    {docked && <View key="sidebar" testID="chat-sidebar" style={[styles.dockedSidebar, { width: layout.sidebarWidth }]}>{sidebar}</View>}
    <KeyboardAvoidingView enabled={panel === null} key="chat-main" testID="chat-main" style={styles.main} behavior={Platform.OS === 'ios' ? 'padding' : undefined} keyboardVerticalOffset={insets.top}>
    <View style={styles.header}>
      <Pressable testID="chat-menu" accessibilityLabel={copy.menu} accessibilityRole="button" style={[styles.iconButton, styles.headerIcon]} onPress={() => { Keyboard.dismiss(); if (layout.expanded) setSidebarHidden(value => !value); else setPanel('drawer') }}><Ionicons name="reorder-two-outline" size={25} color={colors.text} /></Pressable>
      <Pressable testID="workspace-picker" accessibilityLabel={copy.chooseSpace} accessibilityRole="button" style={model ? styles.iconButton : styles.brand} onPress={() => { Keyboard.dismiss(); setPanel('spaces') }}>
        {model ? <Ionicons name={props.space === 'remote' ? 'laptop-outline' : 'phone-portrait-outline'} size={21} color={colors.textMuted} /> : <><View style={styles.brandRow}><Text style={styles.brandTitle}>Bob</Text><Ionicons name="chevron-down" size={12} color={colors.textMuted} /></View>{props.space === 'remote' && <Text style={styles.spaceLabel} numberOfLines={1}>{remoteName || copy.desktop}</Text>}</>}
      </Pressable>
      {model && <Pressable testID="chat-model" accessibilityRole="button" accessibilityLabel={model.accessibilityLabel} accessibilityState={{ disabled: model.disabled }} disabled={model.disabled} style={styles.brand} onPress={() => { Keyboard.dismiss(); model.onPress() }}><View style={[styles.brandRow, { gap: 4 }]}><Text maxFontSizeMultiplier={2} numberOfLines={1} style={[styles.brandTitle, { flexShrink: 1, fontSize: 15 }]}>{model.label}</Text><Ionicons name="chevron-down" size={11} color={colors.textMuted} /></View>{model.subtitle && <Text maxFontSizeMultiplier={2} numberOfLines={1} style={styles.spaceLabel}>{model.subtitle}</Text>}</Pressable>}
      {(width >= 390 && fontScale < 1.4) && props.headerAction}
      <View style={styles.headerActions}><Pressable testID="chat-new" accessibilityLabel={copy.newChat} accessibilityRole="button" style={styles.iconButton} onPress={props.onNew} disabled={props.busy}><Ionicons name="create-outline" size={22} color={props.busy ? colors.textMuted : colors.text} /></Pressable><Pressable testID="chat-options" accessibilityLabel={copy.more} accessibilityRole="button" style={styles.iconButton} onPress={() => { Keyboard.dismiss(); setPanel('tools') }}><Ionicons name="ellipsis-horizontal" size={21} color={colors.text} /></Pressable></View>
    </View>
    <View style={[styles.body, { maxWidth: layout.contentMaxWidth }]}><ChatHeaderModelContext.Provider value={setRegisteredModel}>{props.children}</ChatHeaderModelContext.Provider></View>
    </KeyboardAvoidingView>
    <Modal visible={panel !== null} transparent animationType="fade" onDismiss={finishDismiss} onRequestClose={() => !actionBusy && setPanel(null)}>
      <SafeAreaProvider>
      <KeyboardAvoidingView enabled={panel === 'spaces' || panel === 'rename' || (panel === 'drawer' && searchFocused)} behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={[styles.overlay, panel === 'drawer' ? styles.drawerOverlay : styles.sheetOverlay]}>
        <Pressable accessibilityRole="button" accessibilityLabel={copy.close} style={StyleSheet.absoluteFill} onPress={() => !actionBusy && setPanel(null)} />
        {panel === 'drawer' ? <SafeAreaView onAccessibilityEscape={() => !actionBusy && setPanel(null)} style={[styles.drawer, { width: Math.min(width * .88, 380) }]}>
          {sidebar}

        </SafeAreaView> : <SafeAreaView onAccessibilityEscape={() => !actionBusy && setPanel(null)} edges={['bottom']} style={styles.sheet}>
          <View style={styles.handle} />
          {panel === 'spaces' ? <>
            <Text style={styles.sheetTitle}>{copy.spaces}</Text>
            <Pressable accessibilityRole="button" testID="workspace-mobile" style={[styles.spaceCard, props.space === 'mobile' && styles.selected]} onPress={() => closeThen(() => props.onSwitch('mobile'))}><Ionicons name="phone-portrait-outline" size={25} color={colors.text} /><View style={styles.flex}><Text style={styles.menuLabel}>{copy.mobile}</Text>{!keyboardOpen && height >= 500 && <Text style={styles.description}>{copy.mobileDesc}</Text>}</View>{props.space === 'mobile' && <Ionicons name="checkmark" size={21} color={colors.text} />}</Pressable>
            <DesktopPicker compact={keyboardOpen || height < 500} language={props.language} selected={props.space === 'remote'} onSelected={id => closeThen(() => { void remote.selectDesktop(id).then(() => props.onSwitch('remote')).catch(() => Alert.alert(desktopCopy(props.language).title, desktopCopy(props.language).error)) })} onForgetActive={id => closeThen(() => { void remote.removeDesktop(id).catch(() => Alert.alert(desktopCopy(props.language).title, desktopCopy(props.language).error)) })} onAdd={() => closeThen(props.onConnectDesktop)} />
          </> : panel === 'tools' ? <><Text style={styles.sheetTitle}>{copy.options}</Text><ScrollView keyboardShouldPersistTaps="handled">{item('time-outline', workCopy(props.language).title, () => closeThen(() => setWorkOpen(true)), { testID: 'options-long-work' })}{props.navigation?.map(nav => <React.Fragment key={nav.id}>{item(nav.icon, nav.label, () => closeThen(nav.onPress), { testID: `options-${nav.id}` })}</React.Fragment>)}{item('settings-outline', copy.account, () => closeThen(props.onSettings), { testID: 'options-settings' })}</ScrollView></> : panel === 'rename' ? <>
            <Text style={styles.sheetTitle}>{copy.rename}</Text><TextInput testID="conversation-rename-input" accessibilityLabel={copy.title} autoFocus selectTextOnFocus autoCorrect={false} value={title} onChangeText={setTitle} maxLength={120} style={commonStyles.input} /><Pressable accessibilityRole="button" testID="conversation-rename-save" style={[commonStyles.primaryButton, { marginTop: 16 }]} disabled={!title.trim() || actionBusy} onPress={() => actionRow && props.onRename && void action(() => props.onRename!(actionRow.id, title.trim()))}><Text style={commonStyles.primaryButtonText}>{copy.save}</Text></Pressable>
          </> : <>
            <Text style={styles.sheetTitle} numberOfLines={2}>{actionRow?.title || copy.newChat}</Text>
            {props.onRename && item('pencil-outline', copy.rename, () => setPanel('rename'))}
            {props.onPin && item(actionRow?.pinned ? 'pin-outline' : 'pin', actionRow?.pinned ? copy.unpin : copy.pin, () => actionRow && void action(() => props.onPin!(actionRow.id, !actionRow.pinned)))}
            {props.onArchive && item(actionRow?.archived ? 'arrow-undo-outline' : 'archive-outline', actionRow?.archived ? copy.restore : copy.archive, () => actionRow && void action(() => props.onArchive!(actionRow.id, !actionRow.archived)))}
            {props.onDelete && item('trash-outline', copy.delete, confirmDelete, { danger: true })}
          </>}
        </SafeAreaView>}
      </KeyboardAvoidingView>
      </SafeAreaProvider>
    </Modal>
    {workOpen && <LongWorkSheet language={props.language} initialPrompt={props.workDraft?.prompt} initialMode={props.workDraft?.mode} onClose={() => setWorkOpen(false)} onConnect={props.onConnectDesktop} onRemote={() => props.onSwitch('remote')} />}
  </View>
}

export function ChatWelcome({ language, onSuggestion, children }: { language: Language; onSuggestion: (prompt: string) => void; children?: React.ReactNode }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const copy = proCopy(language)
  return <ScrollView contentContainerStyle={styles.welcome} keyboardShouldPersistTaps="handled"><Image source={require('../../assets/bob-avatar.png')} style={styles.welcomeAvatar} /><Text maxFontSizeMultiplier={1.6} style={styles.greeting}>{copy.greeting}</Text><View style={styles.suggestions}>{([['document-text-outline', copy.document, copy.documentPrompt], ['sparkles-outline', copy.plan, copy.planPrompt], ['pencil-outline', copy.write, copy.writePrompt]] as const).map(([icon, label, prompt]) => <Pressable accessibilityRole="button" key={icon} style={styles.suggestion} onPress={() => onSuggestion(prompt)}><Ionicons name={icon} size={19} color={colors.textMuted} /><Text maxFontSizeMultiplier={2} style={styles.suggestionLabel}>{label}</Text></Pressable>)}</View>{children}</ScrollView>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  screen: { flex: 1, flexDirection: 'row', backgroundColor: colors.background }, main: { flex: 1, minWidth: 0 }, body: { flex: 1, width: '100%', alignSelf: 'center' }, dockedSidebar: { backgroundColor: colors.surface, borderRightWidth: 1, borderRightColor: colors.border }, flex: { flex: 1 },
  header: { minHeight: 56, paddingVertical: 4, flexDirection: 'row', alignItems: 'center', paddingHorizontal: 12, gap: 4, backgroundColor: colors.background }, iconButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center', borderRadius: 22 }, brand: { flex: 1, paddingHorizontal: 6, minWidth: 0, minHeight: 44, justifyContent: 'center' }, brandRow: { flexDirection: 'row', alignItems: 'center', gap: 9 }, brandTitle: { fontSize: 18, fontWeight: '600', letterSpacing: -.4, color: colors.text }, statusRow: { flexDirection: 'row', alignItems: 'center', gap: 5, marginTop: 1 }, dot: { width: 5, height: 5, borderRadius: 3 }, spaceLabel: { color: colors.textMuted, fontSize: 11, maxWidth: '90%' },
  headerIcon: { backgroundColor: colors.surfaceRaised }, headerActions: { flexDirection: 'row', backgroundColor: colors.surfaceRaised, borderRadius: 24 },
  overlay: { flex: 1, backgroundColor: 'rgba(0,0,0,.55)' }, drawerOverlay: { alignItems: 'flex-start' }, sheetOverlay: { justifyContent: 'flex-end' }, drawer: { flex: 1, backgroundColor: colors.surface }, drawerTop: { paddingHorizontal: 18, flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', paddingVertical: 12 }, avatar: { width: 32, height: 32, borderRadius: 16, backgroundColor: '#fff' }, drawerBrand: { fontSize: 23, fontWeight: '700', color: colors.text }, drawerContent: { paddingHorizontal: 10, paddingBottom: 20 }, drawerFooter: { paddingHorizontal: 10, paddingVertical: 10, borderTopWidth: 1, borderTopColor: colors.border }, menuItem: { minHeight: 48, paddingHorizontal: 14, paddingVertical: 12, flexDirection: 'row', alignItems: 'center', gap: 13, borderRadius: 12 }, menuLabel: { fontSize: 15, fontWeight: '600', color: colors.text, flexShrink: 1 }, pressed: { backgroundColor: colors.surfaceRaised }, selected: { backgroundColor: colors.surfaceRaised }, search: { flexDirection: 'row', alignItems: 'center', gap: 9, backgroundColor: colors.background, marginHorizontal: 18, marginVertical: 12, borderRadius: 12, paddingHorizontal: 12, minHeight: 42 }, searchInput: { flex: 1, color: colors.text, fontSize: 13, paddingVertical: 10 }, archiveToggle: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: 15, paddingTop: 22, paddingBottom: 8 }, sectionLabel: { fontSize: 13, color: colors.textMuted, fontWeight: '600' }, group: { marginBottom: 9 }, groupTitle: { fontSize: 11, fontWeight: '600', color: colors.textMuted, paddingHorizontal: 15, paddingVertical: 10 }, chatRow: { flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 46, borderRadius: 10, paddingHorizontal: 14, paddingVertical: 10 }, draftLabel: { color: colors.accent, fontSize: 11, fontWeight: '500' }, chatTitle: { flex: 1, color: colors.text, fontSize: 14, lineHeight: 21 }, emptyHistory: { color: colors.textMuted, fontSize: 13, padding: 18, lineHeight: 20 }, sheet: { width: '100%', maxWidth: 560, alignSelf: 'center', backgroundColor: colors.surface, borderTopLeftRadius: 26, borderTopRightRadius: 26, padding: 20, paddingBottom: 20, maxHeight: '90%' }, handle: { height: 4, width: 35, borderRadius: 3, backgroundColor: colors.border, alignSelf: 'center', marginBottom: 18 }, sheetTitle: { fontSize: 20, fontWeight: '700', color: colors.text, marginBottom: 18 }, spaceCard: { flexDirection: 'row', alignItems: 'center', gap: 14, padding: 16, borderRadius: 16, marginBottom: 10 }, description: { color: colors.textMuted, fontSize: 12, lineHeight: 18, marginTop: 5 },
  welcome: { flexGrow: 1, justifyContent: 'center', alignItems: 'center', paddingHorizontal: 27, paddingTop: 24, paddingBottom: 34 }, welcomeAvatar: { width: 36, height: 36, borderRadius: 18, marginBottom: 18 }, greeting: { color: colors.text, fontSize: 26, lineHeight: 32, textAlign: 'center', fontWeight: '600', letterSpacing: -.8, maxWidth: 340 }, tagline: { color: colors.textMuted, fontSize: 14, textAlign: 'center', lineHeight: 21, marginTop: 10, marginBottom: 24 }, suggestions: { flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'center', gap: 9, width: '100%', maxWidth: 350, marginTop: 25 }, suggestion: { flexDirection: 'row', alignItems: 'center', gap: 8, borderWidth: StyleSheet.hairlineWidth, borderColor: colors.border, borderRadius: 24, paddingHorizontal: 14, minHeight: 44 }, suggestionLabel: { color: colors.textMuted, fontSize: 13 },
})
