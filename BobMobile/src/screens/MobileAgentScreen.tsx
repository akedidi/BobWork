import { AgentRunSummary } from '../components/AgentRunSummary'
import { canResumeConversation } from '../mobileAgent/quality'
import { qualityCopy } from '../mobileAgent/qualityCopy'
import { ApplicationInfoCard } from '../components/ApplicationInfoCard'
import Constants from 'expo-constants'
import { BobFeaturesPanel } from '../components/BobFeaturesPanel'
import { bobFeatureCopy } from '../bob/copy'
import { mobileBobBridge } from '../bob/mobile'
import { defaultSessionPolicy, effectiveSessionPolicy, sessionPolicy, type SessionPolicy } from '../mobileAgent/session'
import { sessionNetwork } from '../mobileAgent/sessionNetwork'
import { mobileRestoration, mobileSessionPolicies } from '../mobileAgent/device'
import { ThemeSettings } from '../components/ThemeSettings'
import { PromptAddMenu } from '../components/PromptAddMenu'
import { PromptRichEditor, type PromptRichEditorHandle } from '../components/PromptRichEditor'
import { visiblePromptText } from '../promptCapabilities'
import { PromptRichText } from '../components/PromptRichText'
import { PromptAutocompleteList } from '../components/PromptAutocompleteList'
import { buildSlashAutocompleteItems, detectPromptAutocomplete, normalizePromptSearch, type PromptAutocompleteItem } from '../promptAutocomplete'
import { extensionOptions, type MobileExtension } from '../mobileAgent/extensions'
import { loadExtensions, readExtensionSecret } from '../mobileAgent/extensionStore'
import { prepareExtensions } from '../mobileAgent/extensionTransport'
import { integrationCopy, isIntegration } from '../mobileAgent/integrationCatalog'
import { extensionCopy } from '../mobileAgent/extensionCopy'
import { sidebarProjectGroups } from '../ui/sidebarProjects'
import { MobileProjectForm, MobileProjectsScreen } from './MobileProjectsScreen'
import { detachProject, editProject, type MobileProjectInput } from '../mobileAgent/projects'
import { MobileLibrariesModal } from './MobileLibrariesModal'
import { fetch as expoFetch } from 'expo/fetch'
import { Ionicons } from '@expo/vector-icons'
import * as Clipboard from 'expo-clipboard'
import * as SecureStore from 'expo-secure-store'
import * as Sharing from 'expo-sharing'
import * as Speech from 'expo-speech'
import * as Haptics from 'expo-haptics'
import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { ActivityIndicator, Alert, AppState, FlatList, Image, Keyboard, KeyboardAvoidingView, Modal, Platform, Pressable, ScrollView, Share, StyleSheet, Text, TextInput, View, type NativeScrollEvent } from 'react-native'
import { SafeAreaProvider, SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context'
import { WebView } from 'react-native-webview'
import { MobileModelPicker } from '../components/MobileModelPicker'
import { chatErgonomicsCopy, chatErrorRecovery, headerModelLabel } from '../ui/chatErgonomics'
import { AppModal } from '../components/AppModal'
import { ChatScaffold, ChatWelcome, type ChatScaffoldHandle } from '../components/ChatScaffold'
import { MobileAgentMarkdown } from '../components/MobileAgentMarkdown'
import { ActivityTimeline } from '../components/ActivityTimeline'
import { conversationActivity, conversationDisplayRows, activityAnchors } from '../mobileAgent/activity'
import { deviceLanguage, translate, type Language, type TranslationKey } from '../i18n'
import { DEFAULT_CONFIG, DEFAULT_ICA_CONFIG, configProvider, errorCode, MobileAgentError, validateConfig } from '../mobileAgent/client'
import { providerCopy } from '../mobileAgent/providerCopy'
import { mobileCopy, mobileErrorText } from '../mobileAgent/copy'
import { deleteMobileWorkspace, forgetMobileConfig, forkMobileConversation, importAgentAttachment, loadMobileConfig, loadMobileProviderConfig, mobileClient, mobileFileUri, mobileHistory, mobileWorkspace, MOBILE_LANGUAGE_KEY, saveMobileConfig } from '../mobileAgent/device'
import { runMobileAgent } from '../mobileAgent/engine'
import { condenseMobileConversation } from '../mobileAgent/condense'
import { mobileInitPrompt, mobileSlashCommands, mobileSlashCopy, parseMobileSlashCommand } from '../mobileAgent/slashCommands'
import { hasDraft } from '../mobileAgent/composer'
import { useMobileComposer } from '../mobileAgent/useMobileComposer'
import { useDictation } from '../mobileAgent/useDictation'
import { MobileServicesContext } from '../mobileAgent/MobileServices'
import { newConversation, type AgentAttachment, type AgentErrorCode, type AgentMessage, type AgentMode, type MobileAgentConfig, type MobileConversation, type MobileProject, type ToolApproval, type WorkspaceFile } from '../mobileAgent/types'
import { proCopy } from '../ui/proCopy'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { isAllowedVisualizationRequest, safeVisualizationHtml } from '../visualizationHtml'

interface PendingApproval extends ToolApproval { settle: (allowed: boolean) => void }
type Preview = { path: string; content?: string; kind: 'text' | 'image' | 'pdf' | 'html' }

export function MobileAgentScreen({ onExit, onConnectDesktop, visible = true }: { onExit: () => void; onConnectDesktop?: () => void; visible?: boolean }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const insets = useSafeAreaInsets()
  const services = useContext(MobileServicesContext)
  const [ready, setReady] = useState(false)
  const [historyReady, setHistoryReady] = useState(false)
  const [language, setLanguage] = useState<Language>(deviceLanguage())
  const [config, setConfig] = useState<MobileAgentConfig | null>(null)
  const [settings, setSettings] = useState<MobileAgentConfig>({ ...DEFAULT_ICA_CONFIG })
  const [availableModels, setAvailableModels] = useState<string[]>([])
  const [modelsVisible, setModelsVisible] = useState(false)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [headerModelsOpen, setHeaderModelsOpen] = useState(false)
  const extensionsAfterSettings = useRef(false)
  const [advanced, setAdvanced] = useState(false)
  const [settingsBusy, setSettingsBusy] = useState(false)
  const [settingsError, setSettingsError] = useState<AgentErrorCode | null>(null)
  const [verified, setVerified] = useState(false)
  const [conversations, setConversations] = useState<MobileConversation[]>([])
  const [projects, setProjects] = useState<MobileProject[]>([])
  const [projectPage, setProjectPage] = useState<{ id?: string } | null>(null)
  const [newProjectOpen, setNewProjectOpen] = useState(false), [projectCreating, setProjectCreating] = useState(false)
  const composer = useMobileComposer()
  const { activeId, draftConversation, draftMode, prompt, attachments, setPrompt, setAttachments, setDraftConversation, setDraftMode } = composer
  const [featuresTab, setFeaturesTab] = useState<'status' | 'review' | 'restore'>('status')
  const [featuresOpen, setFeaturesOpen] = useState(false), [restoreTarget, setRestoreTarget] = useState<string | undefined>()
  const [sessionDefaults, setSessionDefaults] = useState<SessionPolicy>(defaultSessionPolicy())
  const [modeOpen, setModeOpen] = useState(false)
  const [attachmentMenu, setAttachmentMenu] = useState(false)
  const [toolKind, setToolKind] = useState<'skill' | undefined>()
  const [commandPanel, setCommandPanel] = useState<'help' | 'status' | 'permissions' | 'logs' | 'bug' | 'docs' | null>(null)
  const scaffoldRef = useRef<ChatScaffoldHandle>(null)
  const [extensions, setExtensions] = useState<MobileExtension[]>([])
  const [extensionsReady, setExtensionsReady] = useState(false)
  const [extensionsOpen, setExtensionsOpen] = useState(false)
  const [extensionSection, setExtensionSection] = useState<'all' | 'integrations'>('all')
  const [selection, setSelection] = useState({ start: 0, end: 0 })
  const capabilities = useMemo(() => extensionOptions(extensions), [extensions])
  const t = useCallback((key: TranslationKey, params?: Record<string, string | number>) => translate(language, key, params), [language])
  const extCopy = extensionCopy(language)
  const integration = integrationCopy(language)
  const slashCopy = mobileSlashCopy(language)
  const slashCommands = useMemo(() => mobileSlashCommands(language), [language])
  const autocomplete = useMemo<PromptAutocompleteItem[]>(() => {
    const active = detectPromptAutocomplete(prompt, selection.end)
    if (active?.trigger === '/') return buildSlashAutocompleteItems(slashCommands, active.query)
    if (active?.trigger !== '@') return []
    const needle = normalizePromptSearch(active.query)
    return capabilities.filter(item => !needle || normalizePromptSearch(`${item.label} ${item.id}`).includes(needle)).slice(0, 8).map(item => ({ id: `${item.kind}:${item.id}`, label: item.label, subtitle: item.kind === 'mcp' || item.kind === 'api' ? item.kind.toUpperCase() : item.kind.charAt(0).toUpperCase() + item.kind.slice(1), insert: `${item.token} `, kind: item.kind as PromptAutocompleteItem['kind'] }))
  }, [prompt, selection.end, capabilities, slashCommands])
  const [busyId, setBusyId] = useState<string | null>(null)
  const [draft, setDraft] = useState('')
  const [problem, setProblem] = useState<AgentErrorCode | null>(null)
  const [approval, setApproval] = useState<PendingApproval | null>(null)
  const [filesOpen, setFilesOpen] = useState(false)
  const [filesPath, setFilesPath] = useState('')
  const [files, setFiles] = useState<WorkspaceFile[]>([])
  const [fileBusy, setFileBusy] = useState(false)
  const [preview, setPreview] = useState<Preview | null>(null)
  const [toolDetail, setToolDetail] = useState<AgentMessage | null>(null)
  const [showJump, setShowJump] = useState(false)
  const [toast, setToast] = useState('')
  const mounted = useRef(true)
  const conversationsRef = useRef<MobileConversation[]>([])
  const controllerRef = useRef<AbortController | null>(null)
  const testControllerRef = useRef<AbortController | null>(null)
  const approvalRef = useRef<PendingApproval | null>(null)
  const listRef = useRef<FlatList<{ message: AgentMessage; index: number }>>(null)
  const inputRef = useRef<PromptRichEditorHandle>(null)
  const follow = useRef(true)
  const manualScrolling = useRef(false)
  const messageContentHeight = useRef(0)
  const mutationLock = useRef(false)
  const sendLock = useRef(false)
  const copy = proCopy(language)
  const legacy = mobileCopy(language)
  const active = conversations.find(c => c.id === activeId) ?? null
  const currentProject = projects.find(p => p.id === (active?.projectId ?? draftConversation?.projectId))
  const projectConversations = useMemo(() => [...conversations, ...Object.entries(composer.state.drafts).filter(([id, draft]) => hasDraft(draft) && !conversations.some(c => c.id === id)).map(([, draft]) => ({ ...draft.conversation, title: draft.conversation.title || visiblePromptText(draft.prompt).slice(0, 80) || draft.attachments[0]?.name || copy.newChat }))], [conversations, composer.state.drafts, copy.newChat])
  const activityByTurn = useMemo(() => active ? conversationActivity(active) : new Map(), [active])
  const displayRows = useMemo(() => active ? conversationDisplayRows(active) : [], [active])
  const activityPositions = useMemo(() => activityAnchors(displayRows), [displayRows])
  const busy = busyId !== null
  const currentBusy = !!active && active.id === busyId
  const mode = active?.mode ?? draftMode
  const dictation = useDictation(language, visible && !currentBusy, () => prompt, setPrompt)
  const historyRows = useMemo(() => {
    const rows = conversations.map(c => ({ id: c.id, projectId: c.projectId, title: c.title, updatedAt: c.updatedAt, pinned: c.pinned, archived: c.archived, running: c.state === 'running', draft: hasDraft(composer.state.drafts[c.id]), preview: [composer.state.drafts[c.id]?.prompt ?? '', ...c.messages.filter(m => m.role === 'user').map(m => m.userText ?? m.content ?? '')].join(' ') }))
    for (const [id, draft] of Object.entries(composer.state.drafts)) {
      if (hasDraft(draft) && !conversations.some(c => c.id === id)) rows.push({ id, projectId: draft.conversation.projectId, title: draft.conversation.title || visiblePromptText(draft.prompt).slice(0, 80) || draft.attachments[0]?.name || copy.newChat, updatedAt: draft.conversation.updatedAt, pinned: draft.conversation.pinned, archived: draft.conversation.archived, running: false, draft: true, preview: draft.prompt })
    }
    return rows
  }, [conversations, composer.state.drafts, copy.newChat])

  const sidebarProjects = useMemo(() => sidebarProjectGroups(projects, historyRows), [projects, historyRows])

  const replace = useCallback((items: MobileConversation[]) => { conversationsRef.current = items; if (mounted.current) setConversations(items) }, [])
  const load = useCallback(async () => {
    setReady(false)
    const [credential, history, locale, library] = await Promise.allSettled([loadMobileConfig(), mobileHistory.load(), SecureStore.getItemAsync(MOBILE_LANGUAGE_KEY), loadExtensions()])
    if (!mounted.current) return
    if (credential.status === 'fulfilled') { setConfig(credential.value); setSettings(credential.value ?? { ...DEFAULT_ICA_CONFIG }) }
    else { setSettingsError('invalid-config') }
    if (history.status === 'fulfilled') {
      try {
        let items = history.value
        for (const item of [...items]) {
          const recovered = await mobileRestoration(item.id).recover(item, async next => { const updated = items.map(c => c.id === next.id ? next : c); await mobileHistory.save(updated); items = updated })
          items = items.map(c => c.id === recovered.id ? recovered : c)
        }
        const defaults = await mobileSessionPolicies.load()
        if (mounted.current) { setSessionDefaults(defaults); replace(items); setProjects(mobileHistory.getProjects()); setHistoryReady(true); setProblem(null) }
      } catch { setHistoryReady(false); setProblem('storage') }
    }
    else { setHistoryReady(false); setProblem('storage') }
    if (locale.status === 'fulfilled' && ['fr', 'en', 'es'].includes(locale.value ?? '')) setLanguage(locale.value as Language)
    if (library.status === 'fulfilled') { setExtensions(library.value); setExtensionsReady(true) }
    else { setExtensionsReady(false) }
    setReady(true)
  }, [replace])
  useEffect(() => {
    mounted.current = true; void load()
    const subscription = AppState.addEventListener('change', state => { if (state === 'background') { controllerRef.current?.abort('background'); testControllerRef.current?.abort(); void Speech.stop() } })
    return () => { mounted.current = false; controllerRef.current?.abort(); testControllerRef.current?.abort(); approvalRef.current?.settle(false); subscription.remove(); void Speech.stop() }
  }, [load])
  useEffect(() => { if (visible) void SecureStore.getItemAsync(MOBILE_LANGUAGE_KEY).then(value => { if (value === 'fr' || value === 'en' || value === 'es') setLanguage(value) }); else void Speech.stop() }, [visible])
  useEffect(() => { if (!toast) return; const timer = setTimeout(() => setToast(''), 1800); return () => clearTimeout(timer) }, [toast])
  useEffect(() => { follow.current = true; manualScrolling.current = false; setShowJump(false); requestAnimationFrame(() => scrollToLatest()) }, [activeId])

  const featuresBridge = useMemo(() => mobileBobBridge({
    version: Constants.expoConfig?.version ?? null,
    conversation: () => conversationsRef.current.find(c => c.id === activeId) ?? null,
    configured: () => !!config,
    client: () => { if (!config) throw new Error('authentication-required'); return services.createClient(config, activeId ?? undefined) },
    workspace: () => { if (!activeId) throw new Error('conversation-required'); return mobileWorkspace(activeId) },
    restoration: () => { if (!activeId) throw new Error('conversation-required'); return mobileRestoration(activeId) },
    loadPolicy: async () => effectiveSessionPolicy(await mobileSessionPolicies.load(), projects.find(p => p.id === currentProject?.id)?.sessionPolicy, conversationsRef.current.find(c => c.id === activeId)?.sessionPolicy),
    async savePolicy(policy) {
      if (controllerRef.current || mutationLock.current || !historyReady) throw new Error('conversation-running')
      mutationLock.current = true
      try {
        if (currentProject) { const next = projects.map(p => p.id === currentProject.id ? { ...p, sessionPolicy: policy, updatedAt: new Date().toISOString() } : p); await mobileHistory.save(conversationsRef.current, next); setProjects(next) }
        else if (activeId) { const items = conversationsRef.current.map(c => c.id === activeId ? { ...c, sessionPolicy: policy } : c); await saveHistory(items); replace(items) }
        else { await mobileSessionPolicies.write(policy); setSessionDefaults(policy) }
      } finally { mutationLock.current = false }
    },
    async persist(next) { const items = [next, ...conversationsRef.current.filter(c => c.id !== next.id)]; await saveHistory(items); replace(items) },
    restored(draft) { setPrompt(draft); setDraft('') },
  }), [activeId, config, services, projects, currentProject?.id, historyReady])

  function scrollToLatest() {
    // Use the measured content height: FlatList cell estimates can lag behind streamed text.
    listRef.current?.scrollToOffset({ offset: messageContentHeight.current, animated: false })
  }
  function updateScrollPosition(event: NativeScrollEvent) {
    const { contentOffset, contentSize, layoutMeasurement } = event
    follow.current = contentSize.height - contentOffset.y - layoutMeasurement.height < 140
    setShowJump(!follow.current)
  }
  async function saveHistory(items: MobileConversation[]) { try { await mobileHistory.save(items) } catch { throw new MobileAgentError('storage') } }
  function upsert(conversation: MobileConversation) { const items = [conversation, ...conversationsRef.current.filter(c => c.id !== conversation.id)].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)); replace(items); return items }
  function select(id: string) { setProjectPage(null); composer.select(id); setAttachmentMenu(false); setProblem(null) }
  function create(project?: MobileProject) { setProjectPage(null); composer.create(project?.id, project?.defaultMode); setAttachmentMenu(false); setProblem(null); follow.current = true }
  function openExtensions(section: 'all' | 'integrations' = 'all') { if (extensionsReady) { setExtensionSection(section); setExtensionsOpen(true) } else { Alert.alert(extCopy.title, extCopy.storage); void load() } }
  async function saveProject(input: MobileProjectInput, previous?: MobileProject) {
    if (!historyReady || !composer.ready || controllerRef.current || mutationLock.current) throw new MobileAgentError('storage')
    mutationLock.current = true
    try {
      const saved = editProject(input, previous)
      const next = [saved, ...projects.filter(p => p.id !== saved.id)]
      await mobileHistory.save(conversationsRef.current, next)
      setProjects(next)
      return saved
    } finally { mutationLock.current = false }
  }
  async function removeProject(id: string) {
    if (!historyReady || !composer.ready || controllerRef.current || mutationLock.current) throw new MobileAgentError('storage')
    mutationLock.current = true
    try {
      const next = projects.filter(p => p.id !== id)
      const items = conversationsRef.current.map(c => detachProject(c, id))
      await mobileHistory.save(items, next)
      replace(items); setProjects(next)
      composer.detachProject(id)
      await composer.flush().catch(() => setProblem('storage'))
    } finally { mutationLock.current = false }
  }
  async function mutate(id: string, patch: Partial<Pick<MobileConversation, 'title' | 'pinned' | 'archived'>>) {
    if (mutationLock.current) return
    const current = conversationsRef.current.find(c => c.id === id)
    if (!current && composer.state.drafts[id]) { composer.mutate(id, patch); await composer.flush(); if (patch.archived && activeId === id) create(); return }
    if (!current || current.state === 'running') throw new Error('conversation-running')
    mutationLock.current = true
    try { const items = conversationsRef.current.map(c => c.id === id ? { ...c, ...patch } : c); await saveHistory(items); replace(items); if (patch.archived && activeId === id) create() }
    finally { mutationLock.current = false }
  }
  async function remove(id: string) {
    if (conversationsRef.current.find(c => c.id === id)?.state === 'running' || mutationLock.current) throw new Error('conversation-running')
    mutationLock.current = true
    try { const items = conversationsRef.current.filter(c => c.id !== id); await saveHistory(items); composer.remove(id); await composer.flush(); replace(items); await deleteMobileWorkspace(id) }
    finally { mutationLock.current = false }
  }
  async function approve(request: ToolApproval, signal: AbortSignal): Promise<boolean> {
    if (signal.aborted || !mounted.current) return false
    return new Promise(resolve => {
      let finished = false
      const abort = () => settle(false)
      const settle = (allowed: boolean) => { if (finished) return; finished = true; signal.removeEventListener('abort', abort); approvalRef.current = null; if (mounted.current) setApproval(null); resolve(allowed) }
      const pending = { ...request, settle }; approvalRef.current = pending; setApproval(pending); signal.addEventListener('abort', abort, { once: true }); if (signal.aborted) settle(false)
    })
  }
  async function execute(conversation: MobileConversation, text: string, files: AgentAttachment[], resume = false) {
    if (!config || controllerRef.current || !historyReady || !composer.ready || mutationLock.current) return
    const init = parseMobileSlashCommand(text)
    if (init?.name === 'init' && conversation.mode !== 'agent') { Alert.alert(slashCopy.title, slashCopy.readOnly); return }
    const modelPrompt = init?.name === 'init' && init.valid ? mobileInitPrompt(init.args) : text
    const controller = new AbortController(); controllerRef.current = controller
    setBusyId(conversation.id); composer.select(conversation.id); setDraft(''); setProblem(null); follow.current = true; manualScrolling.current = false
    void Haptics.selectionAsync().catch(() => {})
    let accepted = false
    try {
      const selectedProject = projects.find(p => p.id === conversation.projectId)
      const policy = effectiveSessionPolicy(sessionDefaults, selectedProject?.sessionPolicy, conversation.sessionPolicy)
      let reportBlocked: (eventType: string, content: string) => void = () => {}
      const connectorFetch = sessionNetwork(services.connectorFetch ?? expoFetch as unknown as typeof fetch, policy, reason => reportBlocked('protection_error', reason))
      const hookTokens = policy.hooks.map(h => { const e = extensions.find(e => e.id === h.extensionId && e.enabled); return e ? `@${e.kind}:${e.id}` : '' }).filter(Boolean).join(' ')
      await runMobileAgent({ client: services.createClient(config, conversation.id), conversation, resume, project: projects.find(p => p.id === conversation.projectId), prompt: modelPrompt, ...(modelPrompt !== text ? { userText: text } : {}), attachments: files, signal: controller.signal,
        environment: { workspace: mobileWorkspace(conversation.id), approve, policy, registerActivityReporter: report => { reportBlocked = report }, prepareExtensions: (prompt, mode, signal) => prepareExtensions({ prompt: `${prompt} ${mode === 'agent' ? hookTokens : ''}`, mode, signal, items: extensions, readSecret: readExtensionSecret, approve, fetcher: connectorFetch }) },
        onUpdate(conversation, text) { upsert(conversation); if (mounted.current) setDraft(text) },
        async checkpoint(conversation) { await saveHistory(upsert(conversation)); if (!accepted) { await composer.consume(conversation); accepted = true } },
      })
    } catch (error) { if (mounted.current) { setProblem(errorCode(error, controller.signal)) } }
    finally { controllerRef.current = null; approvalRef.current?.settle(false); if (mounted.current) { setBusyId(null); setDraft('') } }
  }
  async function dispatchSlash() {
    const command = parseMobileSlashCommand(prompt)
    if (!command) return false
    if (!command.name || !command.valid) {
      Alert.alert(slashCopy.title, command.name ? `${slashCopy.usage} : /${command.name}${command.name === 'mode' ? ' [agent|ask|plan]' : ''}` : slashCopy.unknown)
      return true
    }
    const name = command.name
    if (name === 'init') {
      if (mode !== 'agent') { Alert.alert(slashCopy.title, slashCopy.readOnly); return true }
      if (!config) { setSettingsOpen(true); return true }
      const conversation = active ?? draftConversation ?? newConversation(draftMode)
      Keyboard.dismiss()
      await execute(conversation, prompt, [...attachments])
      return true
    }
    if (name === 'condense') {
      if (!active || (active.contextFrom ?? 0) >= active.messages.length) { Alert.alert(slashCopy.title, slashCopy.noContext); return true }
      if (!config) { setSettingsOpen(true); return true }
      const controller = new AbortController(); controllerRef.current = controller; setBusyId(active.id); setProblem(null)
      Keyboard.dismiss(); setPrompt('')
      try {
        const next = await condenseMobileConversation(active, services.createClient(config, active.id), controller.signal)
        // Persist before replacing the visible conversation so a failed save is retryable.
        const items = [next, ...conversationsRef.current.filter(c => c.id !== next.id)].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
        await saveHistory(items); replace(items); setToast(slashCopy.condensed)
      } catch (error) { setProblem(errorCode(error, controller.signal)); setPrompt('/condense ') }
      finally { controllerRef.current = null; if (mounted.current) setBusyId(null) }
      return true
    }
    Keyboard.dismiss(); setPrompt(''); setAttachmentMenu(false)
    if (name === 'clear') {
      create(currentProject)
      // Persist the new empty composer immediately. A force-close during the
      // typing debounce must not restore the already-executed /clear command.
      await composer.flush()
    }
    else if (name === 'copy') { const reply = active?.messages.filter(m => m.role === 'assistant' && m.content).pop()?.content; if (reply) await copyText(reply); else Alert.alert(slashCopy.title, slashCopy.noReply) }
    else if (name === 'resume') scaffoldRef.current?.openHistory()
    else if (name === 'exit') scaffoldRef.current?.openSpaces()
    else if (name === 'mode') { if (command.args) await setMode(command.args.toLowerCase() as AgentMode); else setModeOpen(true) }
    else if (name === 'login') setSettingsOpen(true)
    else if (name === 'logout') forget()
    else if (name === 'review' || name === 'undo' || name === 'restore' || name === 'hooks' || name === 'version') {
      setRestoreTarget(name === 'undo' ? active?.turns?.at(-1)?.id : undefined)
      setFeaturesTab(name === 'review' ? 'review' : name === 'undo' || name === 'restore' ? 'restore' : 'status')
      setFeaturesOpen(true)
    }
    else if (name === 'settings' || name === 'team') { setAdvanced(name === 'team'); setSettingsOpen(true) }
    else if (name === 'skills') { setToolKind('skill'); setAttachmentMenu(true) }
    else if (name === 'mcp' || name === 'manage-secrets') { openExtensions(command.requested === 'integrations' || name === 'manage-secrets' ? 'integrations' : 'all') }
    else setCommandPanel(name)
    return true
  }
  async function send() {
    if (sendLock.current) return
    sendLock.current = true
    try {
      if (!extensionsReady && /@(skill|plugin|api|mcp|db):/.test(prompt)) { Alert.alert(extCopy.title, extCopy.storage); return }
      if ((!prompt.trim() && !attachments.length) || busy || fileBusy || !historyReady || !composer.ready) return
      if (dictation.listening) await dictation.toggle()
      if (await dispatchSlash()) return
      if (!config) { setSettingsOpen(true); return }
      const conversation = active ?? draftConversation ?? newConversation(draftMode)
      Keyboard.dismiss()
      const text = prompt, files = [...attachments]
      setAttachmentMenu(false)
      await execute(conversation, text, files)
    } catch (error) { setProblem(errorCode(error)) }
    finally { sendLock.current = false }
  }
  async function forkAt(index: number, retry: boolean) {
    if (!active || busy) return
    const message = active.messages[index]
    if (!message || message.role !== 'user') return
    try {
      const fork = await forkMobileConversation(active, index)
      await saveHistory(upsert(fork)); composer.select(fork.id)
      const text = message.userText ?? message.content ?? '', files = message.attachments ?? []
      if (retry) await execute(fork, text, files)
      else { composer.fork(fork, text, files); requestAnimationFrame(() => inputRef.current?.focus()) }
    } catch { setProblem('storage') }
  }
  async function chooseAttachment(kind: 'document' | 'photo' | 'camera') {
    if (fileBusy || currentBusy || !composer.ready) return
    if (attachments.length >= 4) { Alert.alert(copy.attach, copy.attachmentLimit); return }
    Keyboard.dismiss(); setAttachmentMenu(false); setFileBusy(true)
    try {
      const conversation = active ?? draftConversation ?? newConversation(draftMode)
      if (!active && !draftConversation) setDraftConversation(conversation)
      const attachment = await importAgentAttachment(conversation.id, kind)
      if (attachment) composer.attach(conversation, attachment)
    } catch (error) { Alert.alert(copy.attach, error instanceof Error && error.message === 'pdf-empty' ? copy.pdfEmpty : error instanceof Error && error.message === 'text-too-large' ? copy.textTooLarge : error instanceof Error && error.message === 'pdf-too-large' ? copy.pdfTooLarge : error instanceof Error && error.message === 'image-too-large' ? copy.imageTooLarge : copy.attachmentError) }
    finally { setFileBusy(false) }
  }
  async function setMode(next: AgentMode) { setModeOpen(false); if (!active) { setDraftMode(next); return }; if (currentBusy) return; try { await saveHistory(upsert({ ...active, mode: next })) } catch { setProblem('storage') } }
  async function saveSettings() {
    if (settingsBusy) return
    setSettingsBusy(true); setSettingsError(null)
    try { const value = validateConfig(settings); Keyboard.dismiss(); await saveMobileConfig(value); setConfig(value); setSettings(value); setSettingsOpen(false) }
    catch (error) { setSettingsError(error instanceof MobileAgentError ? error.code : 'storage') }
    finally { if (mounted.current) setSettingsBusy(false) }
  }
  async function selectHeaderModel(model: string) {
    if (!config || busy || settingsBusy) throw new MobileAgentError(busy ? 'cancelled' : 'invalid-config')
    const next = validateConfig({ ...config, model })
    await saveMobileConfig(next)
    setConfig(next)
    setSettings(draft => draft.model === config.model && configProvider(draft) === configProvider(config) ? { ...draft, model } : draft)
  }
  function recoveryAction(code: AgentErrorCode, retry?: () => void) {
    const action = chatErrorRecovery(code), labels = chatErgonomicsCopy[language]
    if (action === 'none' || (action === 'retry' && !retry)) return null
    const label = action === 'retry' && active && canResumeConversation(active) ? qualityCopy(language).resume : action === 'account' ? labels.account : action === 'model' ? labels.model : action === 'storage' ? labels.restore : labels.retry
    return <Pressable testID={action === 'retry' ? 'chat-retry' : `chat-recover-${action}`} accessibilityRole="button" style={styles.retry} disabled={busy} onPress={() => { Keyboard.dismiss(); if (action === 'account') setSettingsOpen(true); else if (action === 'model') setHeaderModelsOpen(true); else if (action === 'storage') void load(); else retry?.() }}><Ionicons name={action === 'account' ? 'person-circle-outline' : action === 'model' ? 'options-outline' : 'refresh'} size={18} color={colors.text} /><Text style={styles.actionLabel}>{label}</Text></Pressable>
  }
  async function switchProvider(provider: 'bob' | 'ica') {
    if (settingsBusy || configProvider(settings) === provider) return
    setSettingsBusy(true); setSettingsError(null); setVerified(false); setModelsVisible(false); setAvailableModels([])
    try { setSettings(await loadMobileProviderConfig(provider) ?? { ...(provider === 'ica' ? DEFAULT_ICA_CONFIG : DEFAULT_CONFIG), provider }) }
    catch { setSettingsError('storage') }
    finally { if (mounted.current) setSettingsBusy(false) }
  }
  async function chooseModel() {
    if (settingsBusy) return
    if (modelsVisible) { setModelsVisible(false); return }
    const controller = new AbortController(); testControllerRef.current = controller
    setSettingsBusy(true); setSettingsError(null)
    try {
      const models = await services.createClient(settings).listModels(controller.signal)
      if (mounted.current && !controller.signal.aborted) { setAvailableModels(models); setModelsVisible(true) }
    } catch (error) { if (mounted.current) setSettingsError(errorCode(error, controller.signal)) }
    finally { testControllerRef.current = null; if (mounted.current) setSettingsBusy(false) }
  }
  async function testSettings() {
    if (settingsBusy) return
    const controller = new AbortController(); testControllerRef.current = controller; setSettingsBusy(true); setSettingsError(null); setVerified(false)
    try { await services.createClient(settings).verify(controller.signal); if (mounted.current) setVerified(true) }
    catch (error) { if (mounted.current) setSettingsError(errorCode(error, controller.signal)) }
    finally { testControllerRef.current = null; if (mounted.current) setSettingsBusy(false) }
  }
  function forget() { Alert.alert(legacy.forget, legacy.forgetConfirm, [{ text: copy.cancel, style: 'cancel' }, { text: legacy.confirm, style: 'destructive', onPress: () => void forgetMobileConfig(configProvider(settings)).then(async () => { setConfig(await loadMobileConfig()); setSettings(current => ({ ...current, apiKey: '' })); setVerified(false) }).catch(() => setSettingsError('storage')) }]) }
  async function openFiles(path = '') {
    if (!active) return
    setFilesOpen(true); setFilesPath(path); setFileBusy(true); setPreview(null)
    try { setFiles(await mobileWorkspace(active.id).list(path)) } catch { setFiles([]); Alert.alert(copy.files, legacy.fileFailed) } finally { setFileBusy(false) }
  }
  async function openFile(path: string) {
    if (!active) return
    setFilesOpen(true)
    try {
      if (/\.(png|jpe?g|webp)$/i.test(path)) setPreview({ path, kind: 'image' })
      else if (/\.pdf$/i.test(path)) setPreview({ path, kind: 'pdf' })
      else { const content = await mobileWorkspace(active.id).read(path); setPreview({ path, kind: /\.html?$/i.test(path) ? 'html' : 'text', content }) }
    } catch { Alert.alert(copy.files, legacy.fileFailed) }
  }
  async function shareFile(path: string) { if (!active) return; try { if (!await Sharing.isAvailableAsync()) throw new Error(); await Sharing.shareAsync(mobileFileUri(active.id, path)) } catch { Alert.alert(copy.share, legacy.fileFailed) } }
  const copyText = async (text: string) => { await Clipboard.setStringAsync(text); setToast(copy.copied) }
  const exportChat = () => { if (active) void Share.share({ title: active.title, message: active.messages.filter(m => m.role === 'user' || m.role === 'assistant').map(m => `${m.role === 'user' ? legacy.you : legacy.bob}\n${m.userText ?? m.content ?? ''}`).join('\n\n') }) }
  function field(key: keyof MobileAgentConfig, label: string, secret = false) { return <View key={key}><Text style={commonStyles.label}>{label}</Text><TextInput testID={`account-${key}`} accessibilityLabel={label} style={commonStyles.input} value={settings[key]} onChangeText={value => { setSettings(current => ({ ...current, [key]: value })); setVerified(false); setSettingsError(null); if (key === 'apiKey' || key === 'gatewayUrl') { setAvailableModels([]); setModelsVisible(false) } }} secureTextEntry={secret} textContentType="none" autoComplete="off" importantForAutofill="no" autoCapitalize="none" autoCorrect={false} editable={!settingsBusy} placeholderTextColor={colors.textMuted} /></View> }

  if (!ready || (!composer.ready && composer.status !== 'error')) return <View style={commonStyles.empty}><ActivityIndicator color={colors.textMuted} /></View>
  const lastUser = active ? active.messages.map((m, i) => m.role === 'user' ? i : -1).filter(i => i >= 0).pop() : undefined
  const canSend = !!(prompt.trim() || attachments.length) && !busy && !fileBusy && historyReady && composer.ready
  // Keep the agent and draft state alive, but detach the inactive native UI.
  if (!visible) return null

  return <ChatScaffold ref={scaffoldRef} language={language} space="mobile" workDraft={{prompt,mode}} connected={Boolean(config)} conversations={historyRows} activeId={projectPage ? null : activeId}
    headerModel={{ label: config ? headerModelLabel(config.model) : chatErgonomicsCopy[language].model, subtitle: config ? (configProvider(config) === 'ica' ? 'IBM ICA' : 'IBM Bob') : copy.configure, accessibilityLabel: `${chatErgonomicsCopy[language].model} : ${config?.model ?? copy.configure}`, disabled: busy || settingsBusy, onPress: () => setHeaderModelsOpen(true) }}
    headerAction={<Pressable accessibilityRole="button" testID="chat-mode" accessibilityLabel={legacy[mode]} style={styles.modeButton} disabled={currentBusy} onPress={() => setModeOpen(true)}><Text numberOfLines={1} style={styles.modeLabel}>{legacy[mode]}</Text><Ionicons name="chevron-down" size={11} color={colors.textMuted} /></Pressable>}
    onSelect={select} onNew={() => create(projects.find(p => p.id === projectPage?.id))} onSwitch={space => { if (space === 'remote') onExit() }} onSettings={() => setSettingsOpen(true)} onConnectDesktop={onConnectDesktop ?? onExit}
    onRename={(id, title) => mutate(id, { title })} onPin={(id, pinned) => mutate(id, { pinned })} onArchive={(id, archived) => mutate(id, { archived })} onDelete={remove}
    projectNavigation={{ projects: sidebarProjects, activeProjectId: projectPage?.id ?? currentProject?.id, disabled: !historyReady || !composer.ready, createDisabled: busy || projectCreating || !historyReady || !composer.ready, onCreate: () => setNewProjectOpen(true), onOpen: id => setProjectPage({ id }), onNewConversation: id => { const project = projects.find(value => value.id === id); if (project) create(project) } }}
    navigation={[{ id: 'mode', label: `${copy.workMode} · ${legacy[mode]}`, icon: 'options-outline', onPress: () => setModeOpen(true) }, { id: 'bob-features', label: bobFeatureCopy(language).title, icon: 'shield-checkmark-outline', onPress: () => { setRestoreTarget(undefined); setFeaturesTab('status'); setFeaturesOpen(true) } }, { id: 'projects', label: copy.projects, icon: 'folder-outline', count: projects.length, onPress: () => { Keyboard.dismiss(); setProjectPage({}) } }, { id: 'integrations', label: integration.title, icon: 'link-outline', count: extensions.filter(isIntegration).length, onPress: () => openExtensions('integrations') }, { id: 'extensions', label: 'Skills', icon: 'extension-puzzle-outline', onPress: () => openExtensions('all') }, ...(active && !projectPage ? [{ id: 'files', label: copy.files, icon: 'folder-outline' as const, onPress: () => void openFiles() }, { id: 'export', label: copy.exportChat, icon: 'share-outline' as const, onPress: exportChat }] : [])]}
    >
    {projectPage ? <MobileProjectsScreen language={language} projects={projects} conversations={projectConversations} selectedId={projectPage.id} busy={busy || !historyReady || !composer.ready} onOpen={id => setProjectPage({ id })} onBack={() => setProjectPage(projectPage.id ? {} : null)} onConversation={select} onNewConversation={create} onSave={saveProject} onDelete={removeProject} /> : <View style={styles.flex}>
      {currentProject && <Pressable testID="chat-project" accessibilityRole="button" accessibilityLabel={currentProject.name} style={{ flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 22, paddingVertical: 12 }} onPress={() => { Keyboard.dismiss(); setProjectPage({ id: currentProject.id }) }}><Ionicons name="folder-outline" size={18} color={currentProject.color} /><Text style={{ color: colors.text, flex: 1 }} numberOfLines={1}>{currentProject.name}</Text><Ionicons name="chevron-forward" size={16} color={colors.textMuted} /></Pressable>}
      {composer.status === 'error' && <View style={styles.warning}><Text accessibilityRole="alert" style={styles.warningText}>{copy.draftFailed}</Text><Pressable testID="draft-retry" accessibilityRole="button" accessibilityLabel={copy.regenerate} style={styles.iconButton} onPress={() => void composer.retry().catch(() => {})}><Ionicons name="refresh" size={22} color={colors.text} /></Pressable></View>}
      {problem && <View style={styles.warning}><Text accessibilityRole="alert" style={styles.warningText}>{mobileErrorText(language, problem)}</Text>{recoveryAction(problem)}</View>}
      {!active?.messages.length ? <ChatWelcome language={language} onSuggestion={text => { setPrompt(text); inputRef.current?.focus() }}>{!config && <Pressable accessibilityRole="button" testID="configure-ibm" onPress={() => setSettingsOpen(true)} style={styles.configure}><Text style={styles.configureText}>{copy.configure}</Text></Pressable>}</ChatWelcome> : <View style={styles.flex}>
        <FlatList ref={listRef} testID="chat-messages" data={displayRows} keyExtractor={item => `${active.id}-${item.index}`} contentContainerStyle={styles.messages} keyboardShouldPersistTaps="handled" keyboardDismissMode={Platform.OS === 'ios' ? 'interactive' : 'on-drag'}
          onScrollBeginDrag={() => { manualScrolling.current = true }}
          onScrollEndDrag={event => { updateScrollPosition(event.nativeEvent); manualScrolling.current = false }}
          onMomentumScrollBegin={() => { manualScrolling.current = true }}
          onMomentumScrollEnd={event => { updateScrollPosition(event.nativeEvent); manualScrolling.current = false }}
          onScroll={event => { if (manualScrolling.current) updateScrollPosition(event.nativeEvent) }} scrollEventThrottle={120}
          onContentSizeChange={(_, height) => { messageContentHeight.current = height; if (follow.current && !manualScrolling.current) scrollToLatest() }}
          onLayout={() => { if (follow.current && !manualScrolling.current) scrollToLatest() }}
          renderItem={({ item: { message: item, index } }) => <><MobileMessage message={item} language={language} capabilities={capabilities} conversationId={active.id} onCopy={copyText} onFile={path => void openFile(path)} onDetails={() => setToolDetail(item)}
            onRestore={!busy && item.role === 'user' && active.turns?.some(t => t.messageIndex === index) ? () => { setRestoreTarget(active.turns!.find(t => t.messageIndex === index)!.id); setFeaturesOpen(true) } : undefined}
            onEdit={!busy && item.role === 'user' ? () => void forkAt(index, false) : undefined}
            onRetry={!busy && item.role === 'assistant' && lastUser !== undefined ? () => { const userIndex = active.messages.slice(0, index).map((m, i) => m.role === 'user' ? i : -1).filter(i => i >= 0).pop(); if (userIndex !== undefined) void forkAt(userIndex, true) } : undefined} />
            {activityPositions.has(index) && <ActivityTimeline compact key={`${active.id}-${activityPositions.get(index)}`} testID={`activity-${activityPositions.get(index)}`} language={language} events={activityByTurn.get(activityPositions.get(index)!) ?? []} running={currentBusy && activityPositions.get(index) === lastUser} />}</>}
          ListFooterComponent={<>
            {currentBusy && <View style={styles.assistant}><View style={styles.thinking}><ActivityIndicator size="small" color={colors.textMuted} /><Text style={styles.hint}>{copy.thinking}</Text></View>{draft ? <MobileAgentMarkdown value={draft} /> : null}</View>}
            {active.result || active.executionPlan ? <AgentRunSummary conversation={active} language={language} /> : null}
            {active.error && <View style={styles.responseError}><Text style={styles.warningText}>{mobileErrorText(language, active.error)}</Text>{!busy && recoveryAction(active.error, canResumeConversation(active) ? () => void execute(active, '', [], true) : undefined)}</View>}
            {!busy && !active.error && active.result?.status === 'partial' && canResumeConversation(active) && <Pressable testID="agent-resume-plan" accessibilityRole="button" style={[styles.retry, { marginHorizontal: 20 }]} onPress={() => void execute(active, '', [], true)}><Ionicons name="play-outline" size={20} color={colors.text} /><Text style={styles.actionLabel}>{qualityCopy(language).resume}</Text></Pressable>}
            {!busy && active.error && canResumeConversation(active) && ['cancelled', 'turn-limit', 'tool-loop', 'extension-unavailable'].includes(active.error) && <Pressable testID="agent-resume" accessibilityRole="button" accessibilityHint={qualityCopy(language).resumeHint} style={[styles.retry, { marginHorizontal: 20 }]} onPress={() => void execute(active, '', [], true)}><Ionicons name="play-outline" size={20} color={colors.text} /><Text style={styles.actionLabel}>{qualityCopy(language).resume}</Text></Pressable>}
          </>} />
        {showJump && <Pressable testID="chat-jump-latest" accessibilityRole="button" accessibilityLabel={copy.jumpToLatest} style={styles.jump} onPress={() => { follow.current = true; setShowJump(false); scrollToLatest() }}><Ionicons name="arrow-down" size={21} color={colors.text} /></Pressable>}
      </View>}
      {toast ? <Text style={styles.toast}>{toast}</Text> : null}
      <View style={styles.composerArea}>
        <PromptAutocompleteList items={autocomplete} title={t(detectPromptAutocomplete(prompt, selection.end)?.trigger === '/' ? 'bobCommands' : 'addToPrompt')} onSelect={item => { const active = detectPromptAutocomplete(prompt, selection.end); if (active) inputRef.current?.replaceRange(active.startIndex, selection.end, item.insert) }} />
        <View style={styles.composer}>
          {attachments.length > 0 && <ScrollView testID="chat-attachments" horizontal contentContainerStyle={styles.attachmentStrip} showsHorizontalScrollIndicator={false}>{attachments.map(attachment => <View testID={`attachment-chip-${attachment.name}`} key={attachment.id} style={styles.attachmentChip}>{attachment.kind === 'image' ? <Image source={{ uri: mobileFileUri((active ?? draftConversation)!.id, attachment.path) }} style={styles.thumb} /> : <Ionicons name="document-text-outline" color={colors.textMuted} size={21} />}<Text style={styles.attachmentName} numberOfLines={1}>{attachment.name}</Text><Pressable accessibilityRole="button" accessibilityLabel={`${copy.remove} ${attachment.name}`} style={styles.iconButton} onPress={() => setAttachments(items => items.filter(a => a.id !== attachment.id))}><Ionicons name="close-circle" color={colors.textMuted} size={18} /></Pressable></View>)}</ScrollView>}
          <View style={styles.composerActions}><Pressable accessibilityRole="button" testID="chat-attach" accessibilityLabel={fileBusy ? chatErgonomicsCopy[language].importing : copy.attach} accessibilityValue={{ text: `${attachments.length}/4` }} accessibilityState={{ expanded: attachmentMenu, disabled: currentBusy || fileBusy }} style={styles.iconButton} disabled={currentBusy || fileBusy || !composer.ready} onPress={() => { Keyboard.dismiss(); setToolKind(undefined); setAttachmentMenu(value => !value) }}>{fileBusy ? <ActivityIndicator color={colors.textMuted} /> : <Ionicons name={attachmentMenu ? 'close' : 'add'} size={26} color={colors.text} />}</Pressable>
            <PromptRichEditor key={activeId ?? 'new'} ref={inputRef} testID="chat-input" placeholder={dictation.listening ? copy.listening : copy.prompt} value={prompt} capabilities={capabilities} onChangeText={setPrompt} onSelectionChange={next => setSelection(current => current.start === next.start && current.end === next.end ? current : next)} style={{ flex: 1, minWidth: 0 }} editable={!currentBusy && composer.ready} />
            
            <Pressable accessibilityRole="button" testID="chat-dictate" accessibilityLabel={dictation.listening ? copy.stopDictation : copy.dictate} style={[styles.iconButton, dictation.listening && styles.recording]} disabled={currentBusy} onPress={() => void dictation.toggle()}><Ionicons name={dictation.listening ? 'stop-circle' : 'mic-outline'} color={dictation.listening ? colors.danger : colors.text} size={23} /></Pressable>
            {currentBusy ? <Pressable accessibilityRole="button" testID="chat-stop" accessibilityLabel={copy.stop} style={styles.send} onPress={() => controllerRef.current?.abort()}><Ionicons name="stop" size={17} color={colors.buttonText} /></Pressable> : <Pressable accessibilityRole="button" testID="chat-send" accessibilityLabel={copy.send} accessibilityState={{ disabled: !canSend }} disabled={!canSend} style={[styles.send, !canSend && styles.sendDisabled]} onPress={() => void send()}><Ionicons name="arrow-up" color={canSend ? colors.buttonText : colors.textMuted} size={23} /></Pressable>}
          </View>
        </View>
        <Text testID="composer-status" accessibilityLiveRegion="polite" style={[styles.footnote, !busy && !fileBusy && !hasDraft(activeId ? composer.state.drafts[activeId] : undefined) && !!config && { height: 0, paddingTop: 0 }]}>{fileBusy ? chatErgonomicsCopy[language].importing : busy ? copy.keepOpen : hasDraft(activeId ? composer.state.drafts[activeId] : undefined) ? (composer.status === 'saved' ? copy.draftSaved : composer.status === 'error' ? copy.draftFailed : copy.draftSaving) : config ? `${configProvider(config) === 'ica' ? 'IBM ICA' : 'IBM Bob'} · ${copy.historySaved}` : copy.accountHint}</Text>
      </View>
    </View>}

    <MobileModelPicker visible={visible && headerModelsOpen} config={config} language={language} onChoose={selectHeaderModel} onClose={() => setHeaderModelsOpen(false)} onAccount={() => setSettingsOpen(true)} />
    <Modal visible={visible && settingsOpen} animationType="slide" onDismiss={() => { if (extensionsAfterSettings.current) { extensionsAfterSettings.current = false; setExtensionsOpen(true) } }} onRequestClose={() => { testControllerRef.current?.abort(); if (!settingsBusy) { if (modelsVisible) setModelsVisible(false); else setSettingsOpen(false) } }}><SafeAreaProvider><SafeAreaView style={commonStyles.screen}><KeyboardAvoidingView style={styles.flex} behavior={Platform.OS === 'ios' ? 'padding' : undefined} keyboardVerticalOffset={insets.top}>
      <View style={styles.modalHeader}><Text style={styles.modalTitle}>{modelsVisible ? providerCopy(language).models : copy.account}</Text><Pressable accessibilityRole="button" testID="account-close" accessibilityLabel={copy.close} style={styles.iconButton} onPress={() => { testControllerRef.current?.abort(); if (!settingsBusy) { if (modelsVisible) setModelsVisible(false); else setSettingsOpen(false) } }}><Ionicons name="close" size={25} color={colors.text} /></Pressable></View>
      {modelsVisible ? <FlatList testID="account-model-list" data={availableModels} keyExtractor={model => model} contentContainerStyle={styles.settings} renderItem={({ item: model }) => <Pressable testID={`account-model-${model}`} accessibilityRole="button" accessibilityState={{ selected: settings.model === model }} style={styles.settingRow} onPress={() => { setSettings(current => ({ ...current, model })); setVerified(false); setModelsVisible(false) }}><Text style={[styles.actionLabel, { flexShrink: 1 }]}>{model}</Text>{settings.model === model && <Ionicons name="checkmark" size={20} color={colors.accent} />}</Pressable>} /> : <ScrollView testID="account-form" contentContainerStyle={styles.settings} keyboardShouldPersistTaps="handled"><ApplicationInfoCard language={language} /><ThemeSettings language={language} /><Pressable testID="account-integrations" style={styles.settingRow} onPress={() => { if (extensionsReady) { setExtensionSection('integrations'); extensionsAfterSettings.current = Platform.OS === 'ios'; setSettingsOpen(false); if (Platform.OS !== 'ios') setTimeout(() => setExtensionsOpen(true), 250) } else { Alert.alert(extCopy.title, extCopy.storage); void load() } }}><Ionicons name="link-outline" size={22} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]}>{integration.title}</Text><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable><Pressable testID="account-extensions" style={styles.settingRow} onPress={() => { if (extensionsReady) { setExtensionSection('all'); extensionsAfterSettings.current = Platform.OS === 'ios'; setSettingsOpen(false); if (Platform.OS !== 'ios') setTimeout(() => setExtensionsOpen(true), 250) } else { Alert.alert(extCopy.title, extCopy.storage); void load() } }}><Ionicons name="extension-puzzle-outline" size={22} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]}>Skills</Text><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable><View style={styles.accountHero}><Ionicons name="shield-checkmark-outline" size={30} color={colors.success} /><Text style={styles.accountTitle}>{configProvider(settings) === 'ica' ? 'IBM ICA' : 'IBM Bob'}</Text><Text style={styles.hint}>{legacy.privacy}</Text></View>
        <Text style={commonStyles.label}>{providerCopy(language).service}</Text>
        <View style={styles.languageRow}>{(['ica', 'bob'] as const).map(provider => <Pressable key={provider} testID={`account-provider-${provider}`} accessibilityRole="button" accessibilityState={{ selected: configProvider(settings) === provider, disabled: settingsBusy }} disabled={settingsBusy} style={[styles.language, configProvider(settings) === provider && styles.selectedLanguage]} onPress={() => void switchProvider(provider)}><Text style={styles.actionLabel}>{providerCopy(language)[provider]}</Text></Pressable>)}</View>
        {configProvider(settings) === 'ica' && <Text style={styles.hint}>{providerCopy(language).direct}</Text>}
        {field('apiKey', configProvider(settings) === 'ica' ? providerCopy(language).key : legacy.key, true)}
        {field('model', legacy.model)}
        {configProvider(settings) === 'ica' && <>
          <Pressable testID="account-models" accessibilityRole="button" disabled={settingsBusy || !settings.apiKey.trim()} style={[commonStyles.secondaryButton, (settingsBusy || !settings.apiKey.trim()) && styles.disabled]} onPress={() => void chooseModel()}><Text style={commonStyles.secondaryButtonText}>{providerCopy(language).models}</Text></Pressable>
        </>}
        <Text style={styles.hint}>{providerCopy(language).runtime}</Text>
        <Pressable accessibilityRole="button" testID="account-advanced" style={styles.settingRow} onPress={() => setAdvanced(value => !value)}><Text style={styles.actionLabel}>{copy.advanced}</Text><Ionicons name={advanced ? 'chevron-up' : 'chevron-down'} color={colors.textMuted} size={18} /></Pressable>
        {advanced && <>{field('gatewayUrl', legacy.gateway)}{configProvider(settings) === 'bob' && <>{field('teamId', legacy.team)}{field('instanceId', legacy.instance)}<Text style={styles.hint}>{legacy.profileHint}</Text></>}</>}
        {settingsError && <Text style={styles.warningText} accessibilityRole="alert">{mobileErrorText(language, settingsError)}</Text>}{verified && <View style={styles.thinking}><Ionicons name="checkmark-circle" size={19} color={colors.success} /><Text style={styles.success}>{copy.verified}</Text></View>}
        <Pressable accessibilityRole="button" testID="account-test" disabled={settingsBusy || !settings.apiKey.trim()} style={[commonStyles.secondaryButton, (settingsBusy || !settings.apiKey.trim()) && styles.disabled]} onPress={() => void testSettings()}>{settingsBusy ? <ActivityIndicator color={colors.textMuted} /> : <Text style={commonStyles.secondaryButtonText}>{legacy.test}</Text>}</Pressable>
        {settingsBusy && <Pressable accessibilityRole="button" onPress={() => testControllerRef.current?.abort()}><Text style={styles.hint}>{copy.cancel}</Text></Pressable>}
        <Pressable accessibilityRole="button" testID="account-save" disabled={settingsBusy || !settings.apiKey.trim()} style={[styles.accountSave, (settingsBusy || !settings.apiKey.trim()) && styles.disabled]} onPress={() => void saveSettings()}><Text style={styles.accountSaveLabel}>{copy.save}</Text></Pressable>
        <View style={styles.languageRow}>{(['fr', 'en', 'es'] as const).map(value => <Pressable accessibilityRole="button" key={value} style={[styles.language, value === language && styles.selectedLanguage]} onPress={() => void SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, value).then(() => setLanguage(value)).catch(() => setSettingsError('storage'))}><Text style={styles.actionLabel}>{{ fr: 'Français', en: 'English', es: 'Español' }[value]}</Text></Pressable>)}</View>
        {config && <Pressable accessibilityRole="button" disabled={settingsBusy || busy} style={styles.forget} onPress={forget}><Text style={styles.danger}>{legacy.forget}</Text></Pressable>}
        <Pressable accessibilityRole="button" style={styles.settingRow} onPress={() => { setSettingsOpen(false); (onConnectDesktop ?? onExit)() }}><Ionicons name="laptop-outline" size={22} color={colors.text} /><Text style={styles.actionLabel}>{copy.connectDesktop}</Text><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable>
      </ScrollView>}
    </KeyboardAvoidingView></SafeAreaView></SafeAreaProvider></Modal>

    {newProjectOpen && <MobileProjectForm language={language} busy={projectCreating || busy} onClose={() => { if (!projectCreating) setNewProjectOpen(false) }} onSave={async input => {
      if (projectCreating) return
      setProjectCreating(true)
      try { const saved = await saveProject(input); setNewProjectOpen(false); setProjectPage({ id: saved.id }) }
      catch { Alert.alert(t('error'), t('projectCreateFailed')) }
      finally { setProjectCreating(false) }
    }} />}
    <PromptAddMenu onBeforeOpen={() => inputRef.current?.blur()} visible={visible && attachmentMenu} capabilities={capabilities} initialKind={toolKind} t={t} onClose={() => setAttachmentMenu(false)} onAddFile={() => void chooseAttachment('document')} onAddPhoto={() => void chooseAttachment('photo')} onCamera={() => void chooseAttachment('camera')} onInsertCapability={option => inputRef.current?.insertCapability(option)} manageExtensionsLabel="Skills" manageIntegrationsLabel={integration.title} onManageIntegrations={() => openExtensions('integrations')} onManageExtensions={() => openExtensions('all')} />
    <AppModal visible={visible && commandPanel !== null} title={commandPanel === 'help' ? slashCopy.title : commandPanel ? `/${commandPanel}` : slashCopy.title} onClose={() => setCommandPanel(null)}>
      <ScrollView testID="slash-panel" keyboardShouldPersistTaps="handled">
        {commandPanel === 'help' ? slashCommands.map(command => <View key={command.name} style={{ paddingVertical: 10, gap: 4 }}><Text style={styles.actionLabel}>/{command.name}</Text><Text style={styles.hint}>{command.description}</Text></View>) : commandPanel === 'permissions' ? <Text style={styles.actionLabel}>{slashCopy.permissions}</Text> : commandPanel === 'docs' ? <WebView testID="slash-docs" source={{ uri: 'https://bob.ibm.com/docs' }} style={{ height: 440, backgroundColor: colors.surface }} /> : <View testID="slash-status" style={{ gap: 12 }}>
          <Text style={styles.actionLabel}>{slashCopy.status} : {active?.state === 'completed' ? legacy.completed : active?.state === 'failed' ? legacy.failed : active?.state === 'interrupted' ? legacy.interrupted : slashCopy.idle} · {legacy[mode]}</Text>
          <Text style={styles.actionLabel}>{slashCopy.messages} : {active?.messages.filter(m => m.role === 'user' || m.role === 'assistant').length ?? 0}</Text>
          <Text style={styles.actionLabel}>{slashCopy.input} : {active?.usage.promptTokens ?? 0} · {slashCopy.output} : {active?.usage.completionTokens ?? 0}</Text>
          <Text testID="slash-memory" style={styles.actionLabel}>{slashCopy.memory} : {active?.contextSummary ? slashCopy.yes : slashCopy.no}</Text>
          {(commandPanel === 'logs' || commandPanel === 'bug') && <><Text style={styles.hint}>{slashCopy.desktopLogs}</Text><Pressable accessibilityRole="button" testID="slash-share-diagnostics" style={styles.settingRow} onPress={() => void Share.share({ title: slashCopy.diagnostics, message: JSON.stringify({ app: 'Bob Mobile', platform: Platform.OS, mode, state: active?.state ?? 'idle', messages: active?.messages.length ?? 0, usage: active?.usage ?? { promptTokens: 0, completionTokens: 0 }, error: active?.error ?? null, condensed: Boolean(active?.contextSummary) }, null, 2) })}><Text style={styles.actionLabel}>{slashCopy.share}</Text><Ionicons name="share-outline" size={20} color={colors.text} /></Pressable></>}
        </View>}
      </ScrollView>
      <Pressable testID="slash-close" accessibilityRole="button" style={styles.settingRow} onPress={() => setCommandPanel(null)}><Text style={styles.actionLabel}>{slashCopy.close}</Text></Pressable>
    </AppModal>
    <BobFeaturesPanel visible={visible && featuresOpen} language={language} bridge={featuresBridge} running={busy} initialTarget={restoreTarget} initialTab={featuresTab} onClose={() => setFeaturesOpen(false)} onAuthSettings={() => setSettingsOpen(true)} />
    <MobileLibrariesModal section={extensionSection} onIntegrations={() => setExtensionSection('integrations')} visible={visible && extensionsOpen} language={language} items={extensions} onChange={setExtensions} onClose={() => setExtensionsOpen(false)} />
    <AppModal visible={visible && modeOpen} title={copy.workMode} onClose={() => setModeOpen(false)}>{(['agent', 'ask', 'plan'] as const).map(value => <Pressable testID={`mode-${value}`} accessibilityRole="radio" accessibilityState={{ checked: mode === value }} key={value} style={styles.settingRow} onPress={() => void setMode(value)}><View style={styles.flex}><Text style={styles.actionLabel}>{legacy[value]}</Text><Text style={styles.hint}>{value === 'agent' ? legacy.modeHint : copy.ready + ' · ' + legacy.readOnly}</Text></View>{mode === value && <Ionicons name="checkmark" size={22} color={colors.text} />}</Pressable>)}</AppModal>

    <Modal visible={visible && !!approval} animationType="slide" onRequestClose={() => approvalRef.current?.settle(false)}><SafeAreaProvider><SafeAreaView style={commonStyles.screen}><View style={styles.modalHeader}><Text style={styles.modalTitle}>{approval?.name === 'write_file' ? legacy.approval : extCopy.externalApproval}</Text></View><ScrollView contentContainerStyle={styles.settings}><Text style={styles.hint}>{approval?.name === 'write_file' ? legacy.approvalDescription : extCopy.externalHint}</Text>{approval?.name !== 'write_file' && <Text style={styles.filePath}>{approval?.name}</Text>}<Text selectable style={styles.filePath}>{approval?.path}</Text><Text selectable style={styles.code}>{approval?.content}</Text></ScrollView><View style={styles.approvalActions}><Pressable accessibilityRole="button" testID="write-deny" style={commonStyles.secondaryButton} onPress={() => approvalRef.current?.settle(false)}><Text style={commonStyles.secondaryButtonText}>{legacy.deny}</Text></Pressable><Pressable accessibilityRole="button" testID="write-allow" style={styles.accountSave} onPress={() => approvalRef.current?.settle(true)}><Text style={styles.accountSaveLabel}>{legacy.allow}</Text></Pressable></View></SafeAreaView></SafeAreaProvider></Modal>

    <Modal visible={visible && filesOpen} animationType="slide" onRequestClose={() => setFilesOpen(false)}><SafeAreaProvider><SafeAreaView style={commonStyles.screen}><View style={styles.modalHeader}><Pressable accessibilityRole="button" testID="files-back" accessibilityLabel={copy.back} style={styles.iconButton} onPress={() => preview ? setPreview(null) : setFilesOpen(false)}><Ionicons name="chevron-back" color={colors.text} size={25} /></Pressable><Text style={[styles.modalTitle, styles.flex]} numberOfLines={1}>{preview?.path.split('/').pop() ?? copy.files}</Text>{preview && <Pressable accessibilityRole="button" accessibilityLabel={copy.share} style={styles.iconButton} onPress={() => void shareFile(preview.path)}><Ionicons name="share-outline" size={22} color={colors.text} /></Pressable>}</View>
      {preview && active ? preview.kind === 'image' ? <Image source={{ uri: mobileFileUri(active.id, preview.path) }} resizeMode="contain" style={styles.flex} /> : preview.kind === 'pdf' ? <WebView source={{ uri: mobileFileUri(active.id, preview.path) }} javaScriptEnabled={false} originWhitelist={['file://*']} onShouldStartLoadWithRequest={request => request.url.startsWith('file://') || request.url === 'about:blank'} style={styles.flex} /> : preview.kind === 'html' ? <WebView source={{ html: safeVisualizationHtml(preview.content ?? '') }} javaScriptEnabled domStorageEnabled={false} setSupportMultipleWindows={false} originWhitelist={['about:blank', 'https://*']} onShouldStartLoadWithRequest={request => isAllowedVisualizationRequest(request.url)} style={styles.flex} /> : <ScrollView contentContainerStyle={styles.settings}>{/\.md$/i.test(preview.path) ? <MobileAgentMarkdown value={preview.content ?? ''} /> : <Text selectable style={styles.code}>{preview.content}</Text>}</ScrollView> : <>
        {filesPath && <Pressable accessibilityRole="button" style={styles.settingRow} onPress={() => void openFiles(filesPath.split('/').slice(0, -1).join('/'))}><Ionicons name="arrow-up" size={19} color={colors.text} /><Text style={styles.actionLabel}>{filesPath}</Text></Pressable>}
        <FlatList data={files} keyExtractor={item => item.name} contentContainerStyle={styles.settings} ListEmptyComponent={fileBusy ? <ActivityIndicator color={colors.textMuted} /> : <Text style={styles.hint}>{legacy.noFiles}</Text>} renderItem={({ item }) => <Pressable accessibilityRole="button" style={styles.fileRow} onPress={() => item.directory ? void openFiles(`${filesPath ? `${filesPath}/` : ''}${item.name}`) : void openFile(`${filesPath ? `${filesPath}/` : ''}${item.name}`)}><Ionicons name={item.directory ? 'folder-outline' : 'document-text-outline'} size={23} color={colors.textMuted} /><Text style={[styles.actionLabel, styles.flex]}>{item.name}</Text><Ionicons name="chevron-forward" size={17} color={colors.textMuted} /></Pressable>} />
      </>}
    </SafeAreaView></SafeAreaProvider></Modal>

    <AppModal visible={visible && !!toolDetail} title={copy.toolDetails} onClose={() => setToolDetail(null)}><ScrollView style={{ maxHeight: 440 }}><Text selectable style={styles.code}>{JSON.stringify(toolDetail?.tool_calls ?? toolDetail?.content, null, 2)}</Text></ScrollView></AppModal>
  </ChatScaffold>
}

function MobileMessage({ message, language, capabilities, conversationId, onCopy, onFile, onDetails, onEdit, onRetry, onRestore }: { message: AgentMessage; language: Language; capabilities: import('../promptCapabilities').PromptCapabilityOption[]; conversationId: string; onCopy: (text: string) => Promise<void>; onFile: (path: string) => void; onDetails: () => void; onEdit?: () => void; onRetry?: () => void; onRestore?: () => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const copy = proCopy(language)
  const [reading, setReading] = useState(false)
  const [messageMenu, setMessageMenu] = useState(false)
  const pendingMessageAction = useRef<(() => void) | null>(null)
  const finishMessageMenu = () => { const action = pendingMessageAction.current; pendingMessageAction.current = null; action?.() }
  const messageAction = (action: () => void) => { pendingMessageAction.current = action; setMessageMenu(false); if (Platform.OS !== 'ios') setTimeout(finishMessageMenu, 0) }
  if (message.role === 'system') return null
  if (message.role === 'tool') {
    let value: { error?: unknown; path?: string; written?: boolean } = {}
    try { value = JSON.parse(message.content ?? '{}') as typeof value } catch { /* Read errors are shown as tool detail. */ }
    if (value.written && value.path) return <Pressable testID={`artifact-${value.path}`} accessibilityLabel={value.path} accessibilityRole="button" style={styles.artifact} onPress={() => onFile(value.path!)}><View style={styles.artifactIcon}><Ionicons name="document-text-outline" size={25} color={colors.text} /></View><View style={styles.flex}><Text style={styles.actionLabel} numberOfLines={1}>{value.path.split('/').pop()}</Text><Text style={styles.hint}>{copy.filePreview}</Text></View><Ionicons name="arrow-down-circle-outline" color={colors.textMuted} size={23} /></Pressable>
    return value.error ? <Pressable accessibilityRole="button" style={styles.toolRow} onPress={onDetails}><Ionicons name="alert-circle-outline" color={colors.warning} size={16} /><Text style={styles.hint}>{mobileCopy(language).toolFailed}</Text></Pressable> : null
  }
  const user = message.role === 'user', text = user ? message.userText ?? message.content ?? '' : message.content ?? ''
  const speak = async () => {
    if (reading) { void Speech.stop(); setReading(false); return }
    await Speech.stop()
    setReading(true)
    Speech.speak(text.replace(/```[\s\S]*?```/g, '').replace(/[#*`_]/g, ''), { language: ({ fr: 'fr-FR', en: 'en-US', es: 'es-ES' })[language], onDone: () => setReading(false), onStopped: () => setReading(false), onError: () => setReading(false) })
  }
  return <View style={user ? styles.userMessageWrap : styles.assistant}>
    {!!message.attachments?.length && <View style={styles.messageAttachments}>{message.attachments.map(attachment => <Pressable testID={`message-attachment-${attachment.id}`} accessibilityRole="button" accessibilityLabel={attachment.name} accessibilityHint={copy.filePreview} key={attachment.id} style={attachment.kind === 'image' ? styles.imageAttachment : styles.documentAttachment} onPress={() => onFile(attachment.originalPath ?? attachment.path)}>{attachment.kind === 'image' ? <Image source={{ uri: mobileFileUri(conversationId, attachment.path) }} style={styles.messageImage} resizeMode="cover" /> : <><Ionicons name="document-text-outline" size={21} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]} numberOfLines={2}>{attachment.name}</Text></>}</Pressable>)}</View>}
    {!!text && (user ? <Pressable testID="message-options" accessibilityRole="button" accessibilityLabel={text} accessibilityHint={copy.messageOptions} onPress={() => setMessageMenu(true)} onLongPress={() => setMessageMenu(true)} style={styles.userBubble}><PromptRichText value={text} capabilities={capabilities} textColor={colors.text} /></Pressable> : <MobileAgentMarkdown value={text} />)}
    {user && !!text && <>
      <AppModal testID="message-actions" visible={messageMenu} title={copy.messageOptions} closeLabel={copy.close} onClose={() => setMessageMenu(false)} onDismiss={finishMessageMenu}>
        <Pressable accessibilityRole="button" style={styles.settingRow} onPress={() => messageAction(() => void onCopy(text))}><Ionicons name="copy-outline" size={20} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]}>{copy.copy}</Text></Pressable>
        {onEdit && <Pressable testID="message-edit" accessibilityRole="button" style={styles.settingRow} onPress={() => messageAction(onEdit)}><Ionicons name="pencil-outline" size={20} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]}>{copy.edit}</Text></Pressable>}
        {onRestore && <Pressable testID="message-restore" accessibilityRole="button" style={styles.settingRow} onPress={() => messageAction(onRestore)}><Ionicons name="arrow-undo-outline" size={20} color={colors.text} /><Text style={[styles.actionLabel, styles.flex]}>{bobFeatureCopy(language).toMessage}</Text></Pressable>}
      </AppModal></>}

    {text && !user ? <View style={styles.messageActions}><Pressable accessibilityRole="button" accessibilityLabel={copy.copy} style={styles.messageAction} onPress={() => void onCopy(text)}><Ionicons name="copy-outline" size={17} color={colors.textMuted} /></Pressable><Pressable accessibilityRole="button" accessibilityLabel={copy.share} style={styles.messageAction} onPress={() => void Share.share({ message: text })}><Ionicons name="share-outline" size={17} color={colors.textMuted} /></Pressable><Pressable accessibilityRole="button" accessibilityLabel={reading ? copy.stopReading : copy.readAloud} style={styles.messageAction} onPress={speak}><Ionicons name={reading ? 'stop-circle-outline' : 'volume-medium-outline'} size={19} color={colors.textMuted} /></Pressable>{onRetry && <Pressable accessibilityRole="button" accessibilityLabel={copy.regenerate} style={styles.messageAction} onPress={onRetry}><Ionicons name="refresh" size={18} color={colors.textMuted} /></Pressable>}</View> : null}
  </View>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  flex: { flex: 1 }, messages: { paddingHorizontal: 20, paddingTop: 18, paddingBottom: 24, gap: 16 }, userMessageWrap: { alignItems: 'flex-end', gap: 9, marginLeft: 35 }, userBubble: { backgroundColor: colors.userBubble, paddingHorizontal: 17, paddingVertical: 13, borderRadius: 22 }, userText: { color: colors.text, fontSize: 16, lineHeight: 24 }, assistant: { paddingVertical: 3, gap: 11 }, messageActions: { flexDirection: 'row', gap: 5, marginTop: 2, marginLeft: -7 }, messageAction: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }, thinking: { flexDirection: 'row', gap: 9, alignItems: 'center' }, hint: { color: colors.textMuted, fontSize: 12, lineHeight: 19 }, warning: { backgroundColor: colors.surfaceRaised, padding: 13, flexDirection: 'row', alignItems: 'center', gap: 12 }, warningText: { color: colors.warning, fontSize: 13, lineHeight: 21, flexShrink: 1 }, responseError: { backgroundColor: colors.surface, padding: 16, borderRadius: 15, gap: 10, marginTop: 12 }, retry: { minHeight: 44, paddingHorizontal: 10, flexDirection: 'row', gap: 8, alignItems: 'center', alignSelf: 'flex-start', paddingVertical: 7 }, actionLabel: { color: colors.text, fontSize: 14, lineHeight: 21, fontWeight: '500' }, jump: { position: 'absolute', bottom: 15, alignSelf: 'center', width: 44, height: 44, borderRadius: 22, backgroundColor: colors.surfaceRaised, borderWidth: 1, borderColor: colors.border, justifyContent: 'center', alignItems: 'center' }, toast: { color: colors.text, textAlign: 'center', padding: 8, fontSize: 12 }, configure: { marginTop: 28, paddingVertical: 12, paddingHorizontal: 18 }, configureText: { color: colors.accent, fontSize: 14, fontWeight: '600' },
  composerArea: { paddingHorizontal: 12, paddingBottom: 8, paddingTop: 8 }, composer: { backgroundColor: colors.composer, borderWidth: StyleSheet.hairlineWidth, borderColor: colors.border, borderRadius: 28, paddingHorizontal: 4, paddingVertical: 3 }, prompt: { minHeight: 48, maxHeight: 145, color: colors.text, paddingHorizontal: 10, paddingTop: 12, paddingBottom: 10, fontSize: 16, lineHeight: 23, textAlignVertical: 'top' }, composerActions: { flexDirection: 'row', alignItems: 'flex-end', gap: 0, minHeight: 44 }, iconButton: { width: 44, height: 44, justifyContent: 'center', alignItems: 'center', borderRadius: 20 }, modeButton: { flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 9, minHeight: 44, maxWidth: 98, flexShrink: 1 }, modeLabel: { color: colors.textMuted, fontSize: 12, fontWeight: '600' }, send: { width: 44, height: 44, borderRadius: 22, backgroundColor: colors.button, justifyContent: 'center', alignItems: 'center', marginRight: 2 }, sendDisabled: { backgroundColor: colors.border }, recording: { backgroundColor: '#4A2727' }, footnote: { color: colors.textMuted, textAlign: 'center', fontSize: 11, lineHeight: 16, paddingTop: 7, paddingHorizontal: 14 }, attachmentOptions: { flexDirection: 'row', justifyContent: 'space-around', backgroundColor: colors.surface, borderRadius: 18, padding: 12, marginBottom: 10 }, attachOption: { alignItems: 'center', gap: 7, flex: 1, paddingVertical: 10 }, attachOptionLabel: { color: colors.text, fontSize: 11, textAlign: 'center' }, attachmentStrip: { padding: 7, gap: 8 }, attachmentChip: { flexDirection: 'row', alignItems: 'center', backgroundColor: colors.background, borderRadius: 13, padding: 8, gap: 8, maxWidth: 230 }, attachmentName: { color: colors.text, fontSize: 12, flexShrink: 1 }, thumb: { width: 35, height: 35, borderRadius: 7 }, messageAttachments: { gap: 8, width: '100%', alignItems: 'flex-end' }, imageAttachment: { width: 215, height: 180, borderRadius: 18, overflow: 'hidden' }, messageImage: { width: '100%', height: '100%' }, documentAttachment: { flexDirection: 'row', alignItems: 'center', padding: 14, gap: 11, borderWidth: 1, borderColor: colors.border, borderRadius: 15, minWidth: 200, maxWidth: 270 }, artifact: { flexDirection: 'row', alignItems: 'center', gap: 13, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surface, borderRadius: 16, padding: 15 }, artifactIcon: { width: 40, height: 44, borderRadius: 10, backgroundColor: colors.surfaceRaised, alignItems: 'center', justifyContent: 'center' }, toolRow: { flexDirection: 'row', alignItems: 'center', gap: 7, paddingVertical: 4 },
  modalHeader: { minHeight: 62, flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 9, paddingHorizontal: 20, borderBottomWidth: 1, borderBottomColor: colors.border }, modalTitle: { color: colors.text, fontSize: 19, fontWeight: '600', flexShrink: 1 }, settings: { padding: 23, gap: 20, paddingBottom: 40 }, accountHero: { alignItems: 'center', gap: 13, paddingTop: 10, paddingBottom: 15 }, accountTitle: { color: colors.text, fontSize: 26, fontWeight: '600' }, settingRow: { minHeight: 48, flexDirection: 'row', alignItems: 'center', gap: 12, justifyContent: 'space-between', paddingVertical: 12 }, accountSave: { minHeight: 50, borderRadius: 25, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.button, paddingHorizontal: 18 }, accountSaveLabel: { color: colors.buttonText, fontSize: 15, fontWeight: '700' }, success: { color: colors.success, fontSize: 14 }, disabled: { opacity: .4 }, forget: { paddingVertical: 8, alignItems: 'center' }, danger: { color: colors.danger, fontSize: 13 }, languageRow: { flexDirection: 'row', gap: 8, flexWrap: 'wrap', justifyContent: 'center' }, language: { paddingHorizontal: 14, paddingVertical: 10, borderRadius: 20, borderWidth: 1, borderColor: colors.border }, selectedLanguage: { backgroundColor: colors.surfaceRaised, borderColor: colors.textMuted }, filePath: { color: colors.text, fontSize: 16, fontWeight: '600' }, code: { color: colors.text, backgroundColor: colors.surface, padding: 15, borderRadius: 12, fontSize: 13, lineHeight: 21, fontFamily: Platform.OS === 'ios' ? 'Menlo' : 'monospace' }, approvalActions: { padding: 19, gap: 11 }, fileRow: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 14, borderBottomWidth: 1, borderBottomColor: colors.border },
})
