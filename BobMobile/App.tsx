import { StatusBar } from 'expo-status-bar'
import * as SecureStore from 'expo-secure-store'
import React, { useCallback, useContext, useEffect, useRef, useState } from 'react'
import { ActivityIndicator, Alert, KeyboardAvoidingView, Linking, Platform, Pressable, StyleSheet, Text, View } from 'react-native'
import { SafeAreaProvider, SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context'
import { AppContext, AppProvider } from './src/context/AppContext'
import { ChatScaffold, ChatWelcome } from './src/components/ChatScaffold'
import type { ChatRow } from './src/ui/conversationGroups'
import { proCopy } from './src/ui/proCopy'
import { ThemeProvider, useTheme, useThemedStyles, type ThemeColors } from './src/theme'
import type { BobTask, Conversation, ConversationItem } from './src/types'
import { ChatScreen } from './src/screens/ChatScreen'
import { ConnectionScreen } from './src/screens/ConnectionScreen'
import { ConversationsScreen, QuickPromptComposer } from './src/screens/ConversationsScreen'
import { ProjectsScreen } from './src/screens/ProjectsScreen'
import { SettingsScreen } from './src/screens/SettingsScreen'
import { ActivityScreen } from './src/screens/ActivityScreen'
import { FilesScreen } from './src/screens/FilesScreen'
import { ProjectScreen } from './src/screens/ProjectScreen'
import { TaskDetailScreen } from './src/screens/TaskDetailScreen'
import { ExtensionsScreen } from './src/screens/ExtensionsScreen'
import { MobileAgentScreen } from './src/screens/MobileAgentScreen'
import { MOBILE_MODE_KEY } from './src/mobileAgent/device'
import { mobileErrorText } from './src/mobileAgent/copy'
import { deviceLanguage } from './src/i18n'
import { isMobileAgentLink } from './src/mobileAgent/navigation'

type Page = 'home' | 'history' | 'projects' | 'activity' | 'files' | 'settings' | 'extensions' | 'connection'
const DEV_SCREEN = __DEV__ ? process.env.EXPO_PUBLIC_BOB_MOBILE_DEV_SCREEN : undefined
const row = (item: ConversationItem): ChatRow => ({ id: item.conversation.id, title: item.conversation.title, updatedAt: item.conversation.date, pinned: item.conversation.pinned, archived: item.conversation.archived, running: ['starting', 'running', 'queued', 'awaiting_info', 'awaiting_approval'].includes(item.taskState ?? ''), preview: item.matchSnippet || item.conversation.summary || '' })

function RemoteArea(props: React.ComponentProps<typeof RemoteWorkspace>) {
  const { activeDesktopId } = useContext(AppContext)
  return <RemoteWorkspace key={activeDesktopId ?? 'no-desktop'} {...props} />
}

function RemoteWorkspace({ onSwitch, connectRequest, onConnectRequestHandled, visible }: { onConnectRequestHandled: () => void; onSwitch: (space: 'mobile' | 'remote') => void; connectRequest: number; visible: boolean }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const insets = useSafeAreaInsets()
  const { api, ready, connection, connected, history, historyError, notificationConversationId, clearNotificationTarget, markConversationRead, language, refreshHistory, t } = useContext(AppContext)
  const copy = proCopy(language)
  const [page, setPage] = useState<Page>(DEV_SCREEN === 'projects' || DEV_SCREEN === 'activity' || DEV_SCREEN === 'files' || DEV_SCREEN === 'settings' || DEV_SCREEN === 'extensions' ? DEV_SCREEN : 'home')
  const [active, setActive] = useState<Conversation | null>(null)
  const [activeProjectId, setActiveProjectId] = useState<string | null>(null)
  const [activeTask, setActiveTask] = useState<BobTask | null>(null)
  const [suggestion, setSuggestion] = useState('')
  const [newKey, setNewKey] = useState(0)
  const cache = useRef(new Map<string, Conversation>())
  const cacheToken = useRef(connection?.accessToken)
  if (cacheToken.current !== connection?.accessToken) { cache.current.clear(); cacheToken.current = connection?.accessToken }
  for (const item of history?.conversations ?? []) cache.current.set(item.conversation.id, item.conversation)
  const home = useCallback(() => { setActive(null); setActiveTask(null); setActiveProjectId(null); setPage('home'); setSuggestion(''); setNewKey(key => key + 1) }, [])
  const open = useCallback((conversation: Conversation) => { cache.current.set(conversation.id, conversation); markConversationRead(conversation.id); setActive(conversation); setActiveTask(null); setActiveProjectId(null); setPage('home') }, [markConversationRead])
  useEffect(() => { if (connectRequest) { home(); setPage('connection'); onConnectRequestHandled() } }, [connectRequest, home, onConnectRequestHandled])
  useEffect(() => {
    if (!notificationConversationId || !history) return
    const target = history.conversations.find(item => item.conversation.id === notificationConversationId)?.conversation
    if (target) open(target)
    clearNotificationTarget()
  }, [clearNotificationTarget, history, notificationConversationId, open])
  useEffect(() => { if (historyError) { setActive(null); setActiveProjectId(null); setActiveTask(null) } }, [historyError])
  useEffect(() => { if (DEV_SCREEN === 'chat' && history?.conversations[0] && !active) open(history.conversations[0].conversation) }, [active, history, open])
  const navigate = (next: Page) => { setActive(null); setActiveProjectId(null); setActiveTask(null); setPage(next) }
  const mutate = async (id: string, patch: { title?: string; pinned?: boolean; archived?: boolean }) => { if (!api) return; await api.updateConversation(id, patch); if (active?.id === id) setActive(current => current ? { ...current, ...patch } : null); await refreshHistory() }
  const search = useCallback(async (query: string) => { if (!api) return []; const items = await api.searchConversations(query); for (const item of items) cache.current.set(item.conversation.id, item.conversation); return items.map(row) }, [api])
  const loadArchived = useCallback(async () => { if (!api) return []; const items = await api.conversations(undefined, true); for (const item of items) cache.current.set(item.conversation.id, item.conversation); return items.map(row) }, [api])
  const activeProject = activeProjectId ? history?.projects.find(project => project.id === activeProjectId) : null
  const activeConversation = active ? history?.conversations.find(item => item.conversation.id === active.id)?.conversation ?? active : null

  let body: React.ReactNode
  if (!visible) body = null
  else if (!ready) body = <View style={commonStyles.empty}><ActivityIndicator color={colors.textMuted} /><Text style={commonStyles.emptyText}>{copy.connecting}</Text></View>
  else if (!connection || page === 'connection') body = <ConnectionScreen onOpenMobileAgent={() => onSwitch('mobile')} onConnected={home} onBack={connection ? home : undefined} />
  else if (activeConversation) body = <ChatScreen key={`${connection.serverUrl}:${activeConversation.id}`} conversation={activeConversation} onBack={home} hideHeader />
  else if (activeTask) body = <TaskDetailScreen task={history?.tasks.find(task => task.id === activeTask.id) ?? activeTask} onBack={() => setActiveTask(null)} onOpenConversation={open} />
  else if (activeProject) body = <ProjectScreen project={activeProject} onBack={() => setActiveProjectId(null)} onOpenConversation={open} />
  else if (page === 'projects') body = <ProjectsScreen onOpen={setActiveProjectId} />
  else if (page === 'activity') body = <ActivityScreen onOpenTask={setActiveTask} />
  else if (page === 'files') body = <FilesScreen />
  else if (page === 'settings') body = <SettingsScreen onOpenExtensions={() => setPage('extensions')} onOpenMobileAgent={() => onSwitch('mobile')} />
  else if (page === 'extensions') body = <ExtensionsScreen onBack={() => setPage('settings')} />
  else if (page === 'history') body = <ConversationsScreen onClearFilter={() => {}} onOpen={open} />
  else body = <KeyboardAvoidingView enabled={false} style={styles.body} behavior={Platform.OS === 'ios' ? 'padding' : undefined} keyboardVerticalOffset={insets.top + 64}>
    {!connected && <Pressable testID="desktop-retry" style={styles.connectionWarning} onPress={() => void refreshHistory()}><Text style={styles.warningText}>{t('syncUnavailable')}</Text><Text style={styles.retry}>{t('retry')}</Text></Pressable>}
    <ChatWelcome language={language} onSuggestion={setSuggestion} />
    <QuickPromptComposer key={newKey} initialPrompt={suggestion} onOpen={open} />
  </KeyboardAvoidingView>

  if (!visible) return null

  return <ChatScaffold language={language} space="remote" connected={connected} remoteName={copy.desktop}
    conversations={(history?.conversations ?? []).map(row)} activeId={active?.id} onSelect={id => { const conversation = cache.current.get(id); if (conversation) open(conversation) }} onNew={home} busy={!connected}
    onSwitch={onSwitch} onSettings={() => navigate('settings')} onConnectDesktop={() => navigate('connection')}
    onRename={(id, title) => mutate(id, { title })} onPin={(id, pinned) => mutate(id, { pinned })} onArchive={(id, archived) => mutate(id, { archived })}
    onDelete={async id => { if (!api) return; await api.deleteConversation(id); if (active?.id === id) home(); cache.current.delete(id); await refreshHistory() }} onSearch={search} onLoadArchived={loadArchived}
    navigation={[{ id: 'projects', label: copy.projects, icon: 'folder-outline', onPress: () => navigate('projects') }, { id: 'activity', label: copy.activity, icon: 'pulse-outline', onPress: () => navigate('activity') }, { id: 'files', label: copy.files, icon: 'documents-outline', onPress: () => navigate('files') }, { id: 'extensions', label: copy.extensions, icon: 'extension-puzzle-outline', onPress: () => navigate('extensions') }]}>
    {body}
  </ChatScaffold>
}

function AppModeRouter() {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const [mode, setMode] = useState<'remote' | 'mobile' | null>(null)
  const [remoteMounted, setRemoteMounted] = useState(false)
  const [connectRequest, setConnectRequest] = useState(0)
  const finishConnectRequest = useCallback(() => setConnectRequest(0), [])
  const changeMode = useCallback(async (next: 'remote' | 'mobile') => {
    try { await SecureStore.setItemAsync(MOBILE_MODE_KEY, next); if (next === 'remote') setRemoteMounted(true); setMode(next) }
    catch { Alert.alert('Bob Mobile', mobileErrorText(deviceLanguage(), 'storage')) }
  }, [])
  useEffect(() => {
    let cancelled = false, navigated = false
    const subscription = Linking.addEventListener('url', event => { if (isMobileAgentLink(event.url)) { navigated = true; void changeMode('mobile') } })
    void Promise.all([SecureStore.getItemAsync(MOBILE_MODE_KEY).catch(() => null), SecureStore.getItemAsync('bob_mobile_connection_v1').catch(() => null), Linking.getInitialURL().catch(() => null)]).then(([saved, remote, initial]) => {
      if (cancelled || navigated) return
      const next = DEV_SCREEN === 'mobile' || isMobileAgentLink(initial) ? 'mobile' : saved === 'remote' || (!saved && remote) ? 'remote' : 'mobile'
      if (next === 'remote') setRemoteMounted(true)
      setMode(next)
    })
    return () => { cancelled = true; subscription.remove() }
  }, [changeMode])
  if (!mode) return <View style={commonStyles.empty}><ActivityIndicator color={colors.textMuted} /></View>
  return <AppProvider active={mode === 'remote'}>
    <View style={mode === 'mobile' ? styles.body : styles.hidden}><MobileAgentScreen visible={mode === 'mobile'} onExit={() => void changeMode('remote')} onConnectDesktop={() => { setConnectRequest(count => count + 1); void changeMode('remote') }} /></View>
    {remoteMounted && <View style={mode === 'remote' ? styles.body : styles.hidden}><RemoteArea visible={mode === 'remote'} connectRequest={connectRequest} onConnectRequestHandled={finishConnectRequest} onSwitch={space => void changeMode(space)} /></View>}
  </AppProvider>
}

function ThemedApp() {
  const { colors, commonStyles, scheme } = useTheme()
  const styles = useThemedStyles(themedStyles)

  return <SafeAreaProvider><StatusBar style={scheme === 'light' ? 'dark' : 'light'} /><SafeAreaView style={styles.safe} edges={['top', 'bottom', 'left', 'right']}><AppModeRouter /></SafeAreaView></SafeAreaProvider>
}
const themedStyles = (colors: ThemeColors) => StyleSheet.create({ safe: { flex: 1, backgroundColor: colors.background }, body: { flex: 1 }, hidden: { display: 'none', flex: 0 }, connectionWarning: { backgroundColor: colors.surfaceRaised, padding: 13, flexDirection: 'row', gap: 12 }, warningText: { flex: 1, color: colors.warning, fontSize: 12, lineHeight: 18 }, retry: { color: colors.text, fontSize: 12, fontWeight: '700' } })

export default function App() { return <ThemeProvider><ThemedApp /></ThemeProvider> }
