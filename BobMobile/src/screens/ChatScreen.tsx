import { sessionExecutionStatus } from '@bob-work/chat-display'
import { BobFeaturesPanel } from '../components/BobFeaturesPanel'
import { bobFeatureCopy } from '../bob/copy'
import { remoteBobBridge } from '../bob/remote'
import { safeActivityDetail } from '../activity'
import { Ionicons } from '@expo/vector-icons'
import * as Clipboard from 'expo-clipboard'
import * as DocumentPicker from 'expo-document-picker'
import * as FileSystem from 'expo-file-system/legacy'
import * as ImagePicker from 'expo-image-picker'
import * as Sharing from 'expo-sharing'
import React, { Fragment, type ReactNode, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { ActivityIndicator, Alert, Animated, Easing, FlatList, Image, KeyboardAvoidingView, Platform, Pressable, ScrollView, Share, StyleSheet, Text, TextInput, useWindowDimensions, View, type TextStyle, type ViewStyle } from 'react-native'
import { Renderer, useMarkdown } from 'react-native-marked'
import { useSafeAreaInsets } from 'react-native-safe-area-context'
import { SvgXml } from 'react-native-svg'
import { WebView } from 'react-native-webview'
import { ChatHeaderModelContext } from '../components/ChatScaffold'
import { chatErgonomicsCopy, headerModelLabel } from '../ui/chatErgonomics'
import { AppModal } from '../components/AppModal'
import { ActivityTimeline } from '../components/ActivityTimeline'
import { useConversationActivity } from '../useConversationActivity'
import { ConversationMapCard } from '../components/ConversationMapCard'
import { NoProjectIcon } from '../components/NoProjectIcon'
import { PromptAddMenu } from '../components/PromptAddMenu'
import { PromptAutocompleteList } from '../components/PromptAutocompleteList'
import { PromptRichEditor, type PromptRichEditorHandle } from '../components/PromptRichEditor'
import { PromptRichText } from '../components/PromptRichText'
import { TaskPermissionsList } from '../components/TaskPermissionsList'
import { isSubagentRelatedActivity, SubagentStatusPanel, type SubagentActivity } from '../components/SubagentStatusPanel'
import { TopBar } from '../components/TopBar'
import { AppContext } from '../context/AppContext'
import type { TranslationKey } from '../i18n'
import { modeLabel, riskLevelLabel } from '../labels'
import { normalizeAssistantMarkdown } from '../markdown'
import { mapSpecsFromToolsUsed } from '../mapSpec'
import { formatMessageTimestamp } from '../messageTimestamp'
import { buildPromptAutocompleteItems, detectPromptAutocomplete, type PromptAutocompleteItem } from '../promptAutocomplete'
import { buildPromptCapabilityOptions, parsePromptCapabilities, type PromptCapabilityOption } from '../promptCapabilities'
import { approvalGroupFromActionType, groupsForMode, getVisibleTaskPermissions, sanitizeTaskApproval } from '../taskPermissions'
import { getTaskApprovalSnapshot, grantPermissionForTask, hydrateTaskPermissionStore, useTaskApprovalStore } from '../taskPermissionStore'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import type { Approval, BobActivityPayload, BobSlashCommand, BobTokenPayload, Catalog, Conversation, FileChange, Message, ModeOption, Project, PromptAttachment, QueuedPrompt, RemoteArtifact } from '../types'
import { isAllowedVisualizationRequest, safeVisualizationHtml, visualizationScrollScript } from '../visualizationHtml'

const ICA_CHAT_MODES: ModeOption[] = [
  { id: 'ask', name: 'Ask', description: 'Answer without modifying files' },
  { id: 'plan', name: 'Plan', description: 'Research and design a plan for review before implementation (.md/.txt only)' },
  { id: 'orchestrator', name: 'Orchestrator', description: 'Delegate parallel work to specialist agents and replan when evidence changes the strategy' },
]

type AgentRuntimeKind = 'bob' | 'ica' | 'ollama' | 'custom'
type InferenceRuntimeKind = Exclude<AgentRuntimeKind, 'bob'>

function icaComposerMode(mode: string): string {
  const slug = mode.trim().toLowerCase()
  if (slug === 'auto') return 'auto'
  if (slug === 'ask' || slug === 'quick_chat') return 'ask'
  if (slug === 'plan' || slug === 'planning') return 'plan'
  return 'orchestrator'
}

function bobComposerMode(mode: string): string {
  if (mode === 'auto') return 'agent'
  return mode === 'orchestrator' ? 'agent' : mode
}

function icaModeName(mode: string): string {
  if (icaComposerMode(mode) === 'auto') return 'Auto'
  return ICA_CHAT_MODES.find(item => item.id === icaComposerMode(mode))?.name ?? 'Orchestrator'
}

type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string

function runtimeLabel(kind: string, t: Translate): string {
  if (kind === 'ollama') return t('providerOllama')
  if (kind === 'custom') return t('providerCustom')
  return t('providerIca')
}

function runtimeDescription(kind: string, t: Translate): string {
  if (kind === 'ollama') return t('providerOllamaDesc')
  if (kind === 'custom') return t('providerCustomDesc')
  return t('providerIcaDesc')
}

function isAgentRuntimeKind(value: string): value is AgentRuntimeKind {
  return value === 'bob' || value === 'ica' || value === 'ollama' || value === 'custom'
}

export function ChatScreen({ conversation, onBack, hideHeader = false }: { conversation: Conversation; onBack: () => void; hideHeader?: boolean }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const insets = useSafeAreaInsets()
  const { api, bootstrap, history, liveEvents, approvals, setActiveConversationId, refreshApprovals, refreshHistory, refreshBootstrap, t, language } = useContext(AppContext)
  const configuredAgentRuntimes = useMemo(() => {
    const runtime = bootstrap?.ica
    if (!runtime) return []
    if (runtime.runtimes?.length) return runtime.runtimes
    // `agentSupport` is emitted by release-aware desktop builds. An empty
    // runtime list then means that none of the allowed sources is configured;
    // do not revive a disabled legacy endpoint through the compatibility path.
    if (bootstrap?.agentSupport) return []
    return runtime.ready ? [{ kind: runtime.endpointKind ?? 'ica', defaultModel: runtime.defaultModel, reasoningEffort: runtime.reasoningEffort, models: runtime.models }] : []
  }, [bootstrap?.agentSupport, bootstrap?.ica])
  const agentSupport = bootstrap?.agentSupport?.length
    ? bootstrap.agentSupport.filter(isAgentRuntimeKind)
    : ['bob', 'ica', 'ollama', 'custom'] satisfies AgentRuntimeKind[]
  const bobSupported = agentSupport.includes('bob')
  const runtimeSelectorVisible = agentSupport.length > 0
  const icaReady = configuredAgentRuntimes.length > 0
  const taskApproval = useTaskApprovalStore()
  const [featuresOpen, setFeaturesOpen] = useState(false), [restoreTarget, setRestoreTarget] = useState<string | undefined>()
  const [restoreTargets, setRestoreTargets] = useState<string[]>([]), [answer, setAnswer] = useState(''), [answered, setAnswered] = useState<string[]>([])
  const [acpQuestions, setAcpQuestions] = useState<{ id: string; question: string; options: string[] }[]>([])
  const [messages, setMessages] = useState<Message[]>([])
  const [nextCursor, setNextCursor] = useState<string | null>(null)
  const [hasMore, setHasMore] = useState(false)
  const [loading, setLoading] = useState(true)
  const [loadingOlder, setLoadingOlder] = useState(false)
  const [prompt, setPrompt] = useState('')
  const [sending, setSending] = useState(false)
  const initialMode = conversation.bobMode || bootstrap?.settings.defaultMode || 'agent'
  const [bobMode, setBobMode] = useState(bobComposerMode(initialMode))
  const [agnoMode, setAgnoMode] = useState(icaComposerMode(initialMode))
  const [modes, setModes] = useState<ModeOption[]>([{ id: 'agent', name: 'agent' }, { id: 'plan', name: 'plan' }, { id: 'ask', name: 'ask' }])
  const [catalog, setCatalog] = useState<Catalog>({ plugins: [], skills: [], integrations: [], mcpServers: [], dbConnections: [], capabilities: [] })
  const [slashCommands, setSlashCommands] = useState<BobSlashCommand[]>([])
  const [project, setProject] = useState<Project | null>(null)
  const [taskState, setTaskState] = useState<string | null>(null)
  const [pluginIds, setPluginIds] = useState<string[]>([])
  const [skillSlugs, setSkillSlugs] = useState<string[]>([])
  const [mcpNames, setMcpNames] = useState<string[]>([])
  const [dbNames, setDbNames] = useState<string[]>([])
  const [attachments, setAttachments] = useState<PromptAttachment[]>([])
  const [attachModal, setAttachModal] = useState(false)
  const [modeModal, setModeModal] = useState(false)
  const [providerModal, setProviderModal] = useState(false)
  const setHeaderModel = useContext(ChatHeaderModelContext)
  const [modelModal, setModelModal] = useState(false)
  const modelSaveLock = useRef(false)
  const [modelSaving, setModelSaving] = useState(false)
  const [modelSearch, setModelSearch] = useState('')
  const [effortModal, setEffortModal] = useState(false)
  const [agentProvider, setAgentProvider] = useState<'bob' | 'ica'>(bobSupported ? 'bob' : 'ica')
  const [icaEndpointKind, setIcaEndpointKind] = useState<InferenceRuntimeKind>('ica')
  const [icaModel, setIcaModel] = useState('')
  const [icaEffort, setIcaEffort] = useState<'low' | 'medium' | 'high'>('medium')
  const [icaModels, setIcaModels] = useState<string[]>([])
  const icaLocalOverrideRef = useRef(false)
  const icaPreferredRef = useRef(false)
  const [currentTaskId, setCurrentTaskId] = useState<string | null>(null)
  const [liveText, setLiveText] = useState('')
  const [subagentActivities, setSubagentActivities] = useState<SubagentActivity[]>([])
  const [actionBusy, setActionBusy] = useState<string | null>(null)
  const [editingMessageId, setEditingMessageId] = useState<string | null>(null)
  const [promptQueue, setPromptQueue] = useState<QueuedPrompt[]>([])
  const mounted = useRef(true)
  const loadedOlder = useRef(false)
  const userScrolled = useRef(false)
  const processedLiveEvent = useRef('')
  const promptEditorRef = useRef<PromptRichEditorHandle>(null)
  const promptSelectionRef = useRef({ start: 0, end: 0 })
  const sendLockRef = useRef(false)

  useEffect(() => {
    const ica = bootstrap?.ica
    if (!ica || !icaReady) {
      icaPreferredRef.current = !bobSupported
      const fallbackProvider = bobSupported ? 'bob' : 'ica'
      setAgentProvider(fallbackProvider)
      setIcaModels([])
      return
    }
    if (!icaPreferredRef.current) {
      icaPreferredRef.current = !bobSupported || ica.agentProvider === 'ica'
    }
    const nextProvider = !bobSupported || icaPreferredRef.current ? 'ica' : 'bob'
    setAgentProvider(nextProvider)
    const activeKind = (ica.endpointKind === 'ollama' || ica.endpointKind === 'custom') ? ica.endpointKind : 'ica'
    const activeRuntime = configuredAgentRuntimes.find(item => item.kind === activeKind) ?? configuredAgentRuntimes[0]
    if (activeRuntime && isAgentRuntimeKind(activeRuntime.kind) && activeRuntime.kind !== 'bob') setIcaEndpointKind(activeRuntime.kind)
    if (!icaLocalOverrideRef.current) {
      if (activeRuntime?.defaultModel) setIcaModel(activeRuntime.defaultModel)
      if (activeRuntime?.reasoningEffort === 'low' || activeRuntime?.reasoningEffort === 'high' || activeRuntime?.reasoningEffort === 'medium') {
        setIcaEffort(activeRuntime.reasoningEffort)
      }
    }
    setIcaModels(activeRuntime?.models ?? [])
  }, [bootstrap?.ica, bobSupported, configuredAgentRuntimes, icaReady])

  const persistAgentRuntime = useCallback(async (patch: {
    agentProvider?: 'bob' | 'ica'
    icaEndpointKind?: InferenceRuntimeKind
    icaDefaultModel?: string
    icaReasoningEffort?: 'low' | 'medium' | 'high'
  }) => {
    if (!api) return
    try {
      const result = await api.updateAgentRuntime(patch)
      if (patch.agentProvider) {
        const nextProvider = patch.agentProvider
        icaPreferredRef.current = nextProvider === 'ica'
        setAgentProvider(nextProvider)
      }
      if (patch.icaEndpointKind) setIcaEndpointKind(patch.icaEndpointKind)
      if (patch.icaDefaultModel) {
        icaLocalOverrideRef.current = true
        setIcaModel(patch.icaDefaultModel)
      }
      if (patch.icaReasoningEffort) {
        icaLocalOverrideRef.current = true
        setIcaEffort(patch.icaReasoningEffort)
      }
      setIcaModels(result.ica.models)
      return true
    } catch {
      Alert.alert(t('error'), t('agentRuntimeUpdateFailed'))
      return false
    }
  }, [api, t])

  const selectAgentProvider = (next: 'bob' | 'ica') => {
    if (next === 'bob' && !bobSupported) return
    if (next === 'ica' && !icaReady) return
    icaPreferredRef.current = next === 'ica'
    setAgentProvider(next)
    void persistAgentRuntime({ agentProvider: next })
    setProviderModal(false)
  }

  const selectAgentRuntime = (kind: InferenceRuntimeKind) => {
    const runtime = configuredAgentRuntimes.find(item => item.kind === kind)
    if (!runtime) return
    icaPreferredRef.current = true
    icaLocalOverrideRef.current = true
    setAgentProvider('ica')
    setIcaEndpointKind(kind)
    setIcaModel(runtime.defaultModel || runtime.models[0] || '')
    setIcaModels(runtime.models)
    setIcaEffort(runtime.reasoningEffort === 'low' || runtime.reasoningEffort === 'high' ? runtime.reasoningEffort : 'medium')
    void persistAgentRuntime({ agentProvider: 'ica', icaEndpointKind: kind })
    setProviderModal(false)
  }

  useEffect(() => {
    setActiveConversationId(conversation.id)
    setSubagentActivities([])
    void hydrateTaskPermissionStore()
    return () => setActiveConversationId(null)
  }, [conversation.id, setActiveConversationId])

  const conversationTasks = useMemo(() => (history?.tasks ?? [])
    .filter(task => task.conversationId === conversation.id)
    .sort((left, right) => new Date(right.updatedAt).getTime() - new Date(left.updatedAt).getTime()), [conversation.id, history?.tasks])
  const latestTask = conversationTasks[0]
  const conversationTaskIds = useMemo(() => new Set(conversationTasks.map(task => task.id)), [conversationTasks])
  const conversationApprovals = approvals.filter(approval => conversationTaskIds.has(approval.taskId) || approval.taskId === currentTaskId)

  const loadInitial = useCallback(async () => {
    if (!api) return
    setLoading(true)
    try {
      const page = await api.messages(conversation.id, undefined, 8)
      if (!mounted.current) return
      setMessages(page.messages)
      loadedOlder.current = false
      userScrolled.current = false
      setNextCursor(page.nextCursor ?? null)
      setHasMore(page.hasMore)
      setTaskState(page.taskState ?? null)
    } finally { if (mounted.current) setLoading(false) }
  }, [api, conversation.id])

  const featuresBridge = useMemo(() => api ? remoteBobBridge(api, conversation.id, async draft => {
    setLiveText(''); setPrompt(draft ?? ''); setPromptQueue([]); setEditingMessageId(null); setAttachments([])
    await Promise.all([loadInitial(), refreshHistory(), refreshApprovals()])
  }, async () => {
    if (!api) return
    const [commands, nextModes] = await Promise.all([api.slashCommands(), api.modes(), refreshBootstrap()])
    if (mounted.current) { setSlashCommands(commands); setModes(nextModes) }
  }) : null, [api, conversation.id, loadInitial, refreshHistory, refreshApprovals, refreshBootstrap])
  useEffect(() => {
    if (!api || !bootstrap?.bobFeatures?.restore) return
    let disposed = false
    void api.bobRestoreTargets(conversation.id).then(value => { if (!disposed) setRestoreTargets(value.targets) }).catch(() => { if (!disposed) setRestoreTargets([]) })
    return () => { disposed = true }
  }, [api, conversation.id, messages.length, bootstrap?.bobFeatures?.restore])

  const refreshLatest = useCallback(async () => {
    if (!api) return
    try {
      const page = await api.messages(conversation.id, undefined, 8)
      if (!mounted.current) return
      setMessages(current => {
        const latestIds = new Set(page.messages.map(message => message.id))
        return [...page.messages, ...current.filter(message => !latestIds.has(message.id))]
      })
      if (!loadedOlder.current) {
        setNextCursor(page.nextCursor ?? null)
        setHasMore(page.hasMore)
      }
      setTaskState(page.taskState ?? null)
    } catch { /* the connection banner is handled on explicit actions */ }
  }, [api, conversation.id])

  useEffect(() => {
    mounted.current = true
    void loadInitial()
    if (api) void Promise.all([api.catalog(), api.modes(), api.projects(), api.slashCommands().catch(() => [])]).then(([nextCatalog, nextModes, projects, nextSlashCommands]) => {
      if (mounted.current) {
        const nextProject = projects.find(item => item.id === conversation.projectId) ?? null
        setProject(nextProject)
        setCatalog({
          plugins: nextCatalog.plugins.filter(item => item.enabled),
          skills: nextCatalog.skills.filter(item => item.enabled),
          integrations: nextCatalog.integrations,
          mcpServers: nextCatalog.mcpServers.filter(item => item.enabled),
          dbConnections: nextCatalog.dbConnections.filter(item => item.enabled),
          capabilities: nextCatalog.capabilities ?? [],
        })
        setModes(nextModes)
        setSlashCommands(nextSlashCommands)
        if (!conversation.bobMode && nextProject?.defaultMode) setBobMode(bobComposerMode(nextProject.defaultMode))
      }
    }).catch(() => undefined)
    const timer = setInterval(() => void refreshLatest(), 2500)
    return () => { mounted.current = false; clearInterval(timer) }
  }, [api, loadInitial, refreshLatest])

  useEffect(() => {
    if (!latestTask) return
    setCurrentTaskId(latestTask.id)
    setTaskState(latestTask.state)
  }, [latestTask?.id, latestTask?.state])

  useEffect(() => {
    const envelope = liveEvents[0]
    if (!envelope) return
    const key = `${envelope.sentAt}:${envelope.type}:${JSON.stringify(envelope.payload).slice(0, 120)}`
    if (processedLiveEvent.current === key) return
    processedLiveEvent.current = key
    const payload = envelope.payload && typeof envelope.payload === 'object' ? envelope.payload as Record<string, unknown> : {}
    if (envelope.type === 'bob-shell-changed' && api) {
      void Promise.all([api.slashCommands(), api.modes()]).then(([commands, nextModes]) => { if (mounted.current) { setSlashCommands(commands); setModes(nextModes) } }).catch(() => {})
    }
    if (envelope.type === 'bob-token') {
      const token = payload as unknown as BobTokenPayload
      if (token.conversationId === conversation.id && token.eventType === 'text') {
        setCurrentTaskId(token.taskId ?? null)
        setLiveText(current => current + token.chunk)
      }
    }
    if (envelope.type === 'bob-activity') {
      const activity = payload as unknown as BobActivityPayload
      if (activity.conversationId === conversation.id) {
        setCurrentTaskId(activity.taskId ?? null)
        if (activity.eventType === 'current_mode_update' && typeof activity.payload?.currentModeId === 'string') setBobMode(activity.payload.currentModeId)
        if (activity.eventType === 'available_commands_update' && Array.isArray(activity.payload?.availableCommands)) {
          const native = activity.payload.availableCommands as { name?: unknown; description?: unknown }[]
          setSlashCommands(native.filter(c => typeof c.name === 'string').map(c => ({ name: c.name as string, description: typeof c.description === 'string' ? c.description : '', source: 'acp' })))
        }
        const event: SubagentActivity = {
          eventType: activity.eventType || activity.type || '',
          title: activity.title,
          content: activity.content,
          toolName: activity.toolName,
          payload: activity.payload,
        }
        if (isSubagentRelatedActivity(event)) {
          setSubagentActivities(current => {
            const fingerprint = JSON.stringify(event)
            if (current.some(item => JSON.stringify(item) === fingerprint)) return current
            return [...current, event].slice(-120)
          })
        }
      }
    }
    if (envelope.type === 'task-updated') {
      const taskId = typeof envelope.payload === 'string' ? envelope.payload : typeof payload.id === 'string' ? payload.id : null
      if (taskId && (taskId === currentTaskId || conversationTaskIds.has(taskId))) {
        void refreshHistory()
      }
    }
    if (envelope.type === 'bob-session-done' && payload.conversationId === conversation.id) {
      setTaskState(sessionExecutionStatus(payload))
      void refreshLatest().finally(() => setLiveText(''))
      void refreshHistory()
    }
    if (envelope.type === 'conversation-updated' || envelope.type === 'conversation-messages-changed') {
      const conversationId = typeof envelope.payload === 'string'
        ? envelope.payload
        : typeof payload.conversationId === 'string'
          ? payload.conversationId
          : typeof payload.id === 'string' ? payload.id : null
      if (conversationId === conversation.id) void refreshLatest()
    }
    if (envelope.type === 'approval-required' || envelope.type === 'approval-resolved') void refreshApprovals()
  }, [conversation.id, conversationTaskIds, currentTaskId, liveEvents, refreshApprovals, refreshHistory, refreshLatest])

  const loadOlder = async () => {
    if (!api || !hasMore || !nextCursor || loadingOlder) return
    setLoadingOlder(true)
    loadedOlder.current = true
    try {
      const page = await api.messages(conversation.id, nextCursor, 8)
      setMessages(current => {
        const ids = new Set(current.map(message => message.id))
        return [...current, ...page.messages.filter(message => !ids.has(message.id))]
      })
      setNextCursor(page.nextCursor ?? null)
      setHasMore(page.hasMore)
    } finally { setLoadingOlder(false) }
  }

  const dispatchPrompt = useCallback(async (item: QueuedPrompt) => {
    if (!api) return
    setSending(true)
    setTaskState('starting')
    try {
      const input = {
        prompt: item.prompt,
        mode: item.mode,
        projectId: item.projectId,
        pluginIds: item.pluginIds,
        skillSlugs: item.skillSlugs,
        mcpNames: item.mcpNames,
        dbNames: item.dbNames,
        attachments: item.attachments,
        taskApproval: sanitizeTaskApproval(item.taskApproval ?? getTaskApprovalSnapshot(), getVisibleTaskPermissions(groupsForMode(item.mode)).map(item => item.id)),
        agentProvider: item.agentProvider,
        icaEndpointKind: item.icaEndpointKind,
        icaModel: item.icaModel,
        icaReasoningEffort: item.icaReasoningEffort,
      }
      const response = item.editMessageId
        ? await api.resendPrompt(conversation.id, item.editMessageId, input)
        : await api.sendPrompt(conversation.id, input)
      setCurrentTaskId(response.session.taskId)
      setTaskState(response.session.awaitingApproval ? 'awaiting_approval' : 'starting')
      setEditingMessageId(null)
      setLiveText('')
      await refreshLatest()
    } catch {
      setTaskState(null)
      setPrompt(item.prompt); setAttachments(item.attachments); setPluginIds(item.pluginIds); setSkillSlugs(item.skillSlugs); setMcpNames(item.mcpNames); setDbNames(item.dbNames); setEditingMessageId(item.editMessageId ?? null)
      Alert.alert(t('error'), t('sendFailed'))
    } finally { setSending(false) }
  }, [api, conversation.id, refreshLatest, t])

  const bobWorking = ['starting', 'running', 'queued', 'awaiting_info', 'awaiting_approval', 'paused'].includes(taskState ?? '')
  const activity = useConversationActivity(api, conversation.id, conversationTasks.map(task => task.id), currentTaskId, bobWorking, liveEvents)
  const icaSelected = icaReady && agentProvider === 'ica'
  const selectedMode = icaSelected ? agnoMode : bobMode
  const setSelectedMode = (next: string) => {
    if (icaSelected) { setAgnoMode(next); return }
    if (bobWorking && currentTaskId && bootstrap?.bobFeatures?.acp && api) {
      void api.bobSession(currentTaskId, { mode: next }).then(() => setBobMode(next)).catch(() => Alert.alert(t('error'), bobFeatureCopy(language).failed))
    } else setBobMode(next)
  }
  const visibleModes = icaSelected
    ? [{ id: 'auto', name: t('autoMode'), description: t('autoModeDesc') }, ...ICA_CHAT_MODES]
    : modes
  const selectedModeSlug = icaSelected ? icaComposerMode(agnoMode) : bobMode
  const normalizedModelSearch = modelSearch.trim().toLocaleLowerCase()
  const filteredIcaModels = normalizedModelSearch
    ? icaModels.filter(item => item.toLocaleLowerCase().includes(normalizedModelSearch))
    : icaModels
  const showSubagentStatus = bobWorking && subagentActivities.length > 0
  const waitingForInfo = taskState === 'awaiting_info'
  const send = async () => {
    if (!api || !prompt.trim() || sending || sendLockRef.current) return
    sendLockRef.current = true
    try {
      const item: QueuedPrompt = {
        id: `${Date.now()}-${Math.random()}`,
        prompt: prompt.trim(),
        mode: selectedMode,
        projectId: conversation.projectId ?? undefined,
        pluginIds: [...pluginIds],
        skillSlugs: [...skillSlugs],
        mcpNames: [...mcpNames],
        dbNames: [...dbNames],
        attachments: [...attachments],
        editMessageId: editingMessageId ?? undefined,
        taskApproval: getTaskApprovalSnapshot(),
        agentProvider,
        icaEndpointKind: agentProvider === 'ica' ? icaEndpointKind : undefined,
        icaModel: agentProvider === 'ica' ? icaModel : undefined,
        icaReasoningEffort: agentProvider === 'ica' ? icaEffort : undefined,
      }
      setPrompt(''); setAttachments([])
      if (bobWorking && !waitingForInfo && !editingMessageId) {
        setPromptQueue(current => [...current, item])
        return
      }
      await dispatchPrompt(item)
    } finally {
      sendLockRef.current = false
    }
  }

  useEffect(() => {
    if (bobWorking || sending || promptQueue.length === 0) return
    const [next, ...rest] = promptQueue
    if (!next) return
    setPromptQueue(rest)
    void dispatchPrompt(next)
  }, [bobWorking, dispatchPrompt, promptQueue, sending])

  const moveQueuedPrompt = (index: number, direction: -1 | 1) => setPromptQueue(current => {
    const target = index + direction
    if (target < 0 || target >= current.length) return current
    const next = [...current]
    const sourceItem = next[index]
    const targetItem = next[target]
    if (!sourceItem || !targetItem) return current
    next[index] = targetItem
    next[target] = sourceItem
    return next
  })

  const attachDocuments = async () => {
    setAttachModal(false)
    try {
      const result = await DocumentPicker.getDocumentAsync({ multiple: true, copyToCacheDirectory: true })
      if (result.canceled) return
      const prepared = await Promise.all(result.assets.map(async asset => ({
        id: `${Date.now()}-${asset.name}`,
        name: asset.name,
        mimeType: asset.mimeType ?? undefined,
        dataBase64: await FileSystem.readAsStringAsync(asset.uri, { encoding: FileSystem.EncodingType.Base64 }),
      })))
      setAttachments(current => [...current, ...prepared])
    } catch { Alert.alert(t('error'), t('uploadFailed')) }
  }

  const attachImage = async () => {
    setAttachModal(false)
    const permission = await ImagePicker.requestMediaLibraryPermissionsAsync()
    if (!permission.granted) { Alert.alert(t('error'), t('imagePermission')); return }
    try {
      const result = await ImagePicker.launchImageLibraryAsync({ mediaTypes: ['images'], allowsMultipleSelection: true, base64: true, quality: .86 })
      if (result.canceled) return
      const prepared = result.assets.flatMap((asset, index) => asset.base64 ? [{
        id: `${Date.now()}-image-${index}`,
        name: asset.fileName ?? `image-${index + 1}.jpg`,
        mimeType: asset.mimeType ?? 'image/jpeg',
        dataBase64: asset.base64,
      }] : [])
      setAttachments(current => [...current, ...prepared])
    } catch { Alert.alert(t('error'), t('uploadFailed')) }
  }

  const captureImage = async () => {
    setAttachModal(false)
    const permission = await ImagePicker.requestCameraPermissionsAsync()
    if (!permission.granted) { Alert.alert(t('error'), t('cameraPermission')); return }
    try {
      const result = await ImagePicker.launchCameraAsync({ mediaTypes: ['images'], base64: true, quality: .86 })
      if (result.canceled) return
      const prepared = result.assets.flatMap((asset, index) => asset.base64 ? [{
        id: `${Date.now()}-camera-${index}`,
        name: asset.fileName ?? `camera-${index + 1}.jpg`,
        mimeType: asset.mimeType ?? 'image/jpeg',
        dataBase64: asset.base64,
      }] : [])
      setAttachments(current => [...current, ...prepared])
    } catch { Alert.alert(t('error'), t('uploadFailed')) }
  }

  const capabilityOptions = useMemo(() => buildPromptCapabilityOptions(catalog, attachments), [attachments, catalog])
  useEffect(() => {
    const active = parsePromptCapabilities(prompt).filter(part => part.type === 'capability')
    const unique = (kind: string) => [...new Set(active.filter(part => part.kind === kind).map(part => part.id))]
    setPluginIds(unique('plugin'))
    setSkillSlugs([...unique('skill'), ...unique('integration').map(id => `bob-work-${id}`)])
    setMcpNames(unique('mcp'))
    setDbNames(unique('db'))
  }, [prompt])
  const autocompleteItems = useMemo(() => buildPromptAutocompleteItems(prompt, catalog, slashCommands, promptSelectionRef.current.end), [catalog, prompt, slashCommands])
  const autocompleteQuery = detectPromptAutocomplete(prompt, promptSelectionRef.current.end)
  const selectAutocomplete = (item: PromptAutocompleteItem) => {
    const active = detectPromptAutocomplete(prompt, promptSelectionRef.current.end)
    if (!active) return
    const end = item.insert.endsWith(' ') && /\s/.test(prompt[promptSelectionRef.current.end] ?? '')
      ? promptSelectionRef.current.end + 1
      : promptSelectionRef.current.end
    promptEditorRef.current?.replaceRange(active.startIndex, end, item.insert)
  }
  const showWorkingLoader = ['starting', 'running', 'queued'].includes(taskState ?? '') && conversationApprovals.length === 0
  const showTaskActions = !bobWorking && latestTask && ['failed', 'cancelled'].includes(latestTask.state)

  const stopCurrentTask = () => {
    if (!api || !currentTaskId) return
    Alert.alert(t('stopTask'), t('stopTaskConfirm'), [{ text: t('cancel'), style: 'cancel' }, { text: t('stopTask'), style: 'destructive', onPress: () => {
      setActionBusy('stop')
      void api.cancelTask(currentTaskId).then(() => { setTaskState('cancelled'); return refreshHistory() }).catch(() => Alert.alert(t('error'), t('stopFailed'))).finally(() => setActionBusy(null))
    } }])
  }

  const retryCurrentTask = () => {
    if (!api || !latestTask) return
    Alert.alert(t('retryTask'), t('retryTaskConfirm'), [{ text: t('cancel'), style: 'cancel' }, { text: t('retryTask'), onPress: () => {
      setActionBusy('retry')
      void api.retryTask(latestTask.id).then(result => { setCurrentTaskId(result.session.taskId); setTaskState(result.session.awaitingApproval ? 'awaiting_approval' : 'starting'); return refreshHistory() }).catch(() => Alert.alert(t('error'), t('retryFailed'))).finally(() => setActionBusy(null))
    } }])
  }

  const decideApproval = async (approval: Approval, decision: 'approved' | 'denied', duration?: 'once' | 'task' | 'always') => {
    if (!api) return
    setActionBusy(approval.id)
    try {
      await api.resolveApproval(approval.id, decision, duration)
      if (decision === 'approved' && (duration === 'task' || duration === 'always')) {
        const group = approvalGroupFromActionType(approval.actionType)
        if (group) grantPermissionForTask(group)
      }
      await Promise.all([refreshApprovals(), refreshHistory()])
    } catch { Alert.alert(t('error'), t('approvalFailed')) } finally { setActionBusy(null) }
  }

  const featureCopy = bobFeatureCopy(language)
  useEffect(() => {
    setAcpQuestions([]); setAnswer('')
    if (!api || !currentTaskId || !bobWorking || icaSelected || !bootstrap?.bobFeatures?.acp) return
    let disposed = false, loading = false
    const syncQuestions = async () => {
      if (loading) return
      loading = true
      try { const value = await api.bobSessionState(currentTaskId); if (!disposed) setAcpQuestions(value.active && Array.isArray(value.questions) ? value.questions.filter(q => q && typeof q.id === 'string' && typeof q.question === 'string' && Array.isArray(q.options)).slice(0, 32) : []) }
      catch { if (!disposed) setAcpQuestions([]) }
      finally { loading = false }
    }
    void syncQuestions(); const timer = setInterval(() => void syncQuestions(), 2500)
    return () => { disposed = true; clearInterval(timer) }
  }, [api, currentTaskId, bobWorking, icaSelected, bootstrap?.bobFeatures?.acp])
  const pending = acpQuestions.find(q => !answered.includes(q.id))
  const pendingQuestion = pending ? { payload: pending } : undefined
  useEffect(() => { setAnswer('') }, [pending?.id])
  const answerQuestion = async () => {
    if (!api || !currentTaskId || !pendingQuestion || !answer.trim() || actionBusy) return
    const id = pendingQuestion.payload!.id as string
    setActionBusy('acp-input')
    try { await api.bobSession(currentTaskId, { requestId: id, text: answer }); setAnswered(previous => [...previous, id]); setAnswer('') }
    catch { Alert.alert(t('error'), featureCopy.failed) }
    finally { setActionBusy(null) }
  }

  useEffect(() => {
    if (!setHeaderModel || !hideHeader) return
    setHeaderModel({ label: icaSelected ? headerModelLabel(icaModel || 'IBM ICA') : 'IBM Bob', subtitle: icaSelected ? runtimeLabel(icaEndpointKind, t) : undefined, accessibilityLabel: `${chatErgonomicsCopy[language].model} : ${icaSelected ? icaModel : 'IBM Bob'}`, disabled: bobWorking || sending, onPress: () => { if (icaSelected && icaReady) setModelModal(true); else setProviderModal(true) } })
    return () => setHeaderModel(null)
  }, [setHeaderModel, hideHeader, icaSelected, icaModel, icaEndpointKind, icaReady, language, bobWorking, sending])

  return (
    <KeyboardAvoidingView enabled={false} style={commonStyles.screen} behavior={Platform.OS === 'ios' ? 'padding' : undefined} keyboardVerticalOffset={Platform.OS === 'ios' ? insets.top + (hideHeader ? 64 : 0) : 0}>
      {!hideHeader && <TopBar title={conversation.title} subtitle={`${project?.name ?? t('noProject')} · ${icaSelected ? icaModeName(agnoMode) : modes.find(item => item.id === bobMode)?.name ?? bobMode}`} subtitleLeading={!project ? <NoProjectIcon size={12} /> : undefined} onBack={onBack} />}
      {bobSupported && !icaSelected && featuresBridge && <Pressable testID="remote-bob-features" accessibilityRole="button" onPress={() => { setRestoreTarget(undefined); setFeaturesOpen(true) }} style={{ minHeight: 42, padding: 12, flexDirection: 'row', gap: 8 }}><Ionicons name="shield-checkmark-outline" color={colors.accent} size={18} /><Text style={{ color: colors.text }}>{featureCopy.title}</Text></Pressable>}
      {featuresBridge && <BobFeaturesPanel visible={featuresOpen} bridge={featuresBridge} language={language} running={bobWorking} initialTarget={restoreTarget} onClose={() => setFeaturesOpen(false)} />}
      {pendingQuestion && bobWorking && <View testID="bob-acp-question" style={{ padding: 12, gap: 8 }}><Text style={{ color: colors.text }}>{featureCopy.question}</Text><Text selectable style={{ color: colors.text }}>{safeActivityDetail(pendingQuestion.payload?.question)}</Text>{Array.isArray(pendingQuestion.payload?.options) && (pendingQuestion.payload.options as unknown[]).filter((o): o is string => typeof o === 'string').map(option => <Pressable key={option} accessibilityRole="button" style={{ padding: 8 }} onPress={() => setAnswer(option)}><Text style={{ color: colors.accent }}>{safeActivityDetail(option)}</Text></Pressable>)}<TextInput testID="bob-acp-answer" style={commonStyles.input} value={answer} onChangeText={setAnswer} placeholder={featureCopy.answer} /><Pressable testID="bob-acp-send" accessibilityRole="button" disabled={!answer.trim() || actionBusy !== null} style={{ padding: 10 }} onPress={() => void answerQuestion()}><Text style={{ color: colors.accent }}>{featureCopy.send}</Text></Pressable></View>}
      {loading ? <View style={commonStyles.empty}><ActivityIndicator color={colors.accent} /></View> : (
        <FlatList
          inverted
          data={messages}
          keyExtractor={item => item.id}
          style={styles.messages}
          contentContainerStyle={[styles.messagesContent, messages.length === 0 && { flexGrow: 1 }]}
          keyboardShouldPersistTaps="handled"
          keyboardDismissMode={Platform.OS === 'ios' ? 'interactive' : 'on-drag'}
          onScrollBeginDrag={() => { userScrolled.current = true }}
          onEndReached={() => { if (userScrolled.current) void loadOlder() }}
          onEndReachedThreshold={.35}
          renderItem={({ item }) => <MessageBubble message={item} capabilities={capabilityOptions} onRestore={item.author === 'user' && !bobWorking && restoreTargets.includes(item.id) ? () => { setRestoreTarget(item.id); setFeaturesOpen(true) } : undefined} onEdit={item.author === 'user' ? () => { setEditingMessageId(item.id); setPrompt(item.content); setAttachments([]) } : undefined} />}
          ItemSeparatorComponent={() => <View style={{ height: 9 }} />}
          ListHeaderComponent={<>
            <ActivityTimeline key={conversation.id} testID="remote-activity" events={activity.events} language={language} running={bobWorking} error={activity.error} onRetry={activity.retry} />
            {liveText ? <StreamingResponseBubble text={liveText} /> : showWorkingLoader ? <TypingDots accessibilityLabel={t('bobWorking')} /> : null}
          </>}
          ListFooterComponent={loadingOlder ? <View style={styles.older}><ActivityIndicator size="small" color={colors.accent} /><Text style={styles.olderText}>{t('loadingOlder')}</Text></View> : null}
          ListEmptyComponent={<View style={commonStyles.empty}><Ionicons name="sparkles-outline" size={44} color={colors.accent} /><Text style={commonStyles.emptyText}>{t('noMessages')}</Text></View>}
        />
      )}
      {conversationApprovals.map(approval => <ApprovalCard key={approval.id} approval={approval} busy={actionBusy === approval.id} onDecision={(decision, duration) => void decideApproval(approval, decision, duration)} />)}
      {showSubagentStatus ? <SubagentStatusPanel events={subagentActivities} t={t} /> : null}
      <View style={styles.composer}>
        {promptQueue.length > 0 && <View style={styles.queuePanel}>
          <View style={styles.queueHeader}><Ionicons name="layers-outline" size={15} color={colors.accent} /><Text style={styles.queueTitle}>{t('queuedPrompts', { count: promptQueue.length })}</Text><Pressable onPress={() => setPromptQueue([])}><Text style={styles.queueClear}>{t('clearQueue')}</Text></Pressable></View>
          {promptQueue.slice(0, 3).map((item, index) => <View style={styles.queueItem} key={item.id}><Text style={styles.queuePrompt} numberOfLines={1}>{item.prompt}</Text><Pressable disabled={index === 0} onPress={() => moveQueuedPrompt(index, -1)} accessibilityLabel={t('moveUp')}><Ionicons name="chevron-up" size={17} color={index === 0 ? colors.border : colors.textMuted} /></Pressable><Pressable disabled={index === promptQueue.length - 1} onPress={() => moveQueuedPrompt(index, 1)} accessibilityLabel={t('moveDown')}><Ionicons name="chevron-down" size={17} color={index === promptQueue.length - 1 ? colors.border : colors.textMuted} /></Pressable><Pressable onPress={() => setPromptQueue(current => current.filter(value => value.id !== item.id))} accessibilityLabel={t('remove')}><Ionicons name="close-circle" size={18} color={colors.textMuted} /></Pressable></View>)}
        </View>}
        {showTaskActions ? <View style={styles.taskActions}>
          {!bobWorking && latestTask && ['failed', 'cancelled'].includes(latestTask.state) ? <Pressable style={styles.taskAction} onPress={retryCurrentTask} disabled={actionBusy !== null}><Ionicons name="refresh-outline" size={17} color={colors.accent} /><Text style={styles.taskActionText}>{t('retryTask')}</Text></Pressable> : null}
        </View> : null}
        {editingMessageId ? <View style={styles.composerBanner}><Ionicons name="create-outline" size={15} color={colors.accent} /><Text style={styles.composerBannerText}>{t('editingPrompt')}</Text><Pressable accessibilityLabel={t('cancelEdit')} onPress={() => { setEditingMessageId(null); setPrompt('') }}><Ionicons name="close-circle" size={18} color={colors.textMuted} /></Pressable></View> : null}
        {attachments.length > 0 && <ScrollView horizontal style={styles.attachmentScroller} showsHorizontalScrollIndicator={false} contentContainerStyle={styles.attachments}>{attachments.map(attachment => <View style={styles.attachment} key={attachment.id}><Ionicons name={attachment.mimeType?.startsWith('image/') ? 'image-outline' : 'document-outline'} size={15} color={colors.accent} /><Text style={styles.attachmentName} numberOfLines={1}>{attachment.name}</Text><Pressable accessibilityRole="button" accessibilityLabel={`${t('remove')} ${attachment.name}`} style={{ minWidth: 44, minHeight: 44, alignItems: 'center', justifyContent: 'center' }} onPress={() => setAttachments(current => current.filter(item => item.id !== attachment.id))}><Ionicons name="close-circle" size={17} color={colors.textMuted} /></Pressable></View>)}</ScrollView>}
        <PromptAutocompleteList items={autocompleteItems} title={t(autocompleteQuery?.trigger === '/' ? 'bobCommands' : 'addToPrompt')} onSelect={selectAutocomplete} />
        <View style={styles.promptRow}>
          <Pressable style={styles.plus} onPress={() => setAttachModal(true)} accessibilityLabel={t('attach')}>
            <Ionicons name="add" size={25} color={colors.text} />
          </Pressable>
          <PromptRichEditor ref={promptEditorRef} style={styles.prompt} value={prompt} capabilities={capabilityOptions} onChangeText={setPrompt} onSelectionChange={selection => { promptSelectionRef.current = selection }} placeholder={t('promptPlaceholder')} />
          {bobWorking && currentTaskId
            ? <Pressable style={[styles.send, styles.inlineStop, actionBusy !== null && styles.sendDisabled]} onPress={stopCurrentTask} disabled={actionBusy !== null} accessibilityLabel={t('stopTask')}>{actionBusy === 'stop' ? <ActivityIndicator size="small" color={colors.white} /> : <Ionicons name="stop" size={18} color={colors.white} />}</Pressable>
            : <Pressable style={[styles.send, (!prompt.trim() || sending) && styles.sendDisabled]} onPress={() => void send()} disabled={!prompt.trim() || sending} accessibilityLabel={t('send')}>{sending ? <ActivityIndicator size="small" color={colors.white} /> : <Ionicons name="arrow-up" size={22} color={colors.white} />}</Pressable>}
        </View>
        <View style={styles.composerMetaRow}>
          {runtimeSelectorVisible ? (
            <Pressable style={styles.modeChip} onPress={() => setProviderModal(true)} accessibilityLabel={t(bobSupported ? 'providerTitle' : 'inferenceProviderTitle')}>
              <Text style={styles.modeChipText}>{agentProvider === 'ica' ? runtimeLabel(icaEndpointKind, t) : t('providerBob')}</Text>
              <Ionicons name="chevron-up" size={13} color={colors.textMuted} />
            </Pressable>
          ) : null}
          {icaReady && icaSelected ? (
            <>
              <Pressable style={styles.modeChip} onPress={() => { setModelSearch(''); setModelModal(true) }} accessibilityLabel={t('icaModels')}>
                <Text style={styles.modeChipText}>{icaModel ? shortIcaModelId(icaModel) : t('icaModels')}</Text>
                <Ionicons name="chevron-up" size={13} color={colors.textMuted} />
              </Pressable>
              <Pressable style={styles.modeChip} onPress={() => setEffortModal(true)} accessibilityLabel={t('icaReasoning')}>
                <Text style={styles.modeChipText}>{icaEffort}</Text>
                <Ionicons name="chevron-up" size={13} color={colors.textMuted} />
              </Pressable>
            </>
          ) : null}
          <Pressable style={styles.modeChip} onPress={() => setModeModal(true)} accessibilityLabel={t('modeAndPermissions')}>
            <Ionicons name="sparkles-outline" size={14} color={colors.accent} />
            <Text style={styles.modeChipText}>{icaSelected ? (icaModeName(agnoMode) === 'Orchestrator' ? 'Mode' : icaModeName(agnoMode)) : (bobMode === 'agent' || bobMode === 'general_work' ? 'Mode' : modeLabel(bobMode, t))}</Text>
            <Text style={styles.permChipText}>
              {taskApproval.autoApprovalEnabled && taskApproval.allowedPermissions.length > 0
                ? t('permStatusAuto')
                : t('permStatusAsk')}
            </Text>
            <Ionicons name="chevron-up" size={13} color={colors.textMuted} />
          </Pressable>
        </View>
      </View>

      <AppModal visible={modeModal} title={t('modeAndPermissions')} onClose={() => setModeModal(false)}>
        <ScrollView showsVerticalScrollIndicator={false}>
          <Text style={styles.sectionTitle}>{t('mode')}</Text>
          {visibleModes.map(item => (
            <Pressable key={item.id} style={styles.selectorRow} onPress={() => setSelectedMode(item.id)}>
              <View style={{ flex: 1 }}>
                <Text style={styles.selectorName}>{icaSelected ? item.name : modeLabel(item.id, t)}</Text>
                {item.description ? <Text style={styles.selectorDesc} numberOfLines={2}>{item.description}</Text> : null}
              </View>
              {selectedModeSlug === item.id ? <Ionicons name="checkmark-circle" color={colors.accent} size={22} /> : null}
            </Pressable>
          ))}
          <TaskPermissionsList
            mode={selectedModeSlug}
            mcpEnabled={bootstrap?.settings.mcpEnabled !== false}
            subagentsEnabled={bootstrap?.settings.subagentsEnabled !== false}
            icaRuntime={icaSelected}
            t={t}
          />
          <Pressable style={[commonStyles.primaryButton, { marginTop: 16, marginBottom: 8 }]} onPress={() => setModeModal(false)}>
            <Text style={commonStyles.primaryButtonText}>{t('done')}</Text>
          </Pressable>
        </ScrollView>
      </AppModal>

      {runtimeSelectorVisible ? (
        <AppModal testID="remote-provider-picker" visible={providerModal} title={t(bobSupported ? 'providerTitle' : 'inferenceProviderTitle')} onClose={() => setProviderModal(false)}>
          {bobSupported ? (
            <Pressable style={styles.selectorRow} onPress={() => selectAgentProvider('bob')}>
              <View style={{ flex: 1 }}>
                <Text style={styles.selectorName}>{t('providerBob')}</Text>
                <Text style={styles.selectorDesc}>{t('providerBobDesc')}</Text>
              </View>
              {agentProvider === 'bob' ? <Ionicons name="checkmark-circle" color={colors.accent} size={22} /> : null}
            </Pressable>
          ) : null}
          {agentSupport.filter((kind): kind is InferenceRuntimeKind => kind !== 'bob').map(kind => {
            const runtime = configuredAgentRuntimes.find(item => item.kind === kind)
            return (
              <Pressable key={kind} testID={`remote-provider-${kind}`} accessibilityRole="button" style={[styles.selectorRow, !runtime && styles.selectorRowDisabled]} disabled={!runtime} onPress={() => selectAgentRuntime(kind)}>
                <View style={{ flex: 1 }}>
                  <Text style={styles.selectorName}>{runtimeLabel(kind, t)}</Text>
                  <Text style={styles.selectorDesc}>{runtimeDescription(kind, t)}{runtime ? '' : ` · ${t('runtimeNotConfigured')}`}</Text>
                </View>
                {agentProvider === 'ica' && icaEndpointKind === kind ? <Ionicons name="checkmark-circle" color={colors.accent} size={22} /> : null}
              </Pressable>
            )
          })}
        </AppModal>
      ) : null}

      {icaReady ? (
        <AppModal testID="remote-model-picker" visible={modelModal} title={t('icaModels')} dismissOnSwipe onClose={() => { if (!modelSaveLock.current) setModelModal(false) }}>
          <View style={styles.catalogSearch}>
            <Ionicons name="search" size={17} color={colors.textMuted} />
            <TextInput
              value={modelSearch}
              onChangeText={setModelSearch}
              style={styles.catalogSearchInput}
              placeholder={t('searchModels')}
              placeholderTextColor={colors.textMuted}
              autoCorrect={false}
              autoCapitalize="none"
              accessibilityLabel={t('searchModels')}
            />
            {modelSearch ? <Pressable onPress={() => setModelSearch('')} hitSlop={8}><Ionicons name="close-circle" size={18} color={colors.textMuted} /></Pressable> : null}
          </View>
          <ScrollView keyboardShouldPersistTaps="handled" showsVerticalScrollIndicator={false}>
            {icaModels.length === 0 ? <Text style={styles.emptySection}>{t('icaNoModels')}</Text> : filteredIcaModels.length === 0 ? <Text style={styles.emptySection}>{t('noModelMatch')}</Text> : filteredIcaModels.map(item => (
              <Pressable key={item} testID={`remote-model-option-${item}`} accessibilityRole="radio" accessibilityState={{ checked: item === icaModel, disabled: modelSaving || bobWorking }} disabled={modelSaving || bobWorking} style={styles.selectorRow} onPress={() => {
                if (modelSaveLock.current || bobWorking) return
                modelSaveLock.current = true; setModelSaving(true)
                void persistAgentRuntime({ icaDefaultModel: item }).then(saved => { if (saved) setModelModal(false) }).finally(() => { modelSaveLock.current = false; if (mounted.current) setModelSaving(false) })
              }}>
                <View style={{ flex: 1 }}>
                  <Text style={styles.selectorName}>{shortIcaModelId(item)}</Text>
                  <Text style={styles.selectorDesc}>{item}</Text>
                </View>
                {item === icaModel ? <Ionicons name="checkmark-circle" color={colors.accent} size={22} /> : null}
              </Pressable>
            ))}
          </ScrollView>
        </AppModal>
      ) : null}

      {icaReady ? (
        <AppModal visible={effortModal} title={t('icaReasoning')} onClose={() => setEffortModal(false)}>
          {(['low', 'medium', 'high'] as const).map(item => (
            <Pressable key={item} style={styles.selectorRow} onPress={() => {
              icaLocalOverrideRef.current = true
              setIcaEffort(item)
              void persistAgentRuntime({ icaReasoningEffort: item })
              setEffortModal(false)
            }}>
              <Text style={[styles.selectorName, { flex: 1 }]}>{item}</Text>
              {item === icaEffort ? <Ionicons name="checkmark-circle" color={colors.accent} size={22} /> : null}
            </Pressable>
          ))}
        </AppModal>
      ) : null}

      <PromptAddMenu
        onBeforeOpen={() => promptEditorRef.current?.blur()}
        visible={attachModal}
        capabilities={capabilityOptions}
        t={t}
        onClose={() => setAttachModal(false)}
        onAddFile={() => void attachDocuments()}
        onAddPhoto={() => void attachImage()}
        onCamera={() => void captureImage()}
        onInsertCapability={option => promptEditorRef.current?.insertCapability(option)}
      />
    </KeyboardAvoidingView>
  )
}

function StreamingResponseBubble({ text }: { text: string }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  return (
    <View style={[styles.messageRow, styles.streamingMessage]} accessibilityLiveRegion="polite">
      <View style={styles.avatar}><Image source={require('../../assets/bob-avatar.png')} style={styles.avatarImage} resizeMode="contain" /></View>
      <View style={[styles.bubble, styles.assistantBubble]}>
        <Text style={styles.author}>Bob</Text>
        <MessageMarkdown value={text} />
      </View>
    </View>
  )
}

function ApprovalCard({ approval, busy, onDecision }: { approval: Approval; busy: boolean; onDecision: (decision: 'approved' | 'denied', duration?: 'once' | 'task' | 'always') => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { t } = useContext(AppContext)
  return (
    <View style={styles.approvalCard}>
      <View style={styles.approvalHeader}><Ionicons name="shield-checkmark-outline" size={20} color={colors.warning} /><View style={{ flex: 1 }}><Text style={styles.approvalTitle}>{t('taskApproval')}</Text><Text style={styles.approvalRisk}>{t('risk', { level: riskLevelLabel(approval.riskLevel, t) })}</Text></View>{busy ? <ActivityIndicator size="small" color={colors.accent} /> : null}</View>
      <Text style={styles.approvalDescription}>{approval.humanDescription}</Text>
      {approval.commandOrChange ? <Text style={styles.approvalCommand} numberOfLines={3}>{approval.commandOrChange}</Text> : null}
      <View style={styles.approvalActions}>
        <Pressable style={[styles.approvalButton, styles.denyButton]} disabled={busy} onPress={() => onDecision('denied')}><Text style={styles.denyText}>{t('deny')}</Text></Pressable>
        <Pressable style={[styles.approvalButton, styles.allowButton]} disabled={busy} onPress={() => onDecision('approved', 'once')}><Text style={styles.allowText}>{t('approveOnce')}</Text></Pressable>
        <Pressable style={styles.approvalButton} disabled={busy} onPress={() => onDecision('approved', 'task')}><Text style={styles.taskActionText}>{t('approveTask')}</Text></Pressable>
        {approval.riskLevel !== 'critical' ? <Pressable style={styles.approvalButton} disabled={busy} onPress={() => onDecision('approved', 'always')}><Text style={styles.taskActionText}>{t('approveAlways')}</Text></Pressable> : null}
      </View>
    </View>
  )
}

function MessageBubble({ message, capabilities, onEdit, onRestore }: { message: Message; capabilities: PromptCapabilityOption[]; onEdit?: () => void; onRestore?: () => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { language, t } = useContext(AppContext)
  const user = message.author === 'user'
  const attachments = Array.isArray(message.attachments) ? message.attachments : []
  const timestamp = formatMessageTimestamp(message.createdAt, language)
  return (
    <View style={[styles.messageRow, user && styles.userMessageRow]}>
      {!user && <View style={styles.avatar}><Image source={require('../../assets/bob-avatar.png')} style={styles.avatarImage} resizeMode="contain" /></View>}
      <View style={[styles.bubble, user ? styles.userBubble : styles.assistantBubble]}>
        <View style={styles.messageHeader}>
          <Text style={[styles.author, user && styles.userAuthor]}>{user ? t('you') : 'Bob'}</Text>
          {timestamp ? <Text style={[styles.time, user && styles.userTime]}>{timestamp}</Text> : null}
        </View>
        {user
          ? <PromptRichText value={message.content} capabilities={capabilities} textColor={colors.white} />
          : <MessageMarkdown value={message.content} />}
        {!user ? mapSpecsFromToolsUsed(message.toolsUsed).map((spec, index) => <ConversationMapCard key={`${spec.title}-${index}`} spec={spec} />) : null}
        {!user && message.artifacts?.length ? <ArtifactResources artifacts={message.artifacts} /> : null}
        {!user && message.fileChanges?.length ? <FileChanges changes={message.fileChanges} /> : null}
        {attachments.length > 0 && <View style={styles.messageAttachments}>{attachments.map((attachment, index) => {
          const value = attachment as { name?: string; type?: string }
          return <View key={`${message.id}-attachment-${index}`} style={styles.messageAttachment}><Ionicons name={value.type === 'image' ? 'image-outline' : 'document-outline'} size={13} color={user ? colors.white : colors.accent} /><Text style={[styles.messageAttachmentText, user && styles.userAttachmentText]} numberOfLines={1}>{value.name ?? t('attachment')}</Text></View>
        })}</View>}
        <View style={[styles.messageActions, user && styles.userMessageActions]}>
          {onRestore && <Pressable testID="remote-message-restore" style={styles.messageAction} onPress={onRestore}><Ionicons name="arrow-undo-outline" size={13} color={user ? colors.white : colors.textMuted} /><Text style={[styles.messageActionText, user && styles.userMessageActionText]}>{bobFeatureCopy(language).toMessage}</Text></Pressable>}
          {onEdit && <Pressable style={styles.messageAction} onPress={onEdit}><Ionicons name="create-outline" size={13} color={user ? colors.white : colors.textMuted} /><Text style={[styles.messageActionText, user && styles.userMessageActionText]}>{t('editPrompt')}</Text></Pressable>}
          <Pressable style={styles.messageAction} onPress={() => void Clipboard.setStringAsync(message.content).then(() => Alert.alert(t('copied')))}><Ionicons name="copy-outline" size={13} color={user ? colors.white : colors.textMuted} /><Text style={[styles.messageActionText, user && styles.userMessageActionText]}>{t('copyMarkdown')}</Text></Pressable>
          {!user && <Pressable style={styles.messageAction} onPress={() => void Share.share({ message: message.content })}><Ionicons name="share-outline" size={13} color={colors.textMuted} /><Text style={styles.messageActionText}>{t('shareResponse')}</Text></Pressable>}
        </View>
      </View>
    </View>
  )
}

function FileChanges({ changes }: { changes: FileChange[] }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { t } = useContext(AppContext)
  const presentation = {
    created: { label: t('fileCreated'), icon: 'add-circle-outline' as const, color: colors.success },
    modified: { label: t('fileModified'), icon: 'create-outline' as const, color: colors.warning },
    deleted: { label: t('fileDeleted'), icon: 'trash-outline' as const, color: colors.danger },
  }
  return <View style={styles.fileChanges} accessibilityLabel={t('fileChanges')}>
    <Text style={styles.fileChangesTitle}>{t('fileChanges')}</Text>
    {changes.map(change => {
      const item = presentation[change.changeType]
      const name = change.path.split(/[\\/]/).filter(Boolean).pop() ?? change.path
      return <View style={styles.fileChange} key={`${change.changeType}:${change.path}`}>
        <Ionicons name={item.icon} size={16} color={item.color} />
        <Text style={styles.fileChangePath} numberOfLines={1}>{name}</Text>
        <Text style={[styles.fileChangeStatus, { color: item.color }]}>{item.label}</Text>
      </View>
    })}
  </View>
}

export function MessageMarkdown({ value }: { value: string }) {
  const { colors, commonStyles, scheme } = useTheme()
  const styles = useThemedStyles(themedStyles)
  const bobMarkdownRenderer = useMemo(() => new BobMarkdownRenderer(colors), [colors])

  const textColor = colors.text
  const elements = useMarkdown(normalizeAssistantMarkdown(value), {
    renderer: bobMarkdownRenderer,
    colorScheme: scheme,
    theme: { colors: { text: textColor, link: colors.accent, code: textColor, border: colors.border } },
    styles: {
      // Align with Bob Desktop ui-specification type scale (15px body).
      text: { color: textColor, fontSize: 15, lineHeight: 22 },
      paragraph: { marginTop: 0, marginBottom: 8 },
      h1: { color: textColor, fontSize: 22, lineHeight: 28, marginBottom: 8, fontWeight: '700' },
      h2: { color: textColor, fontSize: 20, lineHeight: 26, marginBottom: 7, fontWeight: '700' },
      h3: { color: textColor, fontSize: 17, lineHeight: 23, marginBottom: 6, fontWeight: '700' },
      h4: { color: textColor, fontSize: 15, lineHeight: 21, marginBottom: 5, fontWeight: '700' },
      h5: { color: textColor, fontSize: 14, lineHeight: 20, marginBottom: 4, fontWeight: '600' },
      h6: { color: textColor, fontSize: 13, lineHeight: 19, marginBottom: 4, fontWeight: '600' },
      list: { marginVertical: 4 },
      li: { color: textColor, fontSize: 15, lineHeight: 22 },
      blockquote: { borderLeftWidth: 3, borderLeftColor: colors.accent, paddingLeft: 10, marginVertical: 6, opacity: .92 },
      codespan: { color: textColor, backgroundColor: colors.code, fontFamily: Platform.select({ ios: 'Menlo', default: 'monospace' }), fontSize: 13 },
      code: { backgroundColor: colors.code, borderWidth: 1, borderColor: colors.border, borderRadius: 10, padding: 10, marginVertical: 7 },
      table: { borderWidth: 1, borderColor: colors.border, borderRadius: 8, marginVertical: 8 },
      tableRow: { borderBottomWidth: 1, borderBottomColor: colors.border },
      tableCell: { paddingHorizontal: 8, paddingVertical: 7, minWidth: 88 },
      hr: { backgroundColor: colors.border, height: 1, marginVertical: 9 },
    },
  })
  return <View style={styles.markdown}>{elements.map((element, index) => <Fragment key={`markdown-${index}`}>{element}</Fragment>)}</View>
}

class BobMarkdownRenderer extends Renderer {
  constructor(private colors: ThemeColors) { super() }
  private get styles() { return themedStyles(this.colors) }
  override code(text: string, _language?: string, containerStyle?: ViewStyle, textStyle?: TextStyle): ReactNode {
    const { colors, styles } = this
    return (
      <View key={this.getKey()} style={styles.markdownCodeFrame}>
        <Pressable
          style={styles.markdownCodeCopy}
          accessibilityLabel="Copy"
          onPress={() => void Clipboard.setStringAsync(text)}
        >
          <Ionicons name="copy-outline" size={14} color={colors.textMuted} />
        </Pressable>
        <ScrollView
          horizontal
          nestedScrollEnabled
          showsHorizontalScrollIndicator
          style={styles.markdownCodeScroll}
          contentContainerStyle={[containerStyle, styles.markdownCodeScrollContent]}
        >
          <View><Text selectable style={textStyle}>{text}</Text></View>
        </ScrollView>
      </View>
    )
  }

  override table(header: ReactNode[][], rows: ReactNode[][][]): ReactNode {
    const { styles } = this
    const columnCount = Math.max(header.length, ...rows.map(row => row.length), 1)
    const regularCellWidth = columnCount <= 2 ? 180 : 150
    const renderRow = (cells: ReactNode[][], headerRow: boolean, rowIndex: number) => (
      <View
        key={`markdown-table-row-${rowIndex}`}
        style={[styles.markdownTableRow, headerRow && styles.markdownTableHeaderRow]}
      >
        {Array.from({ length: columnCount }, (_, cellIndex) => (
          <View
            key={`markdown-table-cell-${rowIndex}-${cellIndex}`}
            style={[
              styles.markdownTableCell,
              { width: cellIndex === 0 ? Math.max(165, regularCellWidth) : regularCellWidth },
              cellIndex === columnCount - 1 && styles.markdownTableLastCell,
            ]}
          >
            {cells[cellIndex] ?? null}
          </View>
        ))}
      </View>
    )

    return (
      <ScrollView
        key={this.getKey()}
        horizontal
        nestedScrollEnabled
        showsHorizontalScrollIndicator
        style={styles.markdownTableScroll}
        contentContainerStyle={styles.markdownTableScrollContent}
      >
        <View style={styles.markdownTable}>
          {renderRow(header, true, 0)}
          {rows.map((row, index) => renderRow(row, false, index + 1))}
        </View>
      </ScrollView>
    )
  }
}



function ArtifactResources({ artifacts }: { artifacts: RemoteArtifact[] }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { api, t } = useContext(AppContext)
  const [busyId, setBusyId] = useState<string | null>(null)
  const [expandedArtifact, setExpandedArtifact] = useState<RemoteArtifact | null>(null)

  const openOrDownload = async (artifact: RemoteArtifact) => {
    if (!api || busyId) return
    setBusyId(artifact.id)
    try {
      const root = FileSystem.documentDirectory ?? FileSystem.cacheDirectory
      if (!root) throw new Error('storage-unavailable')
      const directory = `${root}bob-artifacts/`
      await FileSystem.makeDirectoryAsync(directory, { intermediates: true })
      const safeName = artifact.fileName.replace(/[^a-zA-Z0-9._-]+/g, '_') || `artifact-${artifact.id}`
      const target = `${directory}${artifact.id}-${safeName}`
      const result = await FileSystem.downloadAsync(
        api.artifactContentUrl(artifact.id, true),
        target,
        { headers: api.authorizationHeaders() },
      )
      if (await Sharing.isAvailableAsync()) {
        await Sharing.shareAsync(result.uri, { mimeType: artifact.mimeType, dialogTitle: artifact.title })
      } else {
        Alert.alert(artifact.title, t('downloadComplete'))
      }
    } catch {
      Alert.alert(t('error'), t('artifactFailed'))
    } finally {
      setBusyId(null)
    }
  }

  return (
    <View style={styles.artifacts}>
      <Text style={styles.artifactsTitle}>{t('artifacts')}</Text>
      {artifacts.map(artifact => (
        <View style={styles.artifactCard} key={artifact.id}>
          {artifact.inlinePreview ? <InlineArtifact artifact={artifact} /> : null}
          <View style={styles.artifactInfo}>
            <View style={styles.artifactIcon}><Ionicons name={artifact.mimeType === 'application/pdf' ? 'document-text-outline' : artifact.mimeType.includes('presentation') ? 'easel-outline' : artifact.mimeType.includes('spreadsheet') ? 'grid-outline' : 'document-attach-outline'} size={18} color={colors.accent} /></View>
            <View style={styles.artifactTextGroup}><Text style={styles.artifactName} numberOfLines={2}>{artifact.title}</Text><Text style={styles.artifactMeta} numberOfLines={1}>{artifact.fileName}{artifact.size ? ` · ${formatBytes(artifact.size)}` : ''}</Text></View>
          </View>
          {isHtmlArtifact(artifact) ? <Pressable style={styles.artifactAction} onPress={() => setExpandedArtifact(artifact)}><Ionicons name="expand-outline" size={17} color={colors.accent} /><Text style={styles.artifactActionText}>{t('openPreview')}</Text></Pressable> : null}
          <Pressable style={styles.artifactAction} onPress={() => void openOrDownload(artifact)} disabled={busyId !== null}>
            {busyId === artifact.id ? <ActivityIndicator size="small" color={colors.accent} /> : <Ionicons name="download-outline" size={17} color={colors.accent} />}
            <Text style={styles.artifactActionText} numberOfLines={1}>{artifact.inlinePreview ? t('download') : t('openOrDownload')}</Text>
          </Pressable>
        </View>
      ))}
      <VisualizationPreviewModal artifact={expandedArtifact} onClose={() => setExpandedArtifact(null)} />
    </View>
  )
}

function isHtmlArtifact(artifact: RemoteArtifact) {
  return artifact.mimeType.toLowerCase().startsWith('text/html') || /\.html?$/i.test(artifact.fileName)
}

function InlineArtifact({ artifact }: { artifact: RemoteArtifact }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { api } = useContext(AppContext)
  const [content, setContent] = useState<string | null>(null)
  const [imageAspectRatio, setImageAspectRatio] = useState<number | null>(null)
  const isSvg = artifact.mimeType === 'image/svg+xml'
  const isHtml = isHtmlArtifact(artifact)

  useEffect(() => {
    let disposed = false
    if ((isSvg || isHtml) && api) {
      setContent(null)
      void api.artifactText(artifact.id).then(value => { if (!disposed) setContent(value) }).catch(() => undefined)
    }
    return () => { disposed = true }
  }, [api, artifact.id, isHtml, isSvg])

  useEffect(() => setImageAspectRatio(null), [artifact.id])

  if (!api) return null
  return (
    <View style={[styles.artifactPreview, imageAspectRatio ? { height: undefined, aspectRatio: imageAspectRatio } : null]}>
      {isSvg
        ? content ? <SvgXml xml={content} width="100%" height="100%" /> : <ActivityIndicator color={colors.accent} />
        : isHtml ? content ? <WebView source={{ html: safeVisualizationHtml(content) }} originWhitelist={['about:blank', 'https://*']} javaScriptEnabled domStorageEnabled={false} setSupportMultipleWindows={false} scrollEnabled nestedScrollEnabled bounces showsHorizontalScrollIndicator showsVerticalScrollIndicator injectedJavaScript={visualizationScrollScript} onShouldStartLoadWithRequest={(request) => isAllowedVisualizationRequest(request.url)} style={styles.artifactWebView} /> : <ActivityIndicator color={colors.accent} />
        : <Image source={{ uri: api.artifactContentUrl(artifact.id), headers: api.authorizationHeaders() }} style={styles.artifactImage} resizeMode="contain" onLoad={(event) => {
          const { width, height } = event.nativeEvent.source
          if (width > 0 && height > 0) setImageAspectRatio(width / height)
        }} />}
    </View>
  )
}

function VisualizationPreviewModal({ artifact, onClose }: { artifact: RemoteArtifact | null; onClose: () => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const { api, t } = useContext(AppContext)
  const { height: windowHeight } = useWindowDimensions()
  const [content, setContent] = useState<string | null>(null)
  useEffect(() => {
    let disposed = false
    if (artifact && api && isHtmlArtifact(artifact)) {
      setContent(null)
      void api.artifactText(artifact.id).then(value => { if (!disposed) setContent(value) }).catch(() => undefined)
    }
    return () => { disposed = true }
  }, [api, artifact])
  if (!artifact || !isHtmlArtifact(artifact)) return null
  return <AppModal visible title={artifact.title || t('interactiveVisualization')} onClose={onClose}>
    <View style={[styles.visualizationModalContent, { height: Math.max(280, Math.floor(windowHeight * .68)) }]}>
      {content ? <WebView source={{ html: safeVisualizationHtml(content) }} originWhitelist={['about:blank', 'https://*']} javaScriptEnabled domStorageEnabled={false} setSupportMultipleWindows={false} scrollEnabled nestedScrollEnabled bounces showsHorizontalScrollIndicator showsVerticalScrollIndicator injectedJavaScript={visualizationScrollScript} onShouldStartLoadWithRequest={(request) => isAllowedVisualizationRequest(request.url)} style={styles.visualizationModalWebView} /> : <ActivityIndicator color={colors.accent} />}
    </View>
  </AppModal>
}

function TypingDots({ accessibilityLabel }: { accessibilityLabel: string }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const values = useRef([0, 1, 2].map(() => new Animated.Value(0))).current

  useEffect(() => {
    const animations = values.map((value, index) => Animated.loop(Animated.sequence([
      Animated.delay(index * 180),
      Animated.timing(value, { toValue: 1, duration: 240, easing: Easing.out(Easing.quad), useNativeDriver: true }),
      Animated.timing(value, { toValue: 0, duration: 360, easing: Easing.in(Easing.quad), useNativeDriver: true }),
      Animated.delay((2 - index) * 180 + 300),
    ])))
    animations.forEach(animation => animation.start())
    return () => animations.forEach(animation => animation.stop())
  }, [values])

  return (
    <View style={styles.typingDots} accessibilityRole="progressbar" accessibilityLabel={accessibilityLabel}>
      {values.map((value, index) => (
        <Animated.View
          key={index}
          style={[
            styles.typingDot,
            {
              opacity: value.interpolate({ inputRange: [0, 1], outputRange: [.4, 1] }),
              transform: [{ translateY: value.interpolate({ inputRange: [0, 1], outputRange: [0, -5] }) }],
            },
          ]}
        />
      ))}
    </View>
  )
}

function formatBytes(value: number) {
  if (value < 1024) return `${value} o`
  if (value < 1024 * 1024) return `${Math.round(value / 1024)} Ko`
  return `${(value / (1024 * 1024)).toFixed(1)} Mo`
}

function shortIcaModelId(id: string): string {
  const parts = id.split(/[/:]+/).filter(Boolean)
  return parts[parts.length - 1] || id
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  messages: { flex: 1 }, messagesContent: { flexGrow: 1, justifyContent: 'flex-end', paddingHorizontal: 12, paddingVertical: 18 }, messageRow: { width: '100%', flexDirection: 'row', alignItems: 'flex-start', gap: 8 }, userMessageRow: { justifyContent: 'flex-end' }, streamingMessage: { marginTop: 9 }, avatar: { width: 30, height: 30, borderRadius: 10, backgroundColor: colors.white, borderWidth: 1, borderColor: colors.border, overflow: 'hidden', alignItems: 'center', justifyContent: 'center' }, avatarImage: { width: 29, height: 29 },
  bubble: { maxWidth: '88%', borderRadius: 18, paddingHorizontal: 13, paddingVertical: 10 }, userBubble: { backgroundColor: '#386FDA', borderBottomRightRadius: 6 }, assistantBubble: { flex: 1, backgroundColor: colors.surface, borderWidth: 1, borderColor: colors.border, borderTopLeftRadius: 6 }, messageHeader: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12, marginBottom: 5 }, author: { color: colors.accent, fontSize: 10, fontWeight: '900', textTransform: 'uppercase', letterSpacing: .5 }, userAuthor: { color: '#E0EAFF' }, time: { color: colors.textMuted, fontSize: 9, opacity: .8 }, userTime: { color: '#E0EAFF' }, userPlainText: { color: colors.white, fontSize: 15, lineHeight: 22 }, markdown: { width: '100%', overflow: 'hidden' },
  markdownCodeFrame: { position: 'relative', width: '100%', marginVertical: 7 }, markdownCodeCopy: { position: 'absolute', top: 8, right: 8, zIndex: 2, width: 28, height: 28, borderRadius: 8, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.surfaceRaised, borderWidth: 1, borderColor: colors.border }, markdownCodeScroll: { width: '100%', maxWidth: '100%' }, markdownCodeScrollContent: { minWidth: '100%', paddingTop: 4 },
  markdownTableScroll: { width: '100%', maxWidth: '100%', marginVertical: 8, borderWidth: 1, borderColor: colors.border, borderRadius: 10, backgroundColor: colors.surface, overflow: 'hidden' }, markdownTableScrollContent: { flexGrow: 1 }, markdownTable: { flexGrow: 1 }, markdownTableRow: { flexDirection: 'row', borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: colors.border }, markdownTableHeaderRow: { backgroundColor: colors.surfaceRaised }, markdownTableCell: { minHeight: 42, justifyContent: 'flex-start', paddingHorizontal: 10, paddingVertical: 8, borderRightWidth: StyleSheet.hairlineWidth, borderRightColor: colors.border }, markdownTableLastCell: { borderRightWidth: 0 },
  messageAttachments: { flexDirection: 'row', flexWrap: 'wrap', gap: 6, marginTop: 4 }, messageAttachment: { maxWidth: 210, flexDirection: 'row', alignItems: 'center', gap: 5, paddingHorizontal: 8, paddingVertical: 5, borderRadius: 8, backgroundColor: colors.surfaceRaised }, messageAttachmentText: { maxWidth: 165, color: colors.textMuted, fontSize: 10 }, userAttachmentText: { color: colors.white }, older: { flexDirection: 'row', justifyContent: 'center', alignItems: 'center', gap: 8, paddingVertical: 15 }, olderText: { color: colors.textMuted, fontSize: 11 },
  messageActions: { flexDirection: 'row', flexWrap: 'wrap', gap: 10, marginTop: 7, paddingTop: 6, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: colors.border }, userMessageActions: { borderTopColor: '#8FB0FF' }, messageAction: { minHeight: 24, flexDirection: 'row', alignItems: 'center', gap: 4 }, messageActionText: { color: colors.textMuted, fontSize: 9, fontWeight: '700' }, userMessageActionText: { color: colors.white },
  artifacts: { gap: 8, marginTop: 8 }, artifactsTitle: { color: colors.textMuted, fontSize: 10, fontWeight: '900', textTransform: 'uppercase', letterSpacing: .5 }, artifactCard: { overflow: 'hidden', borderWidth: 1, borderColor: colors.border, borderRadius: 13, backgroundColor: colors.background }, artifactPreview: { width: '100%', height: 260, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.white, borderBottomWidth: 1, borderBottomColor: colors.border }, artifactImage: { width: '100%', height: '100%' }, artifactWebView: { width: '100%', height: '100%', backgroundColor: colors.white }, visualizationModalContent: { overflow: 'hidden', borderRadius: 12, backgroundColor: colors.white }, visualizationModalWebView: { flex: 1, backgroundColor: colors.white }, artifactInfo: { flexDirection: 'row', alignItems: 'center', gap: 9, paddingHorizontal: 10, paddingTop: 10 }, artifactIcon: { width: 34, height: 34, borderRadius: 9, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.accentSoft }, artifactTextGroup: { flex: 1, minWidth: 0 }, artifactName: { color: colors.text, fontSize: 12, lineHeight: 16, fontWeight: '800' }, artifactMeta: { color: colors.textMuted, fontSize: 9, marginTop: 2 }, artifactAction: { minHeight: 38, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 6, margin: 9, borderRadius: 10, backgroundColor: colors.surfaceRaised }, artifactActionText: { flexShrink: 1, color: colors.accent, fontSize: 11, fontWeight: '800' },
  fileChanges: { gap: 6, marginTop: 9, padding: 9, borderRadius: 11, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.background }, fileChangesTitle: { color: colors.textMuted, fontSize: 10, fontWeight: '900', textTransform: 'uppercase', letterSpacing: .5 }, fileChange: { minHeight: 32, flexDirection: 'row', alignItems: 'center', gap: 7, paddingHorizontal: 8, borderRadius: 8, backgroundColor: colors.surfaceRaised }, fileChangePath: { flex: 1, minWidth: 0, color: colors.text, fontSize: 11, fontWeight: '700' }, fileChangeStatus: { flexShrink: 0, fontSize: 10, fontWeight: '900' },
  typingDots: { alignSelf: 'flex-start', flexDirection: 'row', alignItems: 'center', gap: 5, marginHorizontal: 12, marginVertical: 8, paddingHorizontal: 14, paddingVertical: 11, borderRadius: 16, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surface }, typingDot: { width: 7, height: 7, borderRadius: 99, backgroundColor: colors.textMuted }, toolRule: { color: colors.textMuted, fontSize: 12, lineHeight: 18, marginBottom: 7 },
  approvalCard: { borderTopWidth: 1, borderTopColor: '#5C471A', backgroundColor: colors.surfaceRaised, padding: 12, gap: 9 }, approvalHeader: { flexDirection: 'row', alignItems: 'center', gap: 9 }, approvalTitle: { color: colors.text, fontSize: 12, fontWeight: '900' }, approvalRisk: { color: colors.warning, fontSize: 9, marginTop: 2 }, approvalDescription: { color: colors.text, fontSize: 12, lineHeight: 17 }, approvalCommand: { color: colors.textMuted, fontFamily: Platform.select({ ios: 'Menlo', default: 'monospace' }), fontSize: 9, lineHeight: 13, padding: 8, borderRadius: 8, backgroundColor: colors.background }, approvalActions: { flexDirection: 'row', flexWrap: 'wrap', gap: 7 }, approvalButton: { minHeight: 35, minWidth: '46%', flexGrow: 1, flexShrink: 1, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 9, borderRadius: 9, backgroundColor: colors.surfaceRaised, borderWidth: 1, borderColor: colors.border }, denyButton: { borderColor: '#713343', backgroundColor: colors.surfaceRaised }, allowButton: { borderColor: colors.accent, backgroundColor: colors.accentSoft }, denyText: { color: colors.danger, fontSize: 10, fontWeight: '900', textAlign: 'center' }, allowText: { color: colors.accent, fontSize: 10, fontWeight: '900', textAlign: 'center' },
  composer: { borderTopWidth: 1, borderTopColor: colors.border, backgroundColor: colors.surface, paddingHorizontal: 12, paddingTop: 9, paddingBottom: Platform.OS === 'ios' ? 10 : 9 }, attachmentScroller: { height: 38, flexGrow: 0, flexShrink: 0 }, attachments: { height: 38, alignItems: 'flex-start', gap: 7, paddingBottom: 8 }, attachment: { maxWidth: 210, flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 9, paddingVertical: 6, borderRadius: 9, backgroundColor: colors.surfaceRaised }, attachmentName: { maxWidth: 145, color: colors.text, fontSize: 11 },
  queuePanel: { maxHeight: 125, gap: 4, marginBottom: 8, padding: 8, borderRadius: 11, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.background }, queueHeader: { flexDirection: 'row', alignItems: 'center', gap: 6 }, queueTitle: { flex: 1, color: colors.text, fontSize: 10, fontWeight: '900' }, queueClear: { color: colors.accent, fontSize: 9, fontWeight: '800' }, queueItem: { minHeight: 25, flexDirection: 'row', alignItems: 'center', gap: 5 }, queuePrompt: { flex: 1, minWidth: 0, color: colors.textMuted, fontSize: 10 },
  taskActions: { flexDirection: 'row', flexWrap: 'wrap', gap: 7, marginBottom: 7 }, taskAction: { minHeight: 34, maxWidth: '100%', flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 5, paddingHorizontal: 10, borderRadius: 10, backgroundColor: colors.surfaceRaised, borderWidth: 1, borderColor: colors.border }, taskActionText: { flexShrink: 1, color: colors.accent, fontSize: 10, lineHeight: 13, fontWeight: '800', textAlign: 'center' }, composerBanner: { minHeight: 32, flexDirection: 'row', alignItems: 'center', gap: 7, marginBottom: 7, paddingHorizontal: 9, borderRadius: 9, backgroundColor: colors.accentSoft }, composerBannerText: { flex: 1, color: colors.accent, fontSize: 10, fontWeight: '800' },
  promptRow: { flexDirection: 'row', alignItems: 'flex-end', gap: 8 }, plus: { width: 38, height: 38, borderRadius: 12, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.surfaceRaised }, prompt: { flex: 1, minWidth: 0, minHeight: 40, overflow: 'hidden', backgroundColor: colors.surfaceRaised, borderRadius: 13 }, send: { width: 40, height: 40, borderRadius: 13, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.accent }, inlineStop: { backgroundColor: colors.danger }, sendDisabled: { opacity: .42 },
  composerMetaRow: { minHeight: 31, flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: 7, paddingTop: 6 }, modeChip: { minHeight: 27, flexDirection: 'row', alignItems: 'center', gap: 5, paddingHorizontal: 8, borderRadius: 9, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.background }, modeChipText: { color: colors.text, fontSize: 10, fontWeight: '800' }, permChipText: { color: colors.textMuted, fontSize: 9, fontWeight: '700' }, selectedResourcesText: { flexGrow: 1, color: colors.textMuted, fontSize: 9, textAlign: 'right' },
  actionRow: { minHeight: 64, flexDirection: 'row', alignItems: 'center', gap: 12, borderBottomWidth: 1, borderBottomColor: colors.border }, actionIcon: { width: 42, height: 42, borderRadius: 12, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.accentSoft }, actionText: { flex: 1, color: colors.text, fontWeight: '700' },
  selectorRow: { minHeight: 58, flexDirection: 'row', alignItems: 'center', gap: 12, borderBottomWidth: 1, borderBottomColor: colors.border, paddingVertical: 9 }, selectorRowDisabled: { opacity: 0.45 }, selectorName: { color: colors.text, fontSize: 14, fontWeight: '700' }, selectorDesc: { color: colors.textMuted, fontSize: 11, lineHeight: 16, marginTop: 3 }, sectionTitle: { color: colors.textMuted, fontSize: 11, fontWeight: '900', textTransform: 'uppercase', letterSpacing: .8, marginTop: 12, marginBottom: 3 },
  catalogSearch: { minHeight: 42, marginTop: 14, flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 12, borderRadius: 12, borderWidth: 1, borderColor: colors.border, backgroundColor: colors.surfaceRaised }, catalogSearchInput: { flex: 1, minWidth: 0, color: colors.text, fontSize: 14, paddingVertical: 8 }, emptySection: { color: colors.textMuted, fontSize: 12, lineHeight: 18, paddingVertical: 8 },
})
