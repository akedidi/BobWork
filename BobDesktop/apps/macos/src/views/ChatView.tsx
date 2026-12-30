import { BobSessionMetrics, BobSessionClosure, BobCompactionPolicy } from '../components/BobSessionMetrics'
import { PdfViewer } from '../components/PdfViewer/PdfViewer'
// ============================================================
// Bob Work – ChatView
// Conversations réelles : IPC → DB → streaming Tauri events
// ============================================================

import { useState, useRef, useEffect, useLayoutEffect, useCallback, useMemo, type ComponentPropsWithoutRef, type DragEvent, type MutableRefObject } from 'react'
import { useParams, useLocation, useNavigate } from 'react-router-dom'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { convertFileSrc } from '@tauri-apps/api/core'
import { stat } from '@tauri-apps/plugin-fs'
import {
  Bot, Check, CircleAlert, Copy, Database, FilePlus2, FilePenLine, FileSearch, RotateCcw,
  FileX2, Globe2, GripVertical, MousePointer2, Pencil, Search, Terminal, Wrench, ChevronRight,
} from 'lucide-react'
import Composer, { type ComposerAgentRuntime } from '../components/Composer/Composer'
import type { ComposerDraftRequest } from '../components/Composer/Composer'
import { ApprovalOverlay } from '../components/Approval/ApprovalOverlay'
import { CodeReviewDialog, RestoreConversationDialog } from '../components/CodeWorkbench/CodeWorkbench'
import WorkspacePanel, { type PanelActivity, type PanelResource, type PreviewRequest } from '../components/WorkspacePanel/WorkspacePanel'
import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { taskApprovalSnapshot } from '../components/Composer/ComposerPermissionsMenu'
import { taskPermissionIdsForMode } from '../lib/taskPermissions'
import {
  sendMessage, stopTask, setBobSessionMode, answerBobAcpInput, getRestoreTargets,
  getConversation, getMessages, createConversation, updateConversation, getTaskDetail, cancelTask, getTasks, getPlugin,
  getPlugins, getSkills, getCapabilityPacks,
  rewindConversationFromMessage,
  registerExternalArtifact,
  getCodeGraphSuggestion, installExternalRuntime,
  prepareFilePreview,
} from '../lib/ipc'
import { LoadErrorBanner } from '../components/LoadErrorBanner'
import type { BobSlashCommand, ConversationChoice, ConversationInteraction, FileChange, MessageAttachment, MessageSource, TaskDetail, ToolUse } from '@bob-work/shared-types'
import { acpCommandsFromPayload } from '../lib/bobAcp'
import { getActiveLocale, localeToBcp47, useI18n, useT } from '../i18n'
import { translate } from '../i18n/translate'
import { errorMessage } from '../lib/errorMessage'
import { formatMessageTimestamp, normalizeAssistantMarkdown, sessionExecutionStatus } from '@bob-work/chat-display'
export { normalizeAssistantMarkdown } from '@bob-work/chat-display'
import { isActiveTaskState, latestActiveTaskForConversation } from '../lib/activeTasks'
import { useAppStore, useConversationStore } from '../stores/appStore'
import { useConversationUpdated, useConversationMessagesChanged, useTaskUpdated, useBobSessionDone } from '../hooks/useTauriEvents'
import { extractLocalFilePaths, fileNameFromPath, linkifyLocalFilePaths, normalizeLocalFilePathKey, preferAbsoluteLocalPath, resolveDurableLocalPath } from '../lib/localFilePaths'
import { PluginIcon, iconForFileName } from '../components/PluginIcon'
import { PromptRichContent, type PromptCapabilityDescriptor, type PromptCapabilityKind } from '../components/PromptCapabilityToken'
import { ChromeSnapshotCard } from '../components/ChromeSnapshot/ChromeSnapshotCard'
import { INLINE_IMAGE_EXT, INLINE_VISUALIZATION_EXT } from "../constants/fileTypes"
import { extractChromeSnapshot, upsertChromeSnapshot, type ChromeSnapshot } from '../lib/chromeSnapshot'
import { useAppDialog } from '../components/AppDialog'
import { SubagentStatusPanel, taggedSubagentReasoningId } from '../components/SubagentStatus/SubagentStatusPanel'
import { FittedHtmlFrame } from '../components/FittedHtmlFrame'
import { ConversationMapCard } from '../components/Map/ConversationMapCard'
import { McpAppCard, mcpAppsFromActivities, withPersistedMcpApps } from '../components/McpApps/McpAppCard'
import { mapSpecsFromActivities } from '../lib/mapSpec'
import { ExecutionPlanCard } from '../components/ExecutionPlan/ExecutionPlanCard'
import { executionPlanFromActivities, type ExecutionPlan } from '../lib/executionPlan'
import bobAvatarIcon from '../assets/bob-avatar.png'
import { collapseAssistantRetries, mergeVisibleMessages, messagesAfterSendFailure, retainTransientSendErrors, sanitizeAssistantContent } from '../lib/chatUtils'
import {
  isGenericFinishedTitleRaw,
  localizeActivityTitle,
} from '../lib/activityLabels'


function sourcesFromLocalPaths(content: string): MessageSource[] {
  return extractLocalFilePaths(content).map(path => ({
    id: path,
    title: fileNameFromPath(path),
    path,
  }))
}

export function resolveDisplayedExecutionPlan(
  running: boolean,
  activityPlan: ExecutionPlan | null,
  conversationPlan: ExecutionPlan | null,
  messagePlan: ExecutionPlan | null,
): { plan: ExecutionPlan | null; live: boolean } {
  if (running && activityPlan) return { plan: activityPlan, live: true }
  // Once the run is over, a persisted terminal snapshot is newer than the
  // task event list, whose last todo_write may still say in_progress.
  return {
    plan: conversationPlan ?? messagePlan ?? activityPlan,
    live: false,
  }
}

/** Paths cited in a user prompt are instructions, not created files. */
function sourcesInferredFromMessage(role: string, content: string): MessageSource[] {
  return role === 'assistant' ? sourcesFromLocalPaths(content) : []
}

/**
 * `bob-session-done` is authoritative for files created in the session
 * workspace. Unlike paths printed by the model, these have already been
 * resolved, checked and made durable by the backend.
 */
function sourcesFromDeliverablePaths(paths: string[] | undefined): MessageSource[] {
  return (paths ?? [])
    .filter((path): path is string => typeof path === 'string' && path.startsWith('/'))
    .map(path => ({ id: path, title: fileNameFromPath(path), path }))
}

/** Replace only links whose filename matches a persisted session deliverable. */
function resolveDeliverableLinks(markdown: string, sources: MessageSource[], homeDir = ''): string {
  if (!markdown || !sources.length) return markdown
  const byName = new Map(
    sources
      .filter((source): source is MessageSource & { path: string } => !!source.path)
      .map(source => [fileNameFromPath(source.path).toLowerCase(), source.path]),
  )
  const byKey = new Map(
    sources
      .filter((source): source is MessageSource & { path: string } => !!source.path)
      .map(source => [normalizeLocalFilePathKey(source.path), source.path]),
  )
  return markdown.replace(/\[([^\]]+)\]\(([^)]+)\)/g, (whole, label: string, rawTarget: string) => {
    const target = rawTarget.trim().replace(/^<|>$/g, '')
    const durable = homeDir ? resolveDurableLocalPath(target, homeDir) : target
    const key = normalizeLocalFilePathKey(durable)
    const fromSource = byKey.get(key)
    if (fromSource) {
      const name = label.includes('/') || label.includes('~') ? fileNameFromPath(fromSource) : label
      return `[${name}](${/\s/.test(fromSource) ? `<${fromSource}>` : fromSource})`
    }
    if (/^(?:[a-z]+:|\/|~\/)/i.test(target)) {
      if (durable !== target && durable.startsWith('/')) {
        const name = label.includes('/') || label.includes('~') ? fileNameFromPath(durable) : label
        return `[${name}](${/\s/.test(durable) ? `<${durable}>` : durable})`
      }
      return whole
    }
    const resolved = byName.get(fileNameFromPath(target).toLowerCase())
    if (!resolved) return whole
    return `[${label}](${/\s/.test(resolved) ? `<${resolved}>` : resolved})`
  })
}

function mergeMessageSources(...groups: (MessageSource[] | undefined)[]): MessageSource[] {
  const byKey = new Map<string, MessageSource>()
  for (const group of groups) {
    for (const item of group ?? []) {
      const target = item.path || item.url || item.id
      if (!target) continue
      const key = item.url && !item.path
        ? `web:${item.url}`
        : `file:${normalizeLocalFilePathKey(item.path || target)}`
      const existing = byKey.get(key)
      if (!existing) {
        byKey.set(key, item)
        continue
      }
      if (item.path && existing.path) {
        const preferred = preferAbsoluteLocalPath(existing.path, item.path)
        if (preferred !== existing.path) {
          byKey.set(key, { ...item, path: preferred, title: item.title || existing.title })
        }
      }
    }
  }
  return Array.from(byKey.values())
}

async function registerMessageArtifacts(
  messages: Awaited<ReturnType<typeof getMessages>>,
  conversationId: string,
): Promise<void> {
  const registrations: Promise<unknown>[] = []
  for (const message of messages) {
    if (message.author === 'user') continue
    const paths = new Set([
      ...extractLocalFilePaths(message.content),
      ...(message.sources ?? []).map(source => source.path).filter((path): path is string => !!path),
    ])
    for (const path of paths) registrations.push(registerExternalArtifact(path, conversationId))
  }
  await Promise.allSettled(registrations)
}

function renderableImageSource(source: string): string {
  if (!source) return ''
  if (/^(?:https?:|data:|blob:|asset:)/i.test(source)) return source
  let localPath = source
  if (/^file:\/\//i.test(source)) {
    try { localPath = decodeURIComponent(new URL(source).pathname) } catch { localPath = source.replace(/^file:\/\//i, '') }
  }
  if (!localPath.startsWith('/')) return source
  // Markdown parsers preserve percent-encoding in absolute paths. Tauri's
  // asset protocol expects the real filesystem path (not `%20` segments).
  try { localPath = decodeURIComponent(localPath) } catch { /* keep malformed input unchanged */ }
  try { return convertFileSrc(localPath) } catch { return source }
}

function ResilientImage({ source, alt, className }: { source: string; alt: string; className?: string }) {
  const t = useT()
  const [failed, setFailed] = useState(false)
  useEffect(() => setFailed(false), [source])
  if (failed || !source) {
    return <span className={`${className ? `${className}-fallback ` : ''}image-preview-fallback`}>{t('chat.imagePreviewUnavailable')}</span>
  }
  return <img className={className} src={renderableImageSource(source)} alt={alt} loading="lazy" onError={() => setFailed(true)} />
}

function applyActiveTaskForConversation(
  conversationId: string,
  allTasks: Awaited<ReturnType<typeof getTasks>>,
  refs: {
    runningRef: MutableRefObject<boolean>
    activeSessionRef: MutableRefObject<{ conversationId: string; sessionId: string | null } | null>
  },
  setters: {
    setTaskId: (id: string | null) => void
    setTaskDetail: (detail: TaskDetail | null) => void
    setIsRunning: (running: boolean) => void
    setSessionId: (id: string | null) => void
  },
) {
  const activeTask = latestActiveTaskForConversation(allTasks, conversationId)
  if (activeTask) {
    setters.setTaskId(activeTask.id)
    getTaskDetail(activeTask.id).then(setters.setTaskDetail).catch(() => {})
    if (activeTask.bobProcessId && isActiveTaskState(activeTask.state)) {
      refs.runningRef.current = true
      setters.setIsRunning(true)
      setters.setSessionId(activeTask.bobProcessId)
      refs.activeSessionRef.current = { conversationId, sessionId: activeTask.bobProcessId }
      return
    }
  }
  setters.setTaskId(null)
  setters.setTaskDetail(null)
  refs.runningRef.current = false
  setters.setIsRunning(false)
  setters.setSessionId(null)
  refs.activeSessionRef.current = null
}

// ── Types ─────────────────────────────────────────────────────

interface Msg {
  id: string
  role: 'user' | 'assistant'
  content: string
  ts: string
  state: 'sent' | 'streaming' | 'done' | 'error'
  /** Fatal/session error shown separately — not painted over the assistant reply. */
  error?: string
  persisted?: boolean
  attachments?: MessageAttachment[]
  sources?: MessageSource[]
  snapshots?: ChromeSnapshot[]
  fileChanges?: FileChange[]
  /** Explicit Bob Shell actions associated with this assistant turn. */
  activities?: BobActivityEvent[]
  /** Local display scope used while a new conversation has no persisted id yet. */
  conversationId?: string
}

interface BobTokenEvent {
  sessionId: string
  conversationId: string
  chunk: string
  isFinal: boolean
  eventType: 'text' | 'token' | 'tool_use' | 'step' | 'thought' | 'error'
  taskId?: string
}

interface BobSessionDoneEvent {
  sessionId: string
  conversationId: string
  success: boolean
  fullOutput: string
  error?: string
  taskId?: string
  runId?: string
  shellTaskId?: string
  deliverablePaths?: string[]
  fileChanges?: FileChange[]
  workspacePath?: string
  cancelled?: boolean
  awaitingPermission?: boolean
  agentProvider?: 'bob' | 'ica' | string
}

interface BobActivityEvent {
  sessionId: string
  conversationId: string
  taskId?: string
  eventType: string
  title?: string
  content?: string
  toolName?: string
  payload: Record<string, unknown>
  receivedAt?: string
}

function activitiesFromToolsUsed(toolsUsed: ToolUse[] | undefined): BobActivityEvent[] {
  return (toolsUsed ?? []).flatMap(tool => {
    const eventType = tool.eventType
    if (!eventType) {
      // Keep compatibility with any older, conventional ToolUse entries.
      if (!tool.name) return []
      return [{
        sessionId: '',
        conversationId: '',
        eventType: 'tool_finished',
        title: tool.name,
        content: tool.output,
        toolName: tool.name,
        payload: tool.input ?? {},
        receivedAt: tool.timestamp,
      }]
    }
    return [{
      sessionId: '',
      conversationId: '',
      eventType,
      title: tool.title,
      content: tool.content,
      toolName: tool.toolName,
      payload: tool.payload ?? {},
      receivedAt: tool.createdAt ?? tool.timestamp,
    }]
  })
}

interface QueuedPrompt {
  id: string
  text: string
  mode: string
  attachmentPaths: string[]
  projectId?: string
  resumeTaskId?: string
  queuedAt: string
  agentProvider?: 'bob' | 'ica'
  icaEndpointKind?: 'ica' | 'ollama' | 'custom'
  icaModel?: string
  icaReasoningEffort?: string
}

function recordValue(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null
}

function mightNeedCodeGraph(message: string): boolean {
  const normalized = message.toLocaleLowerCase()
  return [
    'codegraph', 'code graph', 'graphe de code', 'semantic search', 'recherche sémantique',
    'callers', 'callees', 'appelants', 'appelé par', 'qui appelle', 'impact analysis',
    "analyse d'impact", 'analyse d’impact', 'find usages', 'trouver les usages',
    'dépendances du code', 'dependances du code', 'architecture du code', 'architecture de la base',
  ].some(needle => normalized.includes(needle))
}

/** Normalize Bob Shell 1/2 follow-up payloads into one native chat card. */
export function interactionFromActivity(event: BobActivityEvent): ConversationInteraction | null {
  if (event.eventType !== 'user_input_required') return null
  const envelope = recordValue(event.payload)
  const parameters = recordValue(envelope?.parameters)
    ?? recordValue(envelope?.input)
    ?? recordValue(envelope?.payload)
    ?? envelope
  const firstQuestion = Array.isArray(parameters?.questions)
    ? recordValue(parameters.questions[0])
    : parameters
  const question = String(firstQuestion?.question ?? firstQuestion?.prompt ?? firstQuestion?.message ?? '').trim()
  const rawOptions = Array.isArray(firstQuestion?.options)
    ? firstQuestion.options
    : Array.isArray(firstQuestion?.choices)
      ? firstQuestion.choices
      : Array.isArray(firstQuestion?.follow_up)
        ? firstQuestion.follow_up
        : []
  const choices = rawOptions.map((raw, index): ConversationChoice | null => {
    if (typeof raw === 'string') {
      return { id: `choice-${index}`, label: raw, value: raw }
    }
    const option = recordValue(raw)
    if (!option) return null
    const label = String(option.label ?? option.title ?? option.text ?? option.answer ?? option.value ?? '').trim()
    if (!label) return null
    return {
      id: String(option.id ?? `choice-${index}`),
      label,
      description: typeof option.description === 'string' ? option.description : undefined,
      value: String(option.value ?? option.prompt ?? option.answer ?? label),
    }
  }).filter((choice): choice is ConversationChoice => choice !== null)
  // Bob may ask a genuinely open-ended question with no suggested options.
  // The interaction card will still expose its free-text “Other” answer.
  if (!question) return null
  return {
    id: String(envelope?.id ?? `${event.sessionId}-${Date.now()}`),
    kind: 'question',
    title: String(firstQuestion?.header ?? event.title ?? 'Bob a besoin de votre choix'),
    question,
    detail: typeof firstQuestion?.description === 'string' ? firstQuestion.description : undefined,
    choices,
  }
}

export function conversationTitleForMode(mode: string): string {
  if (mode === 'skill_builder') return translate(getActiveLocale(), 'chat.createSkill')
  if (mode === 'plugin_builder') return translate(getActiveLocale(), 'chat.createPlugin')
  return ''
}

export function isPlaceholderConversationTitle(title: string): boolean {
  return [
    '',
    'Nouvelle conversation',
    'Nouveau chat',
    'New conversation',
    'Nueva conversación',
  ].includes(title.trim())
}

// ── Component ─────────────────────────────────────────────────

export default function ChatView({
  conversationId,
  moves = false,
  composerHint = null,
}: {
  conversationId?: string
  moves?: boolean
  /** When set (unique key), prefill the composer — used by Bot hub actions. */
  composerHint?: { key: string; text: string } | null
} = {}) {
  const t = useT()
  const dialog = useAppDialog()
  const { id: routeConversationId } = useParams<{ id?: string }>()
  const id = conversationId ?? routeConversationId
  const location = useLocation()
  const navigate = useNavigate()

  const [convId, setConvId] = useState<string | null>(id ?? null)
  const [convTitle, setConvTitle] = useState('Nouvelle conversation')
  const [editingTitle, setEditingTitle] = useState(false)
  const [titleDraft, setTitleDraft] = useState('')
  const titleInputRef = useRef<HTMLInputElement>(null)
  const editingTitleRef = useRef(false)
  const [conversationPinned, setConversationPinned] = useState(false)
  const [conversationProjectId, setConversationProjectId] = useState<string | undefined>(undefined)
  const setConversationStoreMsgs = useConversationStore(s => s.setMessages)
  const msgs = useConversationStore(s => convId ? (s.messages[convId] || []) : [])
  const setMsgs = useCallback((updater: Msg[] | ((prev: Msg[]) => Msg[])) => {
    if (convId) setConversationStoreMsgs(convId, updater)
  }, [convId, setConversationStoreMsgs])
  const awaitingPermissionRef = useRef(false)
  const [isRunning, setIsRunning] = useState(false)
  const [sessionId, setSessionId] = useState<string | null>(null)
  const [taskId, setTaskId] = useState<string | null>(null)
  const [taskDetail, setTaskDetail] = useState<TaskDetail | null>(null)
  const [panelOpen, setPanelOpen] = useState(false)
  const [panelUsed, setPanelUsed] = useState(false)
  const [panelSection, setPanelSection] = useState<'activity' | 'files'>('activity')
  const [sectionRequest, setSectionRequest] = useState<{ id: number; tab: 'activity' | 'files' }>()
  useEffect(() => { if (panelOpen) setPanelUsed(true) }, [panelOpen])
  const showPanelSection = (tab: 'activity' | 'files') => { setPanelSection(tab); setSectionRequest({ id: Date.now(), tab }); setPanelOpen(true) }
  const [previewRequest, setPreviewRequest] = useState<PreviewRequest | null>(null)
  const [activities, setActivities] = useState<BobActivityEvent[]>([])
  const [conversationPlanActivities, setConversationPlanActivities] = useState<BobActivityEvent[]>([])
  const [thinkingText, setThinkingText] = useState('')
  const [promptQueue, setPromptQueue] = useState<QueuedPrompt[]>([])
  const [editingQueuedId, setEditingQueuedId] = useState<string | null>(null)
  const [composerDraftRequest, setComposerDraftRequest] = useState<ComposerDraftRequest | null>(null)
  const [optimisticUserTurns, setOptimisticUserTurns] = useState<Msg[]>([])
  const [loadingHistory, setLoadingHistory] = useState(!!id)
  const [loadError, setLoadError] = useState<unknown>(null)
  const [editingMessageId, setEditingMessageId] = useState<string | null>(null)
  const [bobMode, setBobMode] = useState('agent')
  const [acpCommands, setAcpCommands] = useState<BobSlashCommand[] | undefined>()
  const [acpActive, setAcpActive] = useState(false)
  const [reviewOpen, setReviewOpen] = useState(false)
  const [restoreMessageId, setRestoreMessageId] = useState<string | null>(null)
  const [restoreTargets, setRestoreTargets] = useState<string[]>([])
  const [restoreNotice, setRestoreNotice] = useState('')
  const [interaction, setInteraction] = useState<ConversationInteraction | null>(null)
  const [interactionBusy, setInteractionBusy] = useState(false)
  const [homeDir, setHomeDir] = useState('')
  const [messageCapabilities, setMessageCapabilities] = useState<PromptCapabilityDescriptor[]>([])

  useEffect(() => {
    setReviewOpen(false); setRestoreMessageId(null); setRestoreNotice(''); setRestoreTargets([])
  }, [convId])
  useEffect(() => {
    let disposed = false
    if (isRunning) { setRestoreNotice(''); return }
    void (async () => {
      try { const targets = convId && !convId.startsWith('ephemeral-') ? await getRestoreTargets(convId) : []; if (!disposed) setRestoreTargets(targets) }
      catch { if (!disposed) setRestoreTargets([]) }
    })()
    return () => { disposed = true }
  }, [convId, isRunning, msgs.length])

  useEffect(() => {
    if (!composerHint?.key) return
    setComposerDraftRequest({ key: composerHint.key, text: composerHint.text })
  }, [composerHint?.key, composerHint?.text])

  useEffect(() => {
    let cancelled = false
    void Promise.all([
      getPlugins().catch(() => []),
      getSkills().catch(() => []),
      getCapabilityPacks().catch(() => []),
    ]).then(([plugins, skills, packs]) => {
      if (cancelled) return
      const descriptors: PromptCapabilityDescriptor[] = []
      for (const plugin of plugins) {
        descriptors.push({ kind: 'plugin', id: plugin.id, label: plugin.name })
      }
      for (const skill of skills) {
        descriptors.push({ kind: 'skill', id: skill.slug, label: skill.name, icon: skill.icon })
        // Capability-pack skills are projected on disk with `--` in their
        // slug, while persisted prompt mentions use the canonical `pack/id`
        // form. Keep both aliases so legacy messages recover the right token
        // boundary instead of swallowing the plain text that follows it.
        if (skill.slug.includes('--')) {
          descriptors.push({
            kind: 'skill',
            id: skill.slug.split('--').join('/'),
            label: skill.name,
            icon: skill.icon,
          })
        }
      }
      const supportedKinds = new Set<PromptCapabilityKind>(['skill', 'agent', 'team', 'workflow', 'integration', 'mcp'])
      for (const pack of packs) {
        for (const component of pack.components) {
          if (!supportedKinds.has(component.kind as PromptCapabilityKind)) continue
          descriptors.push({
            kind: component.kind as PromptCapabilityKind,
            id: component.id,
            label: component.name,
            detail: component.description,
          })
        }
      }
      setMessageCapabilities(descriptors)
    })
    return () => { cancelled = true }
  }, [])

  useEffect(() => {
    let cancelled = false
    void import('@tauri-apps/api/path')
      .then(api => api.homeDir())
      .then(path => {
        if (!cancelled) setHomeDir(path)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [])

  const bottomRef = useRef<HTMLDivElement>(null)
  const messageScrollRef = useRef<HTMLDivElement>(null)
  const autoScrollEnabledRef = useRef(true)
  const unlistenRef = useRef<UnlistenFn[]>([])
  const runningRef = useRef(false)
  const queueRef = useRef<QueuedPrompt[]>([])
  const editingQueuedIdRef = useRef<string | null>(null)
  editingQueuedIdRef.current = editingQueuedId
  const activeSessionRef = useRef<{ conversationId: string; sessionId: string | null } | null>(null)
  const completedSessionsRef = useRef(new Set<string>())
  const pendingInteractionPromptRef = useRef<QueuedPrompt | null>(null)
  const activitiesRef = useRef<BobActivityEvent[]>([])

  const clearConversationActivities = useCallback((conversationId: string | null | undefined) => {
    if (!conversationId) return
    setActivities(current => {
      const next = current.filter(activity => activity.conversationId !== conversationId)
      activitiesRef.current = next
      return next
    })
  }, [])

  const displayConversationScope = id ?? convId ?? '__new_conversation__'
  const preserveProactiveReplies = moves || displayConversationScope.startsWith('moves-chat-')
  const visibleOptimisticTurns = useMemo(() => optimisticUserTurns.filter(message =>
    message.conversationId === displayConversationScope
    || (!id && message.conversationId === '__new_conversation__')
  ), [displayConversationScope, id, optimisticUserTurns])
  const visibleMsgs = useMemo(
    () => mergeVisibleMessages(msgs, visibleOptimisticTurns),
    [msgs, visibleOptimisticTurns],
  )
  const renderedMsgs = useMemo(
    () => collapseAssistantRetries(visibleMsgs, isRunning, preserveProactiveReplies),
    [isRunning, visibleMsgs, preserveProactiveReplies],
  )

  useEffect(() => {
    setInteraction(null)
    setInteractionBusy(false)
    pendingInteractionPromptRef.current = null
  }, [displayConversationScope])

  // send_message acknowledges the request before the conversation history is
  // necessarily readable. Keep the local turn until an independently loaded,
  // persisted copy is present; otherwise a route/task hydration can expose an
  // empty history for a frame (or for the whole run) and hide the user's text.
  useEffect(() => {
    if (!msgs.some(message => message.role === 'user' && message.persisted)) return
    setOptimisticUserTurns(current => current.filter(optimistic => !msgs.some(message => {
      if (message.role !== 'user' || !message.persisted) return false
      if (message.id === optimistic.id) return true
      if (message.content !== optimistic.content) return false
      const messageTime = Date.parse(message.ts)
      const optimisticTime = Date.parse(optimistic.ts)
      return Number.isFinite(messageTime)
        && Number.isFinite(optimisticTime)
        && Math.abs(messageTime - optimisticTime) < 2_000
    })))
  }, [msgs])

  const replaceQueue = useCallback((next: QueuedPrompt[]) => {
    queueRef.current = next
    setPromptQueue(next)
  }, [])

  // Keep following the response while the reader remains at the bottom.
  // Assigning scrollTop synchronously avoids competing smooth-scroll
  // animations when the final answer, activities and previews settle.
  useLayoutEffect(() => {
    if (!autoScrollEnabledRef.current) return
    const container = messageScrollRef.current
    if (!container) return
    container.scrollTop = container.scrollHeight
  }, [visibleMsgs, thinkingText, isRunning])

  useEffect(() => {
    autoScrollEnabledRef.current = true
    bottomRef.current?.scrollIntoView({ behavior: 'auto', block: 'end' })
  }, [id])

  const handleMessageScroll = useCallback(() => {
    const container = messageScrollRef.current
    if (!container) return
    const distanceFromBottom = container.scrollHeight - container.scrollTop - container.clientHeight
    autoScrollEnabledRef.current = distanceFromBottom <= 80
  }, [])

  // ── Load existing conversation ───────────────────────────────
  useEffect(() => {
    let disposed = false
    if (!id) {
      setConvId(null)
      setConvTitle('Nouvelle conversation')
      setEditingTitle(false)
      editingTitleRef.current = false
      setConversationPinned(false)
      setConversationProjectId(routeState?.projectId)
      setConversationPlanActivities([])
      setThinkingText('')
      setTaskId(null)
      setTaskDetail(null)
      setSessionId(null)
      setBobMode('agent')
    setAcpCommands(undefined)
    setAcpActive(false)
      runningRef.current = false
      activeSessionRef.current = null
      setIsRunning(false)
      setLoadingHistory(false)
      setLoadError(null)
      return
    }
    const ownsInFlightPromptAtNavigation = runningRef.current
      && activeSessionRef.current?.conversationId === id
    setConvId(id)
    setEditingTitle(false)
    editingTitleRef.current = false
    // Clear route-owned settings before the asynchronous load so a fast
    // interaction can never reuse the previous conversation's mode/project.
    setConversationProjectId(routeState?.projectId)
    setBobMode('agent')
    setAcpCommands(undefined)
    setAcpActive(false)
    // Live activity is kept per conversation. The visible list is scoped below,
    // so switching routes cannot flash another conversation's tools and returning
    // to an active Agno run restores the actions that were already displayed.
    setConversationPlanActivities([])
    useAppStore.getState().markConversationRead(id)
    setConversationPinned(false)
    setLoadingHistory(true)
    setLoadError(null)

    // Conversation + messages are the route's core payload. Tasks and artifact
    // registration are auxiliary: a transient failure there must not make the
    // selected conversation disappear during startup.
    Promise.all([getConversation(id), getMessages(id)])
      .then(async ([conv, messages]) => {
        if (disposed) return
        if (!conv) throw new Error('Conversation introuvable.')
        if (conv) {
          setConvTitle(conv.title)
          setConversationPinned(conv.pinned)
          setConversationProjectId(conv.projectId ?? routeState?.projectId)
          setBobMode(conv.bobMode ?? 'agent')
          setConversationPlanActivities(activitiesFromToolsUsed(conv.planActivities))
        }
        const ownsInFlightPrompt = runningRef.current
          && activeSessionRef.current?.conversationId === id
        setConversationStoreMsgs(id, prev => {
          const loaded = messages.map(m => {
            const role = (m.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant'
            return {
              id: m.id,
              role,
              content: m.content,
              ts: m.createdAt,
              state: 'done' as const,
              persisted: true,
              attachments: m.attachments,
              // Keep DB/session sources only. Paths merely printed in prose are
              // inferred at render time and existence-checked before preview.
              sources: m.sources,
              fileChanges: m.fileChanges,
              activities: activitiesFromToolsUsed(m.toolsUsed),
            }
          })
          const optimistic = ownsInFlightPrompt
            ? prev.filter(p => p.state !== 'done' && !loaded.some(l => l.content === p.content))
            : []
          return [...loaded, ...optimistic]
        })

        setLoadingHistory(false)
        void registerMessageArtifacts(messages, id)

        const allTasks = await getTasks().catch(() => [])
        if (disposed) return
        const activeTask = latestActiveTaskForConversation(allTasks, id)
        // A newly-created conversation can finish this load before send_message
        // has created its task. Do not let that short window cancel the local run.
        if (!(ownsInFlightPrompt && !activeTask)) {
          applyActiveTaskForConversation(
            id,
            allTasks,
            { runningRef, activeSessionRef },
            { setTaskId, setTaskDetail, setIsRunning, setSessionId },
          )
        }
      })
      .catch(error => {
        if (!disposed) setLoadError(error)
      })
      .finally(() => { if (!disposed) setLoadingHistory(false) })
    return () => { disposed = true }
  }, [id])

  useEffect(() => {
    if (!convId) return
    let disposed = false
    let unlisten: (() => void) | null = null
    listen<string>('conversation-updated', event => {
      if (event.payload !== convId) return
      getConversation(convId).then(conversation => {
        if (!disposed && conversation && !editingTitleRef.current) {
          setConvTitle(conversation.title)
          setConversationPlanActivities(activitiesFromToolsUsed(conversation.planActivities))
          setLoadError(null)
        }
      }).catch(error => {
        if (!disposed) setLoadError(error)
      })
    }).then(fn => {
      if (disposed) fn(); else unlisten = fn
    })
    return () => { disposed = true; unlisten?.() }
  }, [convId])

  useEffect(() => {
    if (!convId) return
    let disposed = false
    let unlisten: (() => void) | null = null
    listen<string>('conversation-plan-updated', event => {
      if (event.payload !== convId) return
      getConversation(convId).then(conversation => {
        if (!disposed && conversation) {
          setConversationPlanActivities(activitiesFromToolsUsed(conversation.planActivities))
        }
      }).catch(() => {})
    }).then(fn => {
      if (disposed) fn(); else unlisten = fn
    })
    return () => { disposed = true; unlisten?.() }
  }, [convId])

  useEffect(() => {
    if (!convId || convId.startsWith('ephemeral-')) return
    let disposed = false
    let unlisten: (() => void) | null = null
    listen<string>('conversation-messages-changed', event => {
      if (event.payload !== convId || editingMessageId) return
      getMessages(convId).then(async messages => {
        if (disposed || runningRef.current) return
        await registerMessageArtifacts(messages, convId)
        if (disposed || runningRef.current) return
        setConversationStoreMsgs(convId, messages.map(m => {
          const role = (m.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant'
          return {
            id: m.id,
            role,
            content: m.content,
            ts: m.createdAt,
            state: 'done' as const,
            persisted: true,
            attachments: m.attachments,
            sources: m.sources,
            fileChanges: m.fileChanges,
            activities: activitiesFromToolsUsed(m.toolsUsed),
          }
        }))
        clearConversationActivities(convId)
        setTaskDetail(null)
        setTaskId(null)
      }).catch(error => {
        if (!disposed) setLoadError(error)
      })
    }).then(fn => {
      if (disposed) fn(); else unlisten = fn
    })
    return () => { disposed = true; unlisten?.() }
  }, [clearConversationActivities, convId, editingMessageId])

  // ── Handle initial prompt from HomeView ──────────────────────
  const routeState = location.state as { initialPrompt?: string; mode?: string; attachmentPaths?: string[]; projectId?: string; resumeTaskId?: string; focusComposer?: boolean; agentProvider?: 'bob' | 'ica'; icaEndpointKind?: 'ica' | 'ollama' | 'custom'; icaModel?: string; icaReasoningEffort?: 'low' | 'medium' | 'high' } | null
  const initialPrompt = routeState?.initialPrompt
  const initialMode = routeState?.mode ?? 'agent'
  const initialHandledKey = useRef<string | null>(null)

  useEffect(() => {
    if (initialMode === 'plugin_builder' || initialMode === 'skill_builder') {
      if (!useAppStore.getState().builderSession) {
        useAppStore.getState().setBuilderSession({ kind: initialMode, brief: initialPrompt ?? '', guided: false })
      }
    }
    if (initialPrompt && initialHandledKey.current !== location.key) {
      initialHandledKey.current = location.key
      handleSend(
        initialPrompt,
        initialMode,
        routeState?.attachmentPaths ?? [],
        routeState?.projectId,
        routeState?.agentProvider
          ? { agentProvider: routeState.agentProvider, icaEndpointKind: routeState.icaEndpointKind, icaModel: routeState.icaModel, icaReasoningEffort: routeState.icaReasoningEffort }
          : undefined,
        routeState?.resumeTaskId,
      )
    }
  }, [initialPrompt, location.key])

  const builderSession = useAppStore(s => s.builderSession)
  const pendingApprovals = useAppStore(s => s.pendingApprovals)
  const tasks = useAppStore(s => s.tasks)
  const conversationApproval = pendingApprovals.find(approval => {
    if (approval.decision !== 'pending') return false
    if (taskId && approval.taskId === taskId) return true
    if (!convId) return false
    return tasks.some(task => task.id === approval.taskId && task.conversationId === convId)
  })
  const routeBuilderMode = routeState?.mode === 'plugin_builder' || routeState?.mode === 'skill_builder'
    ? routeState.mode
    : null
  const conversationBuilderMode = bobMode === 'plugin_builder' || bobMode === 'skill_builder'
    ? bobMode
    : null
  const builderMode = builderSession?.kind ?? routeBuilderMode ?? conversationBuilderMode

  useEffect(() => {
    const builderTitle = conversationTitleForMode(builderMode ?? '')
    if (!builderTitle || !convId || convId.startsWith('ephemeral-') || !isPlaceholderConversationTitle(convTitle)) return
    setConvTitle(builderTitle)
    // Also repairs conversations created before builder titles were persisted.
    // updateConversation emits conversation-updated, refreshing the sidebar.
    void updateConversation(convId, { title: builderTitle }).catch(() => {
      setConvTitle(current => current === builderTitle ? 'Nouvelle conversation' : current)
    })
  }, [builderMode, convId, convTitle])

  useEffect(() => {
    if (builderMode !== 'plugin_builder') return
    let disposed = false
    let unlisten: (() => void) | null = null
    listen<string>('plugin-updated', event => {
      if (disposed || !event.payload) return
      useAppStore.getState().clearBuilderSession()
      navigate('/plugins', { state: { selectPluginId: event.payload } })
    }).then(fn => { unlisten = fn })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [builderMode, navigate])

  // ── Subscribe to Tauri Bob events ────────────────────────────
  const subscribeToSession = useCallback(async (conversationId: string) => {
    awaitingPermissionRef.current = false

    const matchesActiveSession = (payload: { sessionId: string; conversationId: string }) => {
      if (payload.conversationId !== conversationId) return false
      // Token/activity delivery can lag behind session completion, especially
      // through Agno and OpenAI-compatible routers. Never let a late event
      // resurrect a completed run or steal ownership from the next queued run.
      if (completedSessionsRef.current.has(payload.sessionId)) return false
      const active = activeSessionRef.current
      if (!active || active.conversationId !== conversationId) {
        awaitingPermissionRef.current = false
        activeSessionRef.current = { conversationId, sessionId: payload.sessionId }
        runningRef.current = true
        setIsRunning(true)
        setSessionId(payload.sessionId)
        return true
      }
      if (payload.sessionId === active.sessionId) return true
      if (!active.sessionId) {
        // Permission approval starts a fresh backend session after the blocked
        // one was cancelled. Adopt that explicit continuation once.
        awaitingPermissionRef.current = false
        activeSessionRef.current = { conversationId, sessionId: payload.sessionId }
        runningRef.current = true
        setIsRunning(true)
        setSessionId(payload.sessionId)
        return true
      }
      // A different non-empty session is still authoritative. Follow-up runs
      // are adopted after cancellation clears its id to an empty string.
      return false
    }

    // bob-token: streaming chunk
    const unToken = await listen<BobTokenEvent>('bob-token', event => {
      if (!matchesActiveSession(event.payload)) return

      if (event.payload.eventType === 'thought' && event.payload.chunk) {
        setThinkingText(current => appendThinkingText(current, event.payload.chunk))
        return
      }

      // Keep protocol/stderr errors out of the reply body — shown as a footer on done.
      if (event.payload.eventType === 'error') {
        const errorText = event.payload.chunk?.trim()
        if (!errorText) return
        setConversationStoreMsgs(conversationId, prev => {
          const streaming = prev.find(m => m.state === 'streaming')
          if (streaming) {
            return prev.map(m =>
              m.state === 'streaming' ? { ...m, error: errorText } : m
            )
          }
          return [...prev, {
            id: `streaming-${event.payload.sessionId}`,
            role: 'assistant' as const,
            content: '',
            ts: new Date().toISOString(),
            state: 'streaming' as const,
            error: errorText,
          }]
        })
        return
      }

      // Activities have their own Reflection/panel rendering. Never duplicate
      // them into the assistant answer body.
      if (!['text', 'token'].includes(event.payload.eventType)) return

      setConversationStoreMsgs(conversationId, prev => {
        const streaming = prev.find(m => m.state === 'streaming')
        if (streaming) {
          return prev.map(m =>
            m.state === 'streaming'
              ? { ...m, content: m.content + event.payload.chunk }
              : m
          )
        }
        // First chunk: create the streaming message
        return [...prev, {
          id: `streaming-${event.payload.sessionId}`,
          role: 'assistant',
          content: event.payload.chunk,
          ts: new Date().toISOString(),
          state: 'streaming',
        }]
      })
    })

    const unActivity = await listen<BobActivityEvent>('bob-activity', event => {
      if (!matchesActiveSession(event.payload)) return
      if (event.payload.eventType === 'transport_ready') setAcpActive(true)
      if (event.payload.eventType === 'available_commands_update') {
        const catalog = acpCommandsFromPayload(event.payload.payload)
        if (catalog !== null) setAcpCommands(catalog)
      }
      if (event.payload.eventType === 'current_mode_update' && event.payload.payload?.changed === true) {
        const next = event.payload.payload.currentModeId
        if (typeof next === 'string') setBobMode(next)
      }
      const requestedInteraction = interactionFromActivity(event.payload)
      if (requestedInteraction) setInteraction(requestedInteraction)
      setActivities(current => {
        const next = [...current, {
          ...event.payload,
          receivedAt: new Date().toISOString(),
        }]
        activitiesRef.current = next
        return next
      })
      if (event.payload.eventType === 'session_started' || event.payload.eventType === 'session_resumed') awaitingPermissionRef.current = false
      const { eventType, content } = event.payload
      if (eventType === 'analysis' && content) {
        if (!taggedSubagentReasoningId(event.payload.payload)) {
          setThinkingText(current => appendThinkingText(current, content))
        }
      }
      const snapshot = extractChromeSnapshot(event.payload)
      if (snapshot) {
        setConversationStoreMsgs(conversationId, prev => prev.map(message =>
          message.state === 'streaming'
            ? { ...message, snapshots: upsertChromeSnapshot(message.snapshots ?? [], snapshot) }
            : message,
        ))
      }
      // Sub-agent activity is displayed inline above the composer. The right
      // preview panel remains user-controlled for web pages and files.
    })

    // bob-session-done: finalise + persist
    const unDone = await listen<BobSessionDoneEvent>('bob-session-done', async event => {
      if (event.payload.conversationId !== conversationId) return
      const active = activeSessionRef.current
      if (active?.sessionId && event.payload.sessionId !== active.sessionId) return
      setAcpActive(false)
      awaitingPermissionRef.current = sessionExecutionStatus(event.payload) === 'awaiting_approval'
      if (['cancelled', 'awaiting_approval'].includes(sessionExecutionStatus(event.payload))) {
        if (active?.sessionId === event.payload.sessionId) {
          activeSessionRef.current = { conversationId, sessionId: '' }
          // Stop the spinner while an approval card is waiting. A follow-up
          // « Autoriser une fois » run will set running again via bob-token.
          runningRef.current = false
          setIsRunning(false)
          setSessionId(null)
          setThinkingText('')
        }
        return
      }

      const { success, fullOutput, error } = event.payload
      const persistedDetail = event.payload.taskId ? await getTaskDetail(event.payload.taskId).catch(() => null) : null
      const persistedAppActivities: BobActivityEvent[] = (persistedDetail?.events ?? []).map(activity => ({
        sessionId: event.payload.sessionId,
        conversationId,
        taskId: activity.taskId,
        eventType: activity.eventType,
        title: activity.title,
        content: activity.content,
        toolName: activity.toolName,
        payload: activity.payload,
        receivedAt: activity.createdAt,
      }))
      const completedActivities = withPersistedMcpApps(activitiesRef.current.filter(activity => (
        activity.conversationId === event.payload.conversationId
        && (!activity.sessionId || activity.sessionId === event.payload.sessionId)
      )), persistedAppActivities)
      // Older Bob Shell builds do not always emit their final `run_finished`
      // event. Preserve the successful session result with the assistant turn
      // so the last plan snapshot is finalized now and after history reload.
      if (
        success
        && !event.payload.cancelled
        && !completedActivities.some(activity => activity.eventType === 'user_input_required')
        && !completedActivities.some(activity => (
          activity.eventType === 'run_finished' || activity.eventType === 'session_completed'
        ))
      ) {
        completedActivities.push({
          sessionId: event.payload.sessionId,
          conversationId: event.payload.conversationId,
          taskId: event.payload.taskId,
          eventType: 'session_completed',
          title: t('chat.activity.taskFinished'),
          payload: { status: 'success' },
          receivedAt: new Date().toISOString(),
        })
      }
      completedSessionsRef.current.add(event.payload.sessionId)
      // Bound the late-event tombstones for long-lived conversations.
      if (completedSessionsRef.current.size > 64) {
        const oldest = completedSessionsRef.current.values().next().value
        if (oldest) completedSessionsRef.current.delete(oldest)
      }
      activeSessionRef.current = null
      // User is watching this conversation: clear the sidebar pastille.
      useAppStore.getState().markConversationRead(conversationId)

      // Only backend-verified deliverables become trusted message sources.
      // Paths merely printed by the model are still used to rewrite markdown
      // links, but MessageResources existence-checks them before preview.
      const durableSources = sourcesFromDeliverablePaths(event.payload.deliverablePaths)
      const citedSources = sourcesFromLocalPaths(fullOutput || '')
      const linkSources = mergeMessageSources(durableSources, citedSources)
      await Promise.allSettled(durableSources
        .map(source => source.path)
        .filter((path): path is string => !!path)
        .map(path => registerExternalArtifact(path, event.payload.conversationId)))

      // Finalize the streaming message or create it if it didn't exist (fast execution)
      setConversationStoreMsgs(conversationId, prev => {
        const finalizeAssistant = (contentRaw: string, priorError?: string, priorSources?: MessageSource[]): Pick<Msg, 'content' | 'error' | 'state' | 'sources'> => {
          const content = resolveDeliverableLinks(contentRaw.trim(), linkSources)
          const errorText = success ? undefined : (error || priorError)
          const errorOnly = !success && !!content && (
            /^(error|erreur)\b/i.test(content)
            || (!!errorText && content === errorText.trim())
          )
          const sources = mergeMessageSources(priorSources, durableSources)
          if (errorOnly) {
            return { content, error: undefined, state: 'error', sources }
          }
          return {
            content: content || errorText || t('chat.noResponse'),
            error: content && errorText ? errorText : undefined,
            state: success || content ? 'done' : 'error',
            sources,
          }
        }

        const hasStreaming = prev.some(m => m.state === 'streaming')
        if (hasStreaming) {
          return prev.map(m => {
            if (m.state !== 'streaming') return m
            return {
              ...m,
              id: `done-${Date.now()}`,
              ...finalizeAssistant(fullOutput || m.content, m.error, m.sources),
              snapshots: m.snapshots,
              fileChanges: event.payload.fileChanges ?? m.fileChanges,
              activities: completedActivities,
            }
          })
        }
        return [...prev, {
          id: `done-${Date.now()}`,
          role: 'assistant',
          ...finalizeAssistant(fullOutput, undefined, undefined),
          ts: new Date().toISOString(),
          fileChanges: event.payload.fileChanges,
          activities: completedActivities,
        }]
      })

      setIsRunning(false)
      runningRef.current = false
      setSessionId(null)
      setThinkingText('')
      clearConversationActivities(conversationId)

      const completedTaskId = event.payload.taskId
      if (completedTaskId) {
        getTaskDetail(completedTaskId).then(detail => setTaskDetail(detail)).catch(() => {})
      }

      // Persist assistant message to DB
      // The Rust side already saves it via bob-session-done handler — no duplicate needed
    })

    // Clean up any listeners that were active previously or created by a concurrent
    // execution of subscribeToSession before we swap to the new ones.
    unlistenRef.current.forEach(fn => fn())
    unlistenRef.current = [unToken, unActivity, unDone]
  }, [clearConversationActivities, setConversationStoreMsgs, t])

  useEffect(() => {
    if (!convId) return
    void subscribeToSession(convId)
    return () => {
      unlistenRef.current.forEach(fn => fn())
      unlistenRef.current = []
    }
  }, [convId, subscribeToSession])

  useEffect(() => {
    if (!convId || convId.startsWith('ephemeral-')) return
    let disposed = false
    let unlisten: (() => void) | null = null
    listen<string>('task-updated', event => {
      getTasks()
        .then(async allTasks => {
          if (disposed) return
          const activeTask = latestActiveTaskForConversation(allTasks, convId)
          if (activeTask?.bobProcessId && isActiveTaskState(activeTask.state)) {
            runningRef.current = true
            setIsRunning(true)
            setSessionId(activeTask.bobProcessId)
            activeSessionRef.current = { conversationId: convId, sessionId: activeTask.bobProcessId }
            setTaskId(activeTask.id)
            return
          }
          if (!runningRef.current) return
          // During send_message startup, task-updated can beat the command
          // result (and a concurrent getTasks snapshot can still be stale).
          // Absence is not a terminal state: only the known task, observed in
          // a terminal state, may tear down the optimistic conversation UI.
          if (!taskId || event.payload !== taskId) return
          const updatedTask = allTasks.find(task => task.id === taskId)
          if (!updatedTask || isActiveTaskState(updatedTask.state)) return
          // Rehydrate before releasing the queue. Releasing first lets the next
          // prompt start while this fallback replaces the message store, which
          // can visually erase that queued prompt.
          const messages = await getMessages(convId).catch(() => null)
          if (disposed || !messages) return
          setConversationStoreMsgs(convId, messages.map(message => {
            const role = (message.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant'
            return {
              id: message.id,
              role,
              content: message.content,
              ts: message.createdAt,
              state: 'done' as const,
              persisted: true,
              attachments: message.attachments,
              sources: message.sources,
              fileChanges: message.fileChanges,
              activities: activitiesFromToolsUsed(message.toolsUsed),
            }
          }))
          const completedSessionId = activeSessionRef.current?.sessionId
          if (completedSessionId) completedSessionsRef.current.add(completedSessionId)
          runningRef.current = false
          setIsRunning(false)
          setSessionId(null)
          activeSessionRef.current = null
          setThinkingText('')
          clearConversationActivities(convId)
        })
        .catch(() => {})
    }).then(fn => {
      if (disposed) fn(); else unlisten = fn
    })
    return () => { disposed = true; unlisten?.() }
  }, [clearConversationActivities, convId, taskId])

  // Feedback loop for a missed Tauri/model terminal event. Persisted task
  // state is the final authority and can settle both the spinner and queue.
  useEffect(() => {
    if (!isRunning || !convId || !taskId || convId.startsWith('ephemeral-')) return
    let disposed = false
    let reconciling = false
    const reconcile = async () => {
      if (disposed || reconciling || !runningRef.current) return
      reconciling = true
      try {
        const tasks = await getTasks()
        const task = tasks.find(candidate => candidate.id === taskId)
        if (!task || isActiveTaskState(task.state)) return
        const messages = await getMessages(convId)
        if (disposed || activeSessionRef.current?.conversationId !== convId) return
        setConversationStoreMsgs(convId, messages.map(message => ({
          id: message.id,
          role: (message.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant',
          content: message.content,
          ts: message.createdAt,
          state: 'done' as const,
          persisted: true,
          attachments: message.attachments,
          sources: message.sources,
          fileChanges: message.fileChanges,
          activities: activitiesFromToolsUsed(message.toolsUsed),
        })))
        const completedSessionId = activeSessionRef.current?.sessionId
        if (completedSessionId) completedSessionsRef.current.add(completedSessionId)
        activeSessionRef.current = null
        runningRef.current = false
        setIsRunning(false)
        setSessionId(null)
        setThinkingText('')
        clearConversationActivities(convId)
      } catch {
        // A transient read failure is retried on the next interval.
      } finally {
        reconciling = false
      }
    }
    const timer = window.setInterval(() => { void reconcile() }, 2_500)
    return () => {
      disposed = true
      window.clearInterval(timer)
    }
  }, [clearConversationActivities, convId, isRunning, setConversationStoreMsgs, taskId])

  const openPreview = useCallback((target: string, title?: string, kind?: 'file' | 'web') => {
    if (/^\/chat\/[A-Za-z0-9-]+$/.test(target)) { navigate(target); return }
    const durable = kind === 'web' || !homeDir
      ? target
      : (resolveDurableLocalPath(target, homeDir) || target)
    setPreviewRequest({ id: `${Date.now()}-${Math.random()}`, target: durable, title, kind })
    setPanelOpen(true)
  }, [homeDir])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.metaKey && event.shiftKey && event.key.toLowerCase() === 'b') {
        event.preventDefault()
        openPreview('about:blank', 'Nouvel onglet', 'web')
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [openPreview])

  // Cleanup on unmount
  useEffect(() => {
    return () => {
      unlistenRef.current.forEach(fn => fn())
    }
  }, [])

  // ── Send message / prompt queue ──────────────────────────────
  const executePrompt = useCallback(async (prompt: QueuedPrompt) => {
    if (runningRef.current) {
      replaceQueue([...queueRef.current, prompt])
      return
    }

    autoScrollEnabledRef.current = true
    runningRef.current = true
    setIsRunning(true)
    setThinkingText(t('chat.analyzingRequest'))
    const { text, mode, attachmentPaths, projectId, resumeTaskId, agentProvider, icaEndpointKind, icaModel, icaReasoningEffort } = prompt

    // Render the user's intent immediately. Conversation creation can involve
    // the local database/keychain and must not leave a clicked suggestion or
    // builder action looking as if nothing happened.
    const userMsg: Msg = {
      id: `user-${prompt.id}`,
      role: 'user',
      content: text,
      ts: new Date().toISOString(),
      state: 'sent',
      persisted: false,
      conversationId: convId ?? id ?? '__new_conversation__',
      attachments: attachmentPaths.map((path, index) => ({ id: `attachment-${index}`, name: path.split('/').pop() || path, size: 0, type: 'file', path })),
    }
    setOptimisticUserTurns(current => mergeVisibleMessages(current, [userMsg]))
    clearConversationActivities(convId ?? id ?? '__new_conversation__')
    setTaskDetail(null)

    // Ensure we have a conversation
    let cid = convId
    if (!cid) {
      try {
        const conv = await createConversation({
          // Builder conversations already have a meaningful, stable context.
          // Persist it immediately instead of relying on a second silent Bob
          // request that may be slow or fail and leave "Nouvelle conversation".
          title: isPlaceholderConversationTitle(convTitle)
            ? (conversationTitleForMode(builderMode ?? mode) || convTitle)
            : convTitle,
          conversationType: mode === 'agent' || mode === 'plan' || mode === 'orchestrator' ? 'work' : 'chat',
          businessMode: mode,
          bobMode: mode,
          projectId,
        })
        cid = conv.id
        userMsg.conversationId = cid
        setOptimisticUserTurns(current => current.map(message => message.id === userMsg.id ? { ...message, conversationId: cid! } : message))
        setConvId(cid)
        setConvTitle(conv.title)
        setConversationPinned(conv.pinned)
        setConversationProjectId(conv.projectId ?? projectId)
      } catch (error) {
        const errorText = errorMessage(error)
        setConversationStoreMsgs(displayConversationScope, prev => [...prev, userMsg, {
          id: `err-${Date.now()}`,
          role: 'assistant',
          content: `Erreur : ${errorText}`,
          ts: new Date().toISOString(),
          state: 'error',
        }])
        setOptimisticUserTurns(current => current.filter(message => message.id !== userMsg.id))
        activeSessionRef.current = null
        runningRef.current = false
        setIsRunning(false)
        setThinkingText('')
        return
      }
    }

    // Claim the new route before its asynchronous history request resolves.
    // Otherwise that initial empty result can arrive after the optimistic first
    // prompt and erase it from the view while the backend is starting the task.
    activeSessionRef.current = { conversationId: cid, sessionId: null }
    setConversationStoreMsgs(cid, prev => mergeVisibleMessages(prev, [userMsg]))

    if (!moves && !cid.startsWith('ephemeral-') && id !== cid) {
      // Update URL without re-mounting. The optimistic prompt is already stored
      // under the definitive conversation id before the history load begins.
      navigate(`/chat/${cid}`, { replace: true, state: null })
    }

    const mentionedPluginIds = Array.from(text.matchAll(/@plugin:([A-Za-z0-9-]+)/g), match => match[1])
    const approvedPluginIds: string[] = []
    for (const pluginId of mentionedPluginIds) {
      try {
        const plugin = await getPlugin(pluginId)
        const manifest = plugin?.manifest as unknown as { builtin?: boolean; specializedMode?: unknown; permissions?: { type?: string; description?: string }[]; runtime?: { python?: string; cli?: boolean } } | undefined
        const guarded = manifest?.permissions?.filter(permission => ['command.execute', 'file.delete', 'network.request', 'mcp.connect'].includes(permission.type ?? '')) ?? []
        // Packaged Work modes (Brief Mission IBM, CTO Invest…) ship with specializedMode
        // even when manifest.builtin is false — treat them as trusted local office tools.
        const trustedLocalOffice = Boolean(manifest?.specializedMode)
        if (plugin && guarded.length > 0 && !trustedLocalOffice) {
          const runtime = [manifest?.runtime?.python ? 'Python' : '', manifest?.runtime?.cli ? 'CLI' : ''].filter(Boolean).join(' / ')
          const details = guarded.map(permission => `• ${permission.description || permission.type}`).join('\n')
          const accepted = await dialog.confirm({
            title: t('chat.pluginPermissionTitle'),
            message: t('chat.pluginPermissionMessage', {
              plugin: plugin.name,
              runtime: runtime ? ` (${runtime})` : '',
              details,
            }),
            confirmLabel: t('chat.authorize'),
          })
          if (!accepted) {
            setConversationStoreMsgs(cid, prev => [...prev, {
              id: `permission-${Date.now()}`,
              role: 'assistant',
              content: t('chat.pluginNotAuthorized', { name: plugin.name }),
              ts: new Date().toISOString(),
              state: 'error',
            }])
            setOptimisticUserTurns(current => current.filter(message => message.id !== userMsg.id))
            activeSessionRef.current = null
            runningRef.current = false
            setIsRunning(false)
            return
          }
          approvedPluginIds.push(pluginId)
        }
      } catch { /* the backend performs the authoritative plugin check */ }
    }
    try {
      // Install listeners before invoking the backend. Bob Shell can emit its
      // first JSONL records before the Tauri command returns its session id.
      await subscribeToSession(cid)
      const result = await sendMessage({
        conversationId: cid,
        message: text,
        mode,
        projectId,
        attachmentPaths,
        resumeTaskId,
        approvedPluginIds,
        taskApproval: taskApprovalSnapshot(taskPermissionIdsForMode(mode)),
        agentProvider,
        icaEndpointKind,
        icaModel,
        icaReasoningEffort,
      })

      setConversationStoreMsgs(cid, prev => prev.map(m =>
        // The returned id confirms acceptance, not that a concurrent history
        // read can already observe the row. The history loader marks the
        // authoritative copy as persisted and then retires the local outbox.
        m.id === userMsg.id ? { ...m, id: result.userMessageId || m.id } : m
      ))

      setTaskId(result.taskId)
      if (completedSessionsRef.current.has(result.sessionId)) {
        setSessionId(null)
      } else {
        activeSessionRef.current = { conversationId: cid, sessionId: result.sessionId }
        setSessionId(result.sessionId)
      }

    } catch (err) {
      activeSessionRef.current = null
      unlistenRef.current.forEach(fn => fn())
      unlistenRef.current = []
      const errorText = errorMessage(err)
      setConversationStoreMsgs(cid, prev => messagesAfterSendFailure(
        prev,
        userMsg,
        `Erreur : ${errorText}`,
        `err-${Date.now()}`,
        new Date().toISOString(),
      ))
      setOptimisticUserTurns(current => current.filter(message => message.id !== userMsg.id))
      if (!cid.startsWith('ephemeral-')) {
        void getMessages(cid).then(messages => {
          const loaded = messages.map(m => ({
            id: m.id,
            role: (m.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant',
            content: m.content,
            ts: m.createdAt,
            state: 'done' as const,
            persisted: true,
            attachments: m.attachments,
          }))
          setConversationStoreMsgs(cid, current => retainTransientSendErrors(loaded, current))
        }).catch(() => undefined)
      }
      runningRef.current = false
      setIsRunning(false)
      setThinkingText('')
    }
  }, [builderMode, clearConversationActivities, convId, displayConversationScope, id, navigate, replaceQueue, setConversationStoreMsgs, subscribeToSession, t])

  const handleSend = useCallback((text: string, mode: string, attachmentPaths: string[] = [], projectId?: string, runtime?: ComposerAgentRuntime, resumeTaskId?: string) => {
    if (!text.trim()) return

    if (editingQueuedId) {
      const editingId = editingQueuedId
      const current = [...queueRef.current]
      const index = current.findIndex(item => item.id === editingId)
      if (index >= 0) {
        const builderKind = useAppStore.getState().builderSession?.kind
        const resolvedMode = builderKind === 'plugin_builder' || builderKind === 'skill_builder' || mode === 'plugin_builder' || mode === 'skill_builder'
          ? 'agent'
          : (builderKind ?? mode)
        current[index] = {
          ...current[index],
          text: text.trim(),
          mode: resolvedMode,
          attachmentPaths: [...attachmentPaths],
          projectId,
          resumeTaskId: resumeTaskId ?? current[index].resumeTaskId,
          agentProvider: runtime?.agentProvider ?? current[index].agentProvider,
          icaEndpointKind: runtime?.icaEndpointKind ?? current[index].icaEndpointKind,
          icaModel: runtime?.icaModel ?? current[index].icaModel,
          icaReasoningEffort: runtime?.icaReasoningEffort ?? current[index].icaReasoningEffort,
        }
        replaceQueue(current)
      }
      setEditingQueuedId(null)
      setComposerDraftRequest(null)
      return
    }

    const builderKind = useAppStore.getState().builderSession?.kind
    const resolvedMode = builderKind === 'plugin_builder' || builderKind === 'skill_builder' || mode === 'plugin_builder' || mode === 'skill_builder'
      ? 'agent'
      : (builderKind ?? mode)
    const prompt: QueuedPrompt = {
      id: `queued-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
      text: text.trim(),
      mode: resolvedMode,
      attachmentPaths: [...attachmentPaths],
      projectId,
      resumeTaskId,
      queuedAt: new Date().toISOString(),
      agentProvider: runtime?.agentProvider,
      icaEndpointKind: runtime?.icaEndpointKind,
      icaModel: runtime?.icaModel,
      icaReasoningEffort: runtime?.icaReasoningEffort,
    }

    // If completion and the next dispatch happen in the same render frame,
    // preserve FIFO by joining the existing queue instead of jumping ahead.
    if (runningRef.current || queueRef.current.length > 0) {
      replaceQueue([...queueRef.current, prompt])
      return
    }
    const suggestionDisabled = projectId
      ? window.localStorage.getItem(`bobwork.codegraph.dismissed.${projectId}`) === '1'
      : false
    if (projectId && mightNeedCodeGraph(prompt.text) && !suggestionDisabled) {
      void getCodeGraphSuggestion(prompt.text, projectId)
        .then(suggestion => {
          if (!suggestion) {
            void executePrompt(prompt)
            return
          }
          const pendingUserMessage: Msg = {
            id: `user-${prompt.id}`,
            role: 'user',
            content: prompt.text,
            ts: new Date().toISOString(),
            state: 'sent',
            persisted: false,
            conversationId: convId ?? id ?? '__new_conversation__',
            attachments: prompt.attachmentPaths.map((path, index) => ({
              id: `attachment-${index}`,
              name: path.split('/').pop() || path,
              size: 0,
              type: 'file',
              path,
            })),
          }
          setOptimisticUserTurns(current => mergeVisibleMessages(current, [pendingUserMessage]))
          pendingInteractionPromptRef.current = prompt
          setInteraction(suggestion)
        })
        .catch(() => { void executePrompt(prompt) })
      return
    }
    void executePrompt(prompt)
  }, [convId, editingQueuedId, executePrompt, id, replaceQueue])

  useEffect(() => {
    if (isRunning || runningRef.current || awaitingPermissionRef.current || promptQueue.length === 0) return
    const [next, ...remaining] = queueRef.current
    if (!next) return
    if (editingQueuedIdRef.current === next.id) {
      setEditingQueuedId(null)
      setComposerDraftRequest(null)
    }
    replaceQueue(remaining)
    void executePrompt(next)
  }, [executePrompt, isRunning, promptQueue, replaceQueue])

  const removeQueuedPrompt = useCallback((queuedId: string) => {
    if (editingQueuedId === queuedId) {
      setEditingQueuedId(null)
      setComposerDraftRequest(null)
    }
    replaceQueue(queueRef.current.filter(item => item.id !== queuedId))
  }, [editingQueuedId, replaceQueue])

  const moveQueuedPrompt = useCallback((queuedId: string, direction: -1 | 1) => {
    const current = [...queueRef.current]
    const index = current.findIndex(item => item.id === queuedId)
    const target = index + direction
    if (index < 0 || target < 0 || target >= current.length) return
    ;[current[index], current[target]] = [current[target], current[index]]
    replaceQueue(current)
  }, [replaceQueue])

  const reorderQueuedPrompt = useCallback((sourceId: string, targetId: string, placement: 'before' | 'after') => {
    if (sourceId === targetId) return
    const current = [...queueRef.current]
    const sourceIndex = current.findIndex(item => item.id === sourceId)
    if (sourceIndex < 0) return
    const [moved] = current.splice(sourceIndex, 1)
    const targetIndex = current.findIndex(item => item.id === targetId)
    if (targetIndex < 0) return
    current.splice(targetIndex + (placement === 'after' ? 1 : 0), 0, moved)
    replaceQueue(current)
  }, [replaceQueue])

  const beginEditQueuedPrompt = useCallback((queuedId: string) => {
    const item = queueRef.current.find(entry => entry.id === queuedId)
    if (!item) return
    setEditingQueuedId(item.id)
    setBobMode(item.mode)
    if (item.projectId !== undefined) setConversationProjectId(item.projectId)
    setComposerDraftRequest({
      key: `queue-edit-${item.id}-${Date.now()}`,
      text: item.text,
      mode: item.mode,
      attachmentPaths: item.attachmentPaths,
      projectId: item.projectId,
    })
  }, [])

  const clearPromptQueue = useCallback(() => {
    setEditingQueuedId(null)
    setComposerDraftRequest(null)
    replaceQueue([])
  }, [replaceQueue])

  // ── Stop ─────────────────────────────────────────────────────
  const handleStop = useCallback(async () => {
    const currentTaskId = taskId
    if (currentTaskId) {
      const { tasks, setTasks } = useAppStore.getState()
      setTasks(tasks.map(task => (
        task.id === currentTaskId && isActiveTaskState(task.state)
          ? { ...task, state: 'cancelled' as const }
          : task
      )))
    }
    try {
      if (sessionId) await stopTask(sessionId)
      if (currentTaskId) await cancelTask(currentTaskId)
    } catch { /* ignore */ }
    runningRef.current = false
    setIsRunning(false)
    setSessionId(null)
    setThinkingText('')
    clearConversationActivities(convId)
    if (currentTaskId) setTaskId(null)
    setMsgs(prev =>
      prev.map(m => m.state === 'streaming' ? { ...m, state: 'done' } : m)
    )
  }, [clearConversationActivities, convId, sessionId, taskId])

  const handleInteractionChoice = useCallback(async (choice: ConversationChoice) => {
    if (!interaction || interactionBusy) return
    setInteractionBusy(true)
    try {
      const pending = pendingInteractionPromptRef.current
      if (interaction.kind === 'runtime_suggestion' && pending) {
        let promptToExecute = pending
        if (choice.action === 'install_runtime') {
          if (!interaction.runtimeId) throw new Error('Runtime manquant dans la suggestion.')
          await installExternalRuntime(interaction.runtimeId, true)
        } else if (choice.action === 'dismiss_project' && interaction.projectId) {
          window.localStorage.setItem(`bobwork.codegraph.dismissed.${interaction.projectId}`, '1')
          promptToExecute = { ...pending, text: `${pending.text}\n\n${choice.value}` }
        } else {
          // The preflight card is local UI state. Carry the explicit choice in
          // the request so Bob does not immediately propose CodeGraph again.
          promptToExecute = { ...pending, text: `${pending.text}\n\n${choice.value}` }
        }
        pendingInteractionPromptRef.current = null
        setInteraction(null)
        await executePrompt(promptToExecute)
        return
      }

      if (interaction.id.startsWith('acp_input_') && activeSessionRef.current?.sessionId) {
        await answerBobAcpInput(activeSessionRef.current.sessionId, interaction.id, choice.value)
        setInteraction(null)
        return
      }
      const resumeTaskId = taskId ?? undefined
      if (runningRef.current) await handleStop()
      setInteraction(null)
      await executePrompt({
        id: `interaction-${Date.now()}`,
        text: choice.value,
        mode: bobMode,
        attachmentPaths: [],
        resumeTaskId,
        queuedAt: new Date().toISOString(),
      })
    } catch (error) {
      setLoadError(error)
    } finally {
      setInteractionBusy(false)
    }
  }, [bobMode, executePrompt, handleStop, interaction, interactionBusy, taskId])

  const handleEditMessage = useCallback(async (msg: Msg, newContent: string) => {
    const trimmed = newContent.trim()
    if (!trimmed || !convId || convId.startsWith('ephemeral-')) return
    if (trimmed === msg.content.trim()) {
      setEditingMessageId(null)
      return
    }
    if (!msg.persisted) {
      setMsgs(prev => [...prev, {
        id: `edit-err-${Date.now()}`,
        role: 'assistant',
        content: t('chat.messageNotSaved'),
        ts: new Date().toISOString(),
        state: 'error',
      }])
      setEditingMessageId(null)
      return
    }

    const index = msgs.findIndex(item => item.id === msg.id)
    if (index < 0) return

    const messagesAfter = msgs.length - index - 1
    if (messagesAfter > 0) {
      const accepted = await dialog.confirm({
        message:
        messagesAfter === 1
          ? t('chat.editDeleteOne')
          : t('chat.editDeleteMany', { count: messagesAfter }),
        confirmLabel: t('chat.editAndRestart'),
        destructive: true,
      })
      if (!accepted) return
    }

    setEditingMessageId(null)
    setEditingQueuedId(null)
    setComposerDraftRequest(null)
    replaceQueue([])

    if (runningRef.current) {
      await handleStop()
      if (taskId) {
        try { await cancelTask(taskId) } catch { /* ignore */ }
      }
    }

    activeSessionRef.current = null
    setSessionId(null)
    setTaskId(null)
    setTaskDetail(null)
    completedSessionsRef.current.clear()

    try {
      const rewind = await rewindConversationFromMessage(convId, msg.id)
      if (rewind.titleReset) {
        setConvTitle('Nouvelle conversation')
      }
      setMsgs(prev => prev.slice(0, index))
      clearConversationActivities(convId)
      setThinkingText('')

      const attachmentPaths = (msg.attachments ?? [])
        .map(item => item.path)
        .filter((path): path is string => !!path)

      await executePrompt({
        id: `queued-edit-${Date.now()}`,
        text: trimmed,
        mode: bobMode,
        attachmentPaths,
        queuedAt: new Date().toISOString(),
      })
    } catch (err) {
      setMsgs(prev => [...prev, {
        id: `edit-err-${Date.now()}`,
        role: 'assistant',
        content: t('chat.editMessageFailed', { error: errorMessage(err) }),
        ts: new Date().toISOString(),
        state: 'error',
      }])
    }
  }, [bobMode, clearConversationActivities, convId, executePrompt, handleStop, msgs, replaceQueue, taskId])

  const handleTogglePin = async () => {
    if (!convId || convId.startsWith('ephemeral-')) return
    const next = !conversationPinned
    setConversationPinned(next)
    try {
      await updateConversation(convId, { pinned: next })
    } catch {
      setConversationPinned(!next)
    }
  }

  const startTitleEdit = () => {
    setTitleDraft(convTitle)
    editingTitleRef.current = true
    setEditingTitle(true)
  }

  const cancelTitleEdit = () => {
    editingTitleRef.current = false
    setEditingTitle(false)
  }

  const submitTitleEdit = async () => {
    if (!editingTitleRef.current) return
    const next = titleDraft.trim()
    editingTitleRef.current = false
    setEditingTitle(false)
    if (!next || next === convTitle) return
    const previous = convTitle
    setConvTitle(next)
    if (!convId || convId.startsWith('ephemeral-')) return
    try {
      await updateConversation(convId, { title: next })
    } catch {
      setConvTitle(previous)
    }
  }

  useEffect(() => {
    if (!editingTitle) return
    const input = titleInputRef.current
    if (!input) return
    input.focus()
    input.select()
  }, [editingTitle])

  const displayedConversationId = id ?? convId
  const visibleActivities = useMemo(() => {
    if (!displayedConversationId) return []
    const live = activities.filter(event => event.conversationId === displayedConversationId)
    if (taskDetail?.task.conversationId !== displayedConversationId) return live

    // Task events are persisted before their Tauri notification is emitted.
    // Rehydrate them when a running conversation is reopened, then append any
    // newer live notifications without painting the same action twice.
    const persisted: BobActivityEvent[] = taskDetail.events.map(event => ({
      sessionId: event.runId ?? taskDetail.task.bobProcessId ?? '',
      conversationId: displayedConversationId,
      taskId: event.taskId,
      eventType: event.eventType,
      title: event.title,
      content: event.content,
      toolName: event.toolName,
      payload: event.payload,
      receivedAt: event.createdAt,
    }))
    const activityKey = (event: BobActivityEvent) => JSON.stringify([
      event.eventType,
      event.title ?? '',
      event.content ?? '',
      event.toolName ?? '',
      event.payload,
    ])
    const persistedKeys = new Set(persisted.map(activityKey))
    return [...persisted, ...live.filter(event => !persistedKeys.has(activityKey(event)))]
  }, [activities, displayedConversationId, taskDetail])
  const showSubagentStatus = isRunning && !!displayedConversationId
  const liveExecutionPlan = executionPlanFromActivities(visibleActivities, bobMode)
  const persistedConversationPlan = executionPlanFromActivities(conversationPlanActivities, bobMode)
  const persistedMessagePlan = (() => {
    for (let index = visibleMsgs.length - 1; index >= 0; index -= 1) {
      const message = visibleMsgs[index]
      if (message.role !== 'assistant') continue
      const plan = executionPlanFromActivities(message.activities, bobMode)
      if (plan) return plan
    }
    return null
  })()
  // Keep the last plan pinned while a continuation starts. It remains visibly
  // interrupted until Bob Shell publishes the first fresh plan snapshot.
  const resolvedExecutionPlan = resolveDisplayedExecutionPlan(
    isRunning,
    liveExecutionPlan,
    persistedConversationPlan,
    persistedMessagePlan,
  )
  const displayedExecutionPlan = resolvedExecutionPlan.plan
  const executionPlanIsLive = resolvedExecutionPlan.live

  // ── Render ───────────────────────────────────────────────────
  const panelResources = useMemo<PanelResource[]>(() => msgs.flatMap(message => [
    ...(message.attachments ?? []).map(item => ({ id: item.id, name: item.name, pathOrUrl: item.path || item.url, ioType: 'input' })),
    ...(message.sources ?? []).map(item => ({ id: item.id, name: item.title, pathOrUrl: item.path || item.url, ioType: 'source' })),
    ...(message.fileChanges ?? []).map(item => ({ id: item.path, name: fileNameFromPath(item.path), pathOrUrl: item.path, ioType: 'output' })),
  ]), [msgs])
  const historicalActivities = useMemo(() => msgs.flatMap(message => message.activities ?? []) as PanelActivity[], [msgs])
  const lastUserMessage = [...msgs].reverse().find(message => message.role === 'user' && message.persisted)
  return (
    <div className={`chat-workspace${panelOpen ? ' has-panel' : ''}`}>

      {reviewOpen && convId && <CodeReviewDialog conversationId={convId} onClose={() => setReviewOpen(false)} />}
      {restoreMessageId && convId && <RestoreConversationDialog conversationId={convId} messageId={restoreMessageId} onClose={() => setRestoreMessageId(null)} onRestored={result => {
        const index = msgs.findIndex(message => message.id === restoreMessageId)
        if (index >= 0) setMsgs(current => current.slice(0, index))
        setOptimisticUserTurns([]); setRestoreMessageId(null); setRestoreTargets([])
        activeSessionRef.current = null; completedSessionsRef.current.clear(); setSessionId(null); setTaskId(null); setTaskDetail(null)
        replaceQueue([]); setEditingQueuedId(null); setInteraction(null); clearConversationActivities(convId); setConversationPlanActivities([]); setThinkingText('')
        setPanelOpen(false); setPreviewRequest(null); setAcpCommands(undefined)
        setComposerDraftRequest({ key: `restore-${Date.now()}`, text: result.draft, mode: result.mode ?? bobMode, attachmentPaths: result.attachmentPaths })
        setRestoreNotice(result.recoveryDirectory)
        void getConversation(convId).then(conversation => { if (conversation) { setBobMode(conversation.bobMode ?? 'agent'); setConversationPlanActivities(Array.isArray(conversation.planActivities) ? conversation.planActivities as unknown as BobActivityEvent[] : []) } }).catch(() => {})
      }} />}

      {/* Topbar */}
      <div className="topbar titlebar-drag" data-tauri-drag-region>
        {editingTitle ? (
          <input
            ref={titleInputRef}
            className="conversation-title-input titlebar-no-drag"
            value={titleDraft}
            onChange={event => setTitleDraft(event.target.value)}
            onBlur={() => { void submitTitleEdit() }}
            onKeyDown={event => {
              if (event.key === 'Enter') {
                event.preventDefault()
                void submitTitleEdit()
              } else if (event.key === 'Escape') {
                event.preventDefault()
                cancelTitleEdit()
              }
            }}
            aria-label={t('chat.editTitle')}
          />
        ) : (
          <button
            type="button"
            className="conversation-title titlebar-no-drag"
            title={t('nav.renameChat')}
            aria-label={t('chat.editTitle')}
            onClick={startTitleEdit}
          >
            {convTitle}
          </button>
        )}
        <div className="titlebar-no-drag" style={{ marginLeft: 'auto', display: 'flex', gap: 4 }}>
          {convId && !convId.startsWith('ephemeral-') && <>
            <button type="button" className="icon-btn" aria-label={t('codeWorkbench.review')} title={t('codeWorkbench.review')} disabled={isRunning} onClick={() => setReviewOpen(true)}><FileSearch size={16} /></button>
            <button type="button" className="icon-btn" aria-label={t('codeWorkbench.undoLast')} title={lastUserMessage && restoreTargets.includes(lastUserMessage.id) ? t('codeWorkbench.undoLast') : t('codeWorkbench.noCheckpoint')} disabled={isRunning || !lastUserMessage || !restoreTargets.includes(lastUserMessage.id)} onClick={() => lastUserMessage && setRestoreMessageId(lastUserMessage.id)}><RotateCcw size={16} /></button>
          </>}
          {convId && !convId.startsWith('ephemeral-') && (
            <button
              className={`icon-btn ${conversationPinned ? 'active' : ''}`}
              onClick={handleTogglePin}
              title={conversationPinned ? t('nav.unpinConversation') : t('nav.pinConversation')}
              aria-label={conversationPinned ? t('nav.unpinConversation') : t('nav.pinConversation')}
            >
              <PinIcon filled={conversationPinned} />
            </button>
          )}
          <button className="icon-btn" title={t('chat.embeddedBrowser')} onClick={() => openPreview('about:blank', t('chat.newTab'), 'web')}>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a15 15 0 0 1 0 18M12 3a15 15 0 0 0 0 18"/></svg>
          </button>

        </div>
      </div>

      <nav className="chat-workspace-nav" aria-label={t('workspace.navigation')}>
        <button type="button" aria-pressed={!panelOpen} onClick={() => setPanelOpen(false)}>{t('workspace.conversation')}</button>
        <button type="button" aria-pressed={panelOpen && panelSection === 'files'} onClick={() => showPanelSection('files')}>{t('workspace.files')}{panelResources.length ? ` · ${new Set(panelResources.map(item => item.pathOrUrl).filter(Boolean)).size}` : ''}</button>
        <button type="button" aria-pressed={panelOpen && panelSection === 'activity'} onClick={() => showPanelSection('activity')}>{t('workspace.activity')}{isRunning ? ' ●' : ''}</button>
      </nav>
      <div className="chat-workspace-content">
      {(panelUsed || panelOpen) && <div className="chat-panel-slot" hidden={!panelOpen}>
        <WorkspacePanel key={convId ?? 'new'} detail={taskDetail} live={visibleActivities as PanelActivity[]} running={isRunning}
          resources={panelResources} historyActivities={historicalActivities} request={previewRequest} sectionRequest={sectionRequest} onSectionChange={setPanelSection} onClose={() => setPanelOpen(false)} />
      </div>}
      <div className="chat-reading-surface">

      {builderMode && (
        <div
          className="builder-mode-banner"
          style={{
            position: 'sticky',
            top: 0,
            zIndex: 2,
            display: 'flex',
            alignItems: 'center',
            gap: 12,
            flexWrap: 'wrap',
            padding: '10px 16px',
            borderBottom: '1px solid var(--border)',
            background: 'var(--bg-surface)',
          }}
        >
          <div style={{ flex: 1, minWidth: 200 }}>
            <div style={{ fontWeight: 600, fontSize: 13 }}>
              {builderMode === 'plugin_builder' ? t('chat.createPlugin') : t('chat.createSkill')}
            </div>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              {builderMode === 'plugin_builder'
                ? (builderSession?.guided
                  ? t('chat.pluginBuilderReady')
                  : t('chat.pluginBuilderDescribe'))
                : t('chat.skillBuilderDescribe')}
            </div>
          </div>
          <button
            type="button"
            className="secondary-btn"
            onClick={() => {
              useAppStore.getState().clearBuilderSession()
              navigate(builderMode === 'plugin_builder' ? '/plugins' : '/skills')
            }}
          >
            {builderMode === 'plugin_builder' ? 'Terminer' : 'Ouvrir Skills'}
          </button>
        </div>
      )}

      {/* Messages */}
      <div
        ref={messageScrollRef}
        onScroll={handleMessageScroll}
        aria-label="Messages de la conversation"
        style={{ flex: 1, overflowY: 'auto', padding: '8px 0', display: visibleMsgs.length === 0 && !loadError && !loadingHistory ? 'none' : 'block' }}
      >
        {displayedExecutionPlan ? (
          <div className="execution-plan-sticky">
            <ExecutionPlanCard plan={displayedExecutionPlan} live={executionPlanIsLive} />
          </div>
        ) : null}
        {loadError ? (
          <LoadErrorBanner
            error={loadError}
            onRetry={() => {
              if (!id) return
              setLoadingHistory(true)
              setLoadError(null)
              Promise.all([getConversation(id), getMessages(id)])
                .then(async ([conv, messages]) => {
                  if (!conv) throw new Error('Conversation introuvable.')
                  if (conv) {
                    setConvTitle(conv.title)
                    setConversationPinned(conv.pinned)
                    setBobMode(conv.bobMode ?? 'agent')
                    setConversationPlanActivities(activitiesFromToolsUsed(conv.planActivities))
                  }
                  setConversationStoreMsgs(id, messages.map(m => {
                    const role = (m.author === 'user' ? 'user' : 'assistant') as 'user' | 'assistant'
                    return {
                      id: m.id,
                      role,
                      content: m.content,
                      ts: m.createdAt,
                      state: 'done' as const,
                      persisted: true,
                      attachments: m.attachments,
                      sources: m.sources,
                      fileChanges: m.fileChanges,
                      activities: activitiesFromToolsUsed(m.toolsUsed),
                    }
                  }))
                  void registerMessageArtifacts(messages, id)
                  const allTasks = await getTasks().catch(() => [])
                  applyActiveTaskForConversation(
                    id,
                    allTasks,
                    { runningRef, activeSessionRef },
                    { setTaskId, setTaskDetail, setIsRunning, setSessionId },
                  )
                })
                .catch(error => setLoadError(error))
                .finally(() => setLoadingHistory(false))
            }}
            fallback={t('chat.loadFailed')}
          />
        ) : null}
        {loadingHistory && visibleMsgs.length === 0 ? (
          <LoadingMessages />
        ) : (
          <div className="chat-message-column">
            {renderedMsgs.map(msg => (
              <div key={msg.id}>
                {isRunning && msg.state === 'streaming' && thinkingText && (
                  <WorkingIndicator
                    thinking={thinkingText}
                    loading={false}
                    activities={visibleActivities}
                    snapshots={msg.snapshots}
                    onOpenSnapshot={openPreview}
                  />
                )}
                <MessageBubble
                  msg={msg}
                  capabilities={messageCapabilities}
                  homeDir={homeDir}
                  onOpenResource={openPreview}
                  canEdit={
                    msg.role === 'user'
                    && !!msg.persisted
                    && !isRunning
                    && !convId?.startsWith('ephemeral-')
                    && (msg.state === 'done' || msg.state === 'sent')
                  }
                  isEditing={editingMessageId === msg.id}
                  onStartEdit={() => setEditingMessageId(msg.id)}
                  onCancelEdit={() => setEditingMessageId(null)}
                  onSubmitEdit={content => handleEditMessage(msg, content)}
                  canRestore={msg.role === 'user' && !isRunning && restoreTargets.includes(msg.id)}
                  onRestore={() => setRestoreMessageId(msg.id)}
                />
              </div>
            ))}
            {isRunning && !renderedMsgs.some(message => message.state === 'streaming') && (
              <WorkingIndicator
                thinking={thinkingText}
                loading
                activities={visibleActivities}
                snapshots={visibleActivities.reduce<ChromeSnapshot[]>((list, event) => {
                  const snapshot = extractChromeSnapshot(event)
                  return snapshot ? upsertChromeSnapshot(list, snapshot) : list
                }, [])}
                onOpenSnapshot={openPreview}
              />
            )}
            {interaction && (
              <ConversationInteractionCard
                key={interaction.id}
                interaction={interaction}
                busy={interactionBusy}
                onChoose={handleInteractionChoice}
              />
            )}
            <div ref={bottomRef} />
          </div>
        )}
      </div>

      {/* Composer */}
      <div className="composer-wrap" style={{ 
        maxWidth: 800, margin: '0 auto', width: '100%',
        ...(visibleMsgs.length === 0 && !loadingHistory && !loadError ? { flex: 1, display: 'flex', flexDirection: 'column', justifyContent: 'center' } : {})
      }}>
        {visibleMsgs.length === 0 && !loadingHistory && !loadError && <EmptyState builderMode={builderMode} />}
        {promptQueue.length > 0 && (
          <PromptQueuePanel
            items={promptQueue}
            editingId={editingQueuedId}
            onEdit={beginEditQueuedPrompt}
            onRemove={removeQueuedPrompt}
            onMove={moveQueuedPrompt}
            onReorder={reorderQueuedPrompt}
            onClear={clearPromptQueue}
          />
        )}
        {showSubagentStatus && <SubagentStatusPanel events={visibleActivities} />}
        {conversationApproval && (
          <ApprovalOverlay approval={conversationApproval} />
        )}
        {restoreNotice && <p role="status" className="code-workbench-note">{t('codeWorkbench.restoreDone')} <button type="button" className="secondary-btn compact" onClick={() => openPreview(restoreNotice, t('codeWorkbench.viewBackup'), 'file')}>{t('codeWorkbench.viewBackup')}</button></p>}
        <Composer
          placeholder={
            builderMode === 'plugin_builder'
              ? t('chat.pluginBuilderPlaceholder')
              : builderMode === 'skill_builder'
                ? t('chat.skillBuilderPlaceholder')
                : moves ? t('moves.chatPlaceholder') : t('chat.placeholder')
          }
          showModePill={!moves}
          showProjectPill
          initialProjectId={id ? (conversationProjectId ?? routeState?.projectId) : routeState?.projectId}
          initialMode={id ? bobMode : (routeState?.mode ?? bobMode)}
          interactiveCommands={acpCommands}
          onProjectChange={(projectId) => {
            setConversationProjectId(projectId)
            if (convId && !convId.startsWith('ephemeral-')) {
              void updateConversation(convId, { projectId: projectId ?? '' }).catch(() => {})
            }
          }}
          onModeChange={(mode) => {
            if (isRunning && acpActive && sessionId) {
              setBobMode(mode)
              void setBobSessionMode(sessionId, mode).catch(error => {
                setBobMode(bobMode)
                setLoadError(error)
              })
              return
            }
            setBobMode(mode)
            if (convId && !convId.startsWith('ephemeral-')) {
              void updateConversation(convId, { bobMode: mode }).catch(() => {})
            }
          }}
          focusRequestKey={routeState?.focusComposer ? location.key : undefined}
          draftRequest={composerDraftRequest}
          queueEditActive={!!editingQueuedId}
          toolbarEpoch={conversationApproval ? `approval-${conversationApproval.id}` : 'idle'}
          onSend={handleSend}
          onStop={handleStop}
          busy={isRunning}
          queueCount={promptQueue.length}
        />
        <div style={{ textAlign: 'center', marginTop: 6, fontSize: 11, color: 'var(--text-muted)' }}>
          {editingQueuedId
            ? t('chat.enterToUpdateQueue')
            : isRunning
              ? t('chat.enterToQueue')
              : t('chat.enterToSend')} · {t('chat.shiftEnterNewline')}
          {isRunning && (
            <span style={{ marginLeft: 12, color: 'var(--accent)' }}>
              ● {t('chat.activityRunning')}
              {promptQueue.length ? ` · ${t('chat.queueWaiting', { count: promptQueue.length })}` : '…'}
            </span>
          )}
        </div>
      </div>
      </div>
      </div>
    </div>
  )
}

// ── Message Bubble ────────────────────────────────────────────

function MarkdownCodeFrame({ node: _node, ...props }: ComponentPropsWithoutRef<'pre'> & { node?: unknown }) {
  const t = useT()
  const [copied, setCopied] = useState(false)
  const codeRef = useRef<HTMLPreElement>(null)

  const copyCode = async () => {
    const value = codeRef.current?.textContent ?? ''
    await navigator.clipboard.writeText(value)
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1600)
  }

  return (
    <div className="markdown-code-frame">
      <button
        type="button"
        className="markdown-code-copy"
        aria-label={t('chat.copy')}
        title={t('chat.copy')}
        onClick={() => void copyCode()}
      >
        {copied ? <Check size={14} /> : <Copy size={14} />}
      </button>
      <pre ref={codeRef} {...props} />
    </div>
  )
}

function tableToClipboardText(table: HTMLTableElement): string {
  return Array.from(table.querySelectorAll('tr'))
    .map(row => Array.from(row.querySelectorAll('th, td'))
      .map(cell => {
        const text = (cell.textContent ?? '').replace(/\u00a0/g, ' ').trim().replace(/\s+/g, ' ')
        return /[\t\n"]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text
      })
      .join('\t'))
    .join('\n')
}

function MarkdownTableFrame({ node: _node, ...props }: ComponentPropsWithoutRef<'table'> & { node?: unknown }) {
  const t = useT()
  const [copied, setCopied] = useState(false)
  const tableRef = useRef<HTMLTableElement>(null)

  const copyTable = async () => {
    const table = tableRef.current
    if (!table) return
    await navigator.clipboard.writeText(tableToClipboardText(table))
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1600)
  }

  return (
    <div className="markdown-table-frame">
      <button
        type="button"
        className="markdown-code-copy markdown-table-copy"
        aria-label={t('chat.copyTable')}
        title={t('chat.copyTable')}
        onClick={() => void copyTable()}
      >
        {copied ? <Check size={14} /> : <Copy size={14} />}
      </button>
      <div className="markdown-table-scroll" role="region" aria-label={t('chat.tableScroll')} tabIndex={0}>
        <table ref={tableRef} {...props} />
      </div>
    </div>
  )
}

function isNativeRecordingAttachment(item: MessageAttachment): boolean {
  const metadata = item as MessageAttachment & { recordingId?: string | null }
  if (metadata.recordingId) return true
  const name = item.name || item.path?.split('/').pop() || ''
  return /^bob-work-recording-[^.]+\.(?:m4a|mp3|wav|aac|ogg|flac)$/i.test(name)
}

export function MessageBubble({
  msg,
  capabilities = [],
  homeDir = '',
  onOpenResource,
  canEdit = false,
  isEditing = false,
  onStartEdit,
  onCancelEdit,
  onSubmitEdit,
  canRestore = false,
  onRestore,
}: {
  msg: Msg
  capabilities?: PromptCapabilityDescriptor[]
  homeDir?: string
  onOpenResource: (target: string, title?: string, kind?: 'file' | 'web') => void
  canEdit?: boolean
  isEditing?: boolean
  onStartEdit?: () => void
  onCancelEdit?: () => void
  onSubmitEdit?: (content: string) => void
  canRestore?: boolean
  onRestore?: () => void
}) {
  const { t, locale } = useI18n()
  const timestamp = formatMessageTimestamp(msg.ts, localeToBcp47(locale))
  const [copied, setCopied] = useState(false)
  const [draft, setDraft] = useState(msg.content)
  const editRef = useRef<HTMLTextAreaElement>(null)
  const displayContent = msg.role === 'assistant' ? sanitizeAssistantContent(msg.content) : msg.content
  const displayError = msg.error ? sanitizeAssistantContent(msg.error) : undefined

  useEffect(() => {
    if (isEditing) {
      setDraft(msg.content)
      requestAnimationFrame(() => {
        const el = editRef.current
        if (!el) return
        el.focus()
        el.setSelectionRange(el.value.length, el.value.length)
      })
    }
  }, [isEditing, msg.content])

  const handleCopy = () => {
    navigator.clipboard.writeText(displayContent)
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }

  const submitEdit = () => {
    if (!onSubmitEdit) return
    const trimmed = draft.trim()
    if (!trimmed) return
    onSubmitEdit(trimmed)
  }

  const recordingAttachments = (msg.attachments ?? [])
    .filter(isNativeRecordingAttachment)
    .map(item => ({
      id: item.name || item.path?.split('/').pop() || item.id,
      label: item.name || t('composer.recordingAttachment'),
      detail: t('composer.recordingAttachment'),
    }))

  if (msg.role === 'user') {
    return (
      <div className="msg-user-row group">
        <div className="msg-user-stack">
          {isEditing ? (
            <div className="msg-user-edit">
              <textarea
                ref={editRef}
                className="msg-user-edit-input"
                value={draft}
                onChange={event => setDraft(event.target.value)}
                onKeyDown={event => {
                  if (event.key === 'Escape') {
                    event.preventDefault()
                    onCancelEdit?.()
                  } else if (event.key === 'Enter' && !event.shiftKey) {
                    event.preventDefault()
                    submitEdit()
                  }
                }}
                rows={Math.min(12, Math.max(2, draft.split('\n').length))}
              />
              <div className="msg-edit-actions">
                <button type="button" className="msg-edit-cancel" onClick={onCancelEdit}>{t('common.cancel')}</button>
                <button type="button" className="msg-edit-save" onClick={submitEdit} disabled={!draft.trim()}>{t('chat.send')}</button>
              </div>
            </div>
          ) : (
            <div className="msg-user" data-testid="chat-message-user">
              <PromptRichContent text={msg.content} recordings={recordingAttachments} capabilities={capabilities} />
            </div>
          )}
          {!isEditing && timestamp && <time className="message-timestamp" dateTime={msg.ts}>{timestamp}</time>}
          {!isEditing && <MessageResources msg={msg} homeDir={homeDir} onOpen={onOpenResource} />}
          {!isEditing && (
            <div className="msg-user-actions message-actions-below">
              {canRestore && <button type="button" className="msg-action-btn" onClick={onRestore} title={t('codeWorkbench.returnToMessage')} aria-label={t('codeWorkbench.returnToMessage')}><RotateCcw size={14} /></button>}
              {canEdit && (
                <button
                  onClick={onStartEdit}
                  className="msg-action-btn"
                  title={t('chat.edit')}
                  style={{ cursor: 'pointer' }}
                  type="button"
                >
                  <Pencil size={14} />
                </button>
              )}
              <button onClick={handleCopy} className="msg-action-btn" title={t('chat.copy')} type="button">
                {copied ? <Check size={14} /> : <Copy size={14} />}
              </button>
            </div>
          )}
        </div>
      </div>
    )
  }

  const isHardError = msg.state === 'error' && !msg.error
  const showErrorFooter = Boolean(displayError) || msg.state === 'error'

  return (
    <div className="msg-assistant-row group">
      <BobAvatar streaming={msg.state === 'streaming'} error={showErrorFooter} />
      <div className="msg-assistant-stack">
        <div className="msg-assistant prose">
          {msg.state !== 'streaming' && msg.activities?.length ? (
            <ActivityDisclosure events={msg.activities} live={false} />
          ) : null}
          {displayContent && (
            <div style={isHardError ? { color: 'var(--danger)' } : undefined}>
              <ReactMarkdown remarkPlugins={[remarkGfm]} components={{
                pre: MarkdownCodeFrame,
                table: MarkdownTableFrame,
                a: ({ href, children }) => <a href={href} onClick={event => {
                  if (!href) return
                  event.preventDefault(); onOpenResource(href, String(children), href.startsWith('http') ? 'web' : 'file')
                }}>{children}</a>,
                img: ({ src, alt }) => (
                  <ResilientImage source={src || ''} alt={alt || 'Image'} className="markdown-inline-image" />
                ),
              }}>{normalizeAssistantMarkdown(linkifyLocalFilePaths(resolveDeliverableLinks(displayContent, msg.sources ?? [], homeDir)))}</ReactMarkdown>
            </div>
          )}
          {mapSpecsFromActivities(msg.activities?.filter(activity => mcpAppsFromActivities([activity]).length === 0)).map((spec, index) => (
            <ConversationMapCard key={`${spec.title}-${index}`} spec={spec} />
          ))}
          {mcpAppsFromActivities(msg.activities).map(app => <McpAppCard key={app.id} app={app} />)}
          {displayError && (
            <p style={{ color: 'var(--danger)', marginTop: displayContent ? 10 : 0, fontSize: 13, lineHeight: 1.45 }}>
              {displayError}
            </p>
          )}
          <MessageResources msg={msg} homeDir={homeDir} onOpen={onOpenResource} />
          <FileChanges changes={msg.fileChanges} onOpen={onOpenResource} />
          {msg.snapshots?.some(snapshot => !snapshot.background) ? (
            <div className="chrome-snapshot-stack">
              {msg.snapshots.filter(snapshot => !snapshot.background).map(snapshot => (
                <ChromeSnapshotCard key={snapshot.id} snapshot={snapshot} onOpen={(url, title) => onOpenResource(url, title, 'web')} />
              ))}
            </div>
          ) : null}
          {msg.state === 'streaming' && (
            <span style={{
              display: 'inline-block', width: 8, height: 14,
              background: 'var(--accent)', borderRadius: 2,
              marginLeft: 2, verticalAlign: 'text-bottom',
              animation: 'blink 1s step-end infinite',
            }} />
          )}
          {timestamp && <time className="message-timestamp" dateTime={msg.ts}>{timestamp}</time>}
        </div>
        <div className="message-actions-below">
          <button onClick={handleCopy} className="msg-action-btn" title={t('chat.copy')} type="button">
            {copied ? <Check size={14} /> : <Copy size={14} />}
          </button>
        </div>
      </div>
    </div>
  )
}

function FileChanges({ changes, onOpen }: { changes?: FileChange[]; onOpen: (target: string, title?: string, kind?: 'file' | 'web') => void }) {
  const t = useT()
  if (!changes?.length) return null
  const presentation = {
    created: { title: t('chat.filesCreated'), label: t('chat.fileCreated'), Icon: FilePlus2, color: '#22c55e' },
    modified: { title: t('chat.filesModified'), label: t('chat.fileModified'), Icon: FilePenLine, color: '#f59e0b' },
    deleted: { title: t('chat.filesDeleted'), label: t('chat.fileDeleted'), Icon: FileX2, color: '#ef4444' },
  } as const
  return (
    <section className="message-file-changes" aria-label={t('chat.fileChanges')}>
      {(['created', 'modified', 'deleted'] as const).map(type => {
        const files = changes.filter(change => change.changeType === type)
        if (!files.length) return null
        return <div key={type}>
          <div className="message-file-changes__title">{presentation[type].title}</div>
          {files.map(change => {
            const item = presentation[change.changeType]
            const name = fileNameFromPath(change.path)
            return (
              <button
                key={`${change.changeType}:${change.path}`}
                type="button"
                className="message-file-change"
                disabled={change.changeType === 'deleted'}
                onClick={() => change.changeType !== 'deleted' && onOpen(change.path, name, 'file')}
                title={change.path}
              >
                <item.Icon size={16} style={{ color: item.color, flexShrink: 0 }} />
                <span className="message-file-change__path">{name}</span>
                <span className="message-file-change__status" style={{ color: item.color }}>{item.label}</span>
              </button>
            )
          })}
        </div>
      })}
    </section>
  )
}

export function ConversationInteractionCard({
  interaction,
  busy,
  onChoose,
}: {
  interaction: ConversationInteraction
  busy: boolean
  onChoose: (choice: ConversationChoice) => void
}) {
  const t = useT()
  const [otherOpen, setOtherOpen] = useState(false)
  const [otherValue, setOtherValue] = useState('')
  const explicitOther = interaction.choices.find(choice => (
    choice.action === 'custom_input'
    || /^(other|autre|otro)$/i.test(choice.id.trim())
    || /^(other|autre|otro)(?:\s*…|\s*\.\.\.)?$/i.test(choice.label.trim())
  ))
  const fixedChoices = explicitOther
    ? interaction.choices.filter(choice => choice !== explicitOther)
    : interaction.choices
  const submitOther = () => {
    const value = otherValue.trim()
    if (!value || busy) return
    onChoose({
      id: explicitOther?.id ?? 'other',
      label: explicitOther?.label ?? t('chat.otherChoice'),
      description: explicitOther?.description,
      value,
      action: 'custom_input',
    })
  }
  return (
    <section
      className="conversation-interaction conversation-interaction--right"
      aria-labelledby={`interaction-title-${interaction.id}`}
      data-testid="conversation-interaction"
    >
      <div className="conversation-interaction__eyebrow">{interaction.title}</div>
      <h3 id={`interaction-title-${interaction.id}`}>{interaction.question}</h3>
      {interaction.detail && <p>{interaction.detail}</p>}
      <div className="conversation-interaction__choices conversation-interaction__choices--right">
        {fixedChoices.map((choice, index) => (
          <button
            key={choice.id}
            type="button"
            className={index === 0 ? 'conversation-interaction__choice conversation-interaction__choice--primary' : 'conversation-interaction__choice'}
            disabled={busy}
            onClick={() => onChoose(choice)}
          >
            <strong>{choice.label}</strong>
            {choice.description && <span>{choice.description}</span>}
          </button>
        ))}
        <button
          type="button"
          className="conversation-interaction__choice conversation-interaction__choice--other"
          aria-expanded={otherOpen}
          disabled={busy}
          onClick={() => setOtherOpen(value => !value)}
        >
          <strong>{explicitOther?.label ?? t('chat.otherChoice')}</strong>
          <span>{explicitOther?.description ?? t('chat.otherChoiceDescription')}</span>
        </button>
      </div>
      {otherOpen && (
        <form className="conversation-interaction__other" onSubmit={event => { event.preventDefault(); submitOther() }}>
          <label htmlFor={`interaction-other-${interaction.id}`}>{t('chat.otherChoiceLabel')}</label>
          <div>
            <input
              id={`interaction-other-${interaction.id}`}
              value={otherValue}
              disabled={busy}
              autoFocus
              placeholder={t('chat.otherChoicePlaceholder')}
              onChange={event => setOtherValue(event.target.value)}
            />
            <button type="submit" disabled={busy || !otherValue.trim()}>{t('chat.otherChoiceSend')}</button>
          </div>
        </form>
      )}
      {busy && <div className="conversation-interaction__busy" role="status"><span className="task-spinner" aria-hidden="true" />{t('chat.interactionInstalling')}</div>}
    </section>
  )
}

function selectPrimaryVisualizations<T extends { target?: string | null; name?: string }>(
  resources: T[],
  messageContent: string,
): T[] {
  const html = resources.filter(item => item.target && /\.html?$/i.test(item.target))
  if (html.length <= 1) return html
  const cited = html.filter(item => {
    const name = item.name || fileNameFromPath(item.target || '')
    return Boolean(name) && messageContent.includes(name)
  })
  if (cited.length === 1) return cited
  if (cited.length > 1) return [cited[cited.length - 1]!]
  // Prefer the last HTML path (usually the final dashboard over an early stub).
  return [html[html.length - 1]!]
}

function InlineVisualizationPreview({ src, label, onOpen }: { src: string; label: string; onOpen: () => void }) {
  const t = useT()

  return (
    <section className="message-visualization-preview">
      <div className="message-visualization-preview__bar">
        <span>{t('chat.interactiveVisualization')}</span>
        <button type="button" onClick={onOpen}>{t('chat.openPreview')}</button>
      </div>
      <FittedHtmlFrame src={src} title={label} mode="inline" />
    </section>
  )
}

function MessageResources({ msg, homeDir = '', onOpen }: { msg: Msg; homeDir?: string; onOpen: (target: string, title?: string, kind?: 'file' | 'web') => void }) {
  const t = useT()
  const resourceAttachments = (msg.attachments ?? []).filter(item => !isNativeRecordingAttachment(item))
  const merged = mergeMessageSources(
    msg.sources,
    sourcesInferredFromMessage(msg.role, msg.content),
    resourceAttachments.map(item => ({
      id: item.id,
      title: item.name,
      path: item.path,
      url: item.url,
    })),
    (msg.snapshots ?? [])
      .filter(snapshot => snapshot.background && snapshot.url)
      .map(snapshot => ({
        id: snapshot.id,
        title: snapshot.title,
        url: snapshot.url,
      })),
  )
  const candidates = (() => {
    const byKey = new Map<string, {
      id: string
      name?: string
      target: string
      kind: 'web' | 'file'
      fromAttachment: boolean
    }>()
    for (const item of merged) {
      const rawTarget = item.url || item.path
      if (!rawTarget) continue
      const isWeb = Boolean(item.url && !item.path)
      const durable = !isWeb && homeDir
        ? resolveDurableLocalPath(rawTarget, homeDir)
        : rawTarget
      const target = durable || rawTarget
      const key = isWeb ? `web:${target}` : `file:${normalizeLocalFilePathKey(target)}`
      const existing = byKey.get(key)
      if (!existing) {
        byKey.set(key, {
          id: item.id,
          name: item.title,
          target,
          kind: isWeb ? 'web' : 'file',
          fromAttachment: Boolean(resourceAttachments.some(att => att.path === item.path || att.url === item.url)),
        })
        continue
      }
      // Prefer a host absolute path and a more specific title (slug > "SKILL").
      const preferred = existing.kind === 'file'
        ? preferAbsoluteLocalPath(existing.target, target)
        : existing.target
      const name = (() => {
        const next = item.title || existing.name
        if (!next) return existing.name
        if (!existing.name) return next
        if (existing.name.toUpperCase() === 'SKILL' && next.toUpperCase() !== 'SKILL') return next
        if (next.toUpperCase() === 'SKILL' && existing.name.toUpperCase() !== 'SKILL') return existing.name
        return existing.name.length >= next.length ? existing.name : next
      })()
      byKey.set(key, {
        ...existing,
        target: preferred,
        name,
        fromAttachment: existing.fromAttachment
          || Boolean(resourceAttachments.some(att => att.path === item.path || att.url === item.url)),
      })
    }
    return Array.from(byKey.values())
  })()

  // Paths cited in prose (e.g. sandbox "BLOCKED: …/Desktop/probe.txt") must not
  // become openable chips unless the file actually exists on disk.
  // Deliverables already attached on `msg.sources` (session-done / register) are
  // trusted: plugin-fs `stat` is often unavailable for Application Support paths
  // without broad FS scopes, and blocking them hides HTML visualization previews.
  const trustedSourcePaths = new Set(
    (msg.sources ?? [])
      .map(item => item.path)
      .filter((path): path is string => Boolean(path)),
  )
  const [existingFiles, setExistingFiles] = useState<Set<string>>(() => new Set())
  const candidateKey = candidates
    .map(item => `${item.kind}:${item.target}`)
    .join('\n')
  useEffect(() => {
    let cancelled = false
    const fileTargets = candidates
      .filter(item => item.kind === 'file' && item.target && !item.fromAttachment && !trustedSourcePaths.has(item.target))
      .map(item => item.target!)
    if (!fileTargets.length) {
      setExistingFiles(new Set())
      return
    }
    void Promise.all(fileTargets.map(async target => {
      try {
        const info = await stat(target)
        return info.isFile ? target : null
      } catch {
        return null
      }
    })).then(results => {
      if (cancelled) return
      setExistingFiles(new Set(results.filter((path): path is string => Boolean(path))))
    })
    return () => {
      cancelled = true
    }
  }, [candidateKey])

  const resources = candidates.filter(item => {
    if (!item.target) return false
    if (item.kind === 'web' || item.fromAttachment) return true
    if (trustedSourcePaths.has(item.target)) return true
    return existingFiles.has(item.target)
  })
  const imageResources = msg.role === 'assistant'
    ? resources.filter(item => item.target && INLINE_IMAGE_EXT.test(item.target))
    : []
  const pdfCandidates = msg.role === 'assistant'
    ? resources.filter(item => item.kind === 'file' && item.target && /\.pdf$/i.test(item.target))
    : []
  const [readablePdfs, setReadablePdfs] = useState<Set<string>>(() => new Set())
  const pdfKey = pdfCandidates.map(item => item.target).join('\n')
  useEffect(() => {
    let cancelled = false
    if (!pdfCandidates.length) {
      setReadablePdfs(new Set())
      return
    }
    void Promise.all(pdfCandidates.map(async item => {
      const target = item.target!
      try {
        const preview = await prepareFilePreview(target)
        const ok = preview.kind === 'pdf'
          || Boolean(preview.previewPath?.toLowerCase().endsWith('.pdf'))
        return ok ? target : null
      } catch {
        return null
      }
    })).then(results => {
      if (cancelled) return
      setReadablePdfs(new Set(results.filter((path): path is string => Boolean(path))))
    })
    return () => { cancelled = true }
  }, [pdfKey])
  const pdfResources = pdfCandidates.filter(item => item.target && readablePdfs.has(item.target))
  // Hide phantom PDF chips until prepareFilePreview confirms the file is readable.
  const chipResources = resources.filter(item => {
    if (item.kind !== 'file' || !item.target || !/\.pdf$/i.test(item.target)) return true
    return readablePdfs.has(item.target)
  })
  const visualizationResources = msg.role === 'assistant'
    ? selectPrimaryVisualizations(
      resources.filter(item => item.kind === 'file' && item.target && INLINE_VISUALIZATION_EXT.test(item.target)),
      msg.content || '',
    )
    : []
  if (!chipResources.length && !pdfResources.length && !imageResources.length && !visualizationResources.length) {
    return null
  }
  return (
    <>
      {imageResources.length > 0 && (
        <div className="message-image-previews" aria-label={t('chat.generatedImages')}>
          {imageResources.map(item => {
            const label = item.name || fileNameFromPath(item.target || '')
            return (
              <button
                type="button"
                className="message-image-preview"
                key={`preview-${item.kind}-${normalizeLocalFilePathKey(item.target || item.id)}`}
                onClick={() => item.target && onOpen(item.target, item.name, item.kind)}
                aria-label={t('chat.openPreviewNamed', { label })}
                title={item.target}
              >
                <ResilientImage source={item.target || ''} alt={t('chat.previewOf', { label })} className="message-image-preview-visual" />
                <span>{label}</span>
              </button>
            )
          })}
        </div>
      )}
      {pdfResources.length > 0 && (
        <div className="message-pdf-previews" aria-label={t('chat.generatedPdfs')}>
          {pdfResources.map(item => (
            <PdfViewer key={`pdf-${normalizeLocalFilePathKey(item.target || item.id)}`} path={item.target!}
              title={item.name || fileNameFromPath(item.target!)}
              onOpen={() => onOpen(item.target!, item.name, 'file')} />
          ))}
        </div>
      )}
      {visualizationResources.length > 0 && (
        <div className="message-visualization-previews" aria-label={t('chat.generatedVisualizations')}>
          {visualizationResources.map(item => {
            const label = item.name || fileNameFromPath(item.target || '')
            return (
              <InlineVisualizationPreview
                key={`visual-${normalizeLocalFilePathKey(item.target || item.id)}`}
                src={item.target || ''}
                label={label}
                onOpen={() => { if (item.target) onOpen(item.target, item.name, item.kind) }}
              />
            )
          })}
        </div>
      )}
      {chipResources.length > 0 && (
      <div className="message-resources">
        {chipResources.map(item => {
          const label = item.name || fileNameFromPath(item.target || '')
          return (
            <button
              className="message-resource-chip"
              key={`${item.kind}-${normalizeLocalFilePathKey(item.target || item.id)}`}
              onClick={() => item.target && onOpen(item.target, item.name, item.kind)}
              title={item.target}
            >
              {item.kind === 'web' ? (
                <span className="message-resource-glyph" aria-hidden="true">◎</span>
              ) : (
                <PluginIcon
                  icon={iconForFileName(label || item.target || '')}
                  size="sm"
                  className="message-resource-icon"
                />
              )}
              <span>{label}</span>
            </button>
          )
        })}
      </div>
      )}
    </>
  )
}

function PromptQueuePanel({ items, editingId, onEdit, onRemove, onMove, onReorder, onClear }: {
  items: QueuedPrompt[]
  editingId: string | null
  onEdit: (id: string) => void
  onRemove: (id: string) => void
  onMove: (id: string, direction: -1 | 1) => void
  onReorder: (sourceId: string, targetId: string, placement: 'before' | 'after') => void
  onClear: () => void
}) {
  const t = useT()
  const [draggedId, setDraggedId] = useState<string | null>(null)
  const [dropTarget, setDropTarget] = useState<{ id: string; placement: 'before' | 'after' } | null>(null)

  const clearDragState = () => {
    setDraggedId(null)
    setDropTarget(null)
  }

  const startDrag = (event: DragEvent<HTMLElement>, id: string) => {
    setDraggedId(id)
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', id)
  }

  const updateDropTarget = (event: DragEvent<HTMLElement>, id: string) => {
    const sourceId = draggedId || event.dataTransfer.getData('text/plain')
    if (!sourceId || sourceId === id) return
    event.preventDefault()
    event.dataTransfer.dropEffect = 'move'
    const rect = event.currentTarget.getBoundingClientRect()
    const placement = event.clientY < rect.top + rect.height / 2 ? 'before' : 'after'
    setDropTarget(current => current?.id === id && current.placement === placement
      ? current
      : { id, placement })
  }

  const dropPrompt = (event: DragEvent<HTMLElement>, targetId: string) => {
    event.preventDefault()
    const sourceId = draggedId || event.dataTransfer.getData('text/plain')
    if (sourceId && dropTarget?.id === targetId) {
      onReorder(sourceId, targetId, dropTarget.placement)
    }
    clearDragState()
  }

  return (
    <section className="prompt-queue" aria-label={t('chat.queueLabel', { count: items.length })}>
      <header className="prompt-queue-header">
        <div><span className="prompt-queue-icon">≡</span><strong>{t('chat.queue')}</strong><span className="prompt-queue-count">{items.length}</span></div>
        <button onClick={onClear}>{t('chat.clearQueue')}</button>
      </header>
      <div className="prompt-queue-list">
        {items.map((item, index) => (
          <article
            className={`prompt-queue-item${editingId === item.id ? ' is-editing' : ''}${draggedId === item.id ? ' is-dragging' : ''}${dropTarget?.id === item.id ? ` drop-${dropTarget.placement}` : ''}`}
            key={item.id}
            draggable
            title={t('chat.dragQueuedPrompt', { index: index + 1 })}
            onDragStart={event => startDrag(event, item.id)}
            onDragOver={event => updateDropTarget(event, item.id)}
            onDrop={event => dropPrompt(event, item.id)}
            onDragEnd={clearDragState}
          >
            <span className="prompt-queue-drag-handle" aria-hidden="true"><GripVertical size={14} strokeWidth={1.8} /></span>
            <span className="prompt-queue-position">{index + 1}</span>
            <div className="prompt-queue-content">
              <strong title={item.text}>{item.text}</strong>
              <small>{item.mode}{item.attachmentPaths.length ? ` · ${t(item.attachmentPaths.length > 1 ? 'chat.attachments' : 'chat.attachment', { count: item.attachmentPaths.length })}` : ''}</small>
            </div>
            <div className="prompt-queue-actions">
              <button
                onClick={() => onEdit(item.id)}
                title={t('chat.editQueued')}
                aria-label={t('chat.editQueuedPrompt', { index: index + 1 })}
                aria-pressed={editingId === item.id}
              >
                <Pencil size={12} strokeWidth={2.2} aria-hidden="true" />
              </button>
              <button disabled={index === 0} onClick={() => onMove(item.id, -1)} title={t('chat.moveUp')} aria-label={t('chat.movePromptUp', { index: index + 1 })}>↑</button>
              <button disabled={index === items.length - 1} onClick={() => onMove(item.id, 1)} title={t('chat.moveDown')} aria-label={t('chat.movePromptDown', { index: index + 1 })}>↓</button>
              <button className="prompt-queue-remove" onClick={() => onRemove(item.id)} title={t('chat.remove')} aria-label={t('chat.removePrompt', { index: index + 1 })}>×</button>
            </div>
          </article>
        ))}
      </div>
    </section>
  )
}

// ── Sub-components ────────────────────────────────────────────

function PinIcon({ filled = false }: { filled?: boolean }) {
  return <svg width="15" height="15" viewBox="0 0 24 24" fill={filled ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M12 17v5"/><path d="m5 17 3.5-3.5V6L7 4.5V3h10v1.5L15.5 6v7.5L19 17z"/>
  </svg>
}

function BobAvatar({ streaming, error }: { streaming?: boolean; error?: boolean }) {
  return (
    <div
      data-streaming={streaming ? 'true' : 'false'}
      data-error={error ? 'true' : 'false'}
      style={{
        width: 30,
        height: 28,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        marginTop: 2,
        position: 'relative',
      }}
    >
      <img
        src={bobAvatarIcon}
        alt="Bob"
        style={{ width: 30, height: 28, objectFit: 'contain', display: 'block' }}
      />
      {error ? (
        <span
          aria-hidden="true"
          style={{
            position: 'absolute',
            right: -1,
            bottom: -1,
            width: 7,
            height: 7,
            borderRadius: '50%',
            background: 'var(--danger)',
          }}
        />
      ) : null}
    </div>
  )
}

const THINKING_SWAP_MS = 280

export function appendThinkingText(current: string, chunk: string): string {
  const next = chunk.trim()
  if (!next) return current
  if (!current) return next
  if (current === next || current.endsWith(next)) return current
  if (next.startsWith(current)) return next

  for (let i = Math.min(current.length, next.length); i > 0; i--) {
    if (current.endsWith(next.slice(0, i))) {
      return current + next.slice(i)
    }
  }

  let combined = ""
  if (next.length <= 48 && !next.includes('\n') && !current.endsWith('\n')) {
    combined = `${current} ${next}`.replace(/\s{2,}/g, ' ').trim()
  } else {
    combined = `${current}\n${next}`
  }
  
  // Collapse adjacent duplicated words to handle LLM streaming hiccups
  combined = combined.replace(/(\b\w+\b)(?:\s+\1\b)+/gi, '$1')
  // Also handle exact substrings that are glued together like "JeJe" -> "Je"
  combined = combined.replace(/([a-zA-Z]{2,})\1+/gi, '$1')
  
  return combined
}

export function latestThinkingLine(text: string): string {
  const lines = text.split('\n').map(line => line.trim()).filter(Boolean)
  return lines[lines.length - 1] ?? ''
}

export function isThinkingContinuation(previous: string, next: string): boolean {
  if (!previous || !next) return false
  if (previous === next) return true
  return next.startsWith(previous) || previous.startsWith(next)
}

function ThinkingStream({ thinking }: { thinking: string }) {
  const t = useT()
  const current = latestThinkingLine(thinking) || t('chat.analyzingRequest')
  const previousRef = useRef(current)
  const [displayed, setDisplayed] = useState(current)
  const [outgoing, setOutgoing] = useState<string | null>(null)
  const [entering, setEntering] = useState(false)

  useLayoutEffect(() => {
    const previous = previousRef.current
    if (current === previous) return
    previousRef.current = current

    if (isThinkingContinuation(previous, current)) {
      setDisplayed(current)
      return
    }

    setOutgoing(previous)
    setDisplayed(current)
    setEntering(true)
    const timer = window.setTimeout(() => {
      setOutgoing(null)
      setEntering(false)
    }, THINKING_SWAP_MS)
    return () => window.clearTimeout(timer)
  }, [current])

  return (
    <div className="thinking-stream">
      {outgoing ? (
        <div className="thinking-stream-line thinking-stream-line--out" aria-hidden="true">
          {outgoing}
        </div>
      ) : null}
      <div className={entering ? 'thinking-stream-line thinking-stream-line--in' : 'thinking-stream-line'}>
        {displayed}
      </div>
    </div>
  )
}

export function WorkingIndicator({
  thinking,
  loading,
  activities,
  snapshots,
  onOpenSnapshot,
}: {
  thinking: string
  loading: boolean
  activities?: BobActivityEvent[]
  snapshots?: ChromeSnapshot[]
  onOpenSnapshot?: (target: string, title?: string, kind?: 'file' | 'web') => void
}) {
  const t = useT()
  return (
    <div role="status" aria-label={t('chat.thinkingInProgress')} className="working-indicator">
      <BobAvatar streaming />
      <div className="working-indicator-body">
        {loading && (
          <div className="typing-dots" aria-hidden="true">
            {[0, 1, 2].map(index => <span key={index} className="typing-dot" style={{ animationDelay: `${index * 0.2}s` }} />)}
          </div>
        )}
        <div className="thinking-stream-wrap">
          <div className="thinking-stream-label">
            {thinking.trim() ? t('chat.thinking') : t('chat.thinkingInProgress')}
          </div>
          <ThinkingStream thinking={thinking} />
        </div>
        {activities && activities.length > 0 ? (
          <ActivityDisclosure events={activities} live />
        ) : null}
        {snapshots && snapshots.length > 0 ? (
          <div className="chrome-snapshot-stack">
            {snapshots.map(snapshot => (
              <ChromeSnapshotCard
                key={snapshot.id}
                snapshot={snapshot}
                onOpen={(url, title) => onOpenSnapshot?.(url, title, 'web')}
              />
            ))}
          </div>
        ) : null}
      </div>
    </div>
  )
}

function liveActivityState(type: string) {
  if (type === 'error' || type.endsWith('_error')) return 'failed'
  if (type.endsWith('_finished')) return 'completed'
  return 'running'
}

function ActivityEventIcon({ event }: { event: BobActivityEvent }) {
  const identity = `${event.eventType} ${event.toolName ?? ''} ${event.title ?? ''}`.toLocaleLowerCase()
  let Icon = Wrench
  let kind = 'tool'

  if (/error|failed|échec|erreur/.test(identity)) {
    Icon = CircleAlert
    kind = 'error'
  } else if (/computer|click|scroll|mouse|cursor|type_text|accessibility|capture_screen/.test(identity)) {
    Icon = MousePointer2
    kind = 'computer'
  } else if (/web|browser|http|url|fetch|source/.test(identity)) {
    Icon = Globe2
    kind = 'web'
  } else if (/search|find|grep|query/.test(identity)) {
    Icon = Search
    kind = 'search'
  } else if (/write|edit|patch|create_file|save/.test(identity)) {
    Icon = FilePenLine
    kind = 'edit'
  } else if (/read|file|folder|directory|list_dir|glob/.test(identity)) {
    Icon = FileSearch
    kind = 'file'
  } else if (/terminal|shell|exec|command|ssh/.test(identity)) {
    Icon = Terminal
    kind = 'terminal'
  } else if (/database|sql|db_|query_db/.test(identity)) {
    Icon = Database
    kind = 'database'
  } else if (/subagent|agent|delegate|orchestration|graph_/.test(identity)) {
    Icon = Bot
    kind = 'agent'
  }

  return <Icon className="thinking-activity__icon" data-activity-icon={kind} size={14} strokeWidth={1.8} aria-hidden="true" />
}

function activityPayloadText(payload: unknown) {
  if (payload == null) return ''
  if (typeof payload === 'string') return payload
  if (typeof payload === 'object' && !Array.isArray(payload) && Object.keys(payload as object).length === 0) return ''
  try {
    const serialized = JSON.stringify(payload, null, 2)
    const maxLength = 12_000
    return serialized.length > maxLength
      ? `${serialized.slice(0, maxLength)}\n…`
      : serialized
  } catch {
    return String(payload)
  }
}

function activityToolId(event: BobActivityEvent): string | undefined {
  const value = event.payload?.tool_id
  return typeof value === 'string' ? value : undefined
}

/** Turn start/result protocol pairs into one user-facing, inspectable action. */
export function coalesceActivityEvents(events: BobActivityEvent[]): BobActivityEvent[] {
  const displayed: BobActivityEvent[] = []
  const pendingById = new Map<string, number>()

  for (const event of events) {
    // Reflection text and generic runtime turns have dedicated UI. Keeping Agno
    // `step` events here produced noisy rows such as "Tour Agno" between every
    // actual operation.
    if (['analysis', 'step', 'usage', 'task_started', 'run_finished'].includes(event.eventType)) continue
    const toolId = activityToolId(event)
    if (event.eventType === 'tool_started') {
      const index = displayed.push(event) - 1
      if (toolId) pendingById.set(toolId, index)
      continue
    }
    if ((event.eventType === 'tool_finished' || event.eventType === 'tool_error') && toolId && pendingById.has(toolId)) {
      const index = pendingById.get(toolId)!
      const started = displayed[index]
      const parameters = started.payload?.parameters ?? started.payload
      const result = event.payload?.output ?? event.payload?.error ?? event.content ?? event.payload
      displayed[index] = {
        ...started,
        ...event,
        title: isGenericFinishedTitleRaw(event.title) ? started.title : event.title,
        content: event.content,
        payload: { parameters, result },
        receivedAt: event.receivedAt ?? started.receivedAt,
      }
      pendingById.delete(toolId)
      continue
    }
    displayed.push(event)
  }
  return displayed
}

function ActivityDisclosure({ events, live }: { events: BobActivityEvent[]; live: boolean }) {
  const t = useT()
  const actionEvents = coalesceActivityEvents(events)
  if (actionEvents.length === 0) return null
  const completedLabel = actionEvents.length === 1
    ? t('chat.activityCompleteOne')
    : t('chat.activityCompleteOther', { count: actionEvents.length })
  return (
    <div
      className={`thinking-activity${live ? ' is-live' : ''}`}
      role="region"
      aria-label={live ? t('chat.activityRunning') : completedLabel}
      aria-description={t('tasks.activityPrivacy')}
    >
      <div className="thinking-activity__list">
        {actionEvents.map((event, index) => {
          const measured = event.eventType === 'session_metrics'
          const closure = event.eventType === 'session_closed'
          const policy = event.eventType === 'compaction_policy'
          const payload = measured || closure || policy ? '' : activityPayloadText(event.payload)
          const hasDetail = measured || closure || policy || !!event.content || !!payload
          const title = localizeActivityTitle(t, event)
          return (
            <details
              key={`${event.eventType}-${event.toolName ?? ''}-${index}`}
              className={`thinking-activity__item ${liveActivityState(event.eventType)}`}
            >
              <summary>
                <ActivityEventIcon event={event} />
                <span className="thinking-activity__summary">{title}</span>
                {event.receivedAt ? (
                  <time>{new Date(event.receivedAt).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}</time>
                ) : null}
                {hasDetail ? <ChevronRight className="thinking-activity__chevron" size={14} aria-hidden="true" /> : null}
              </summary>
              {hasDetail ? (
                <div className="thinking-activity__detail">
                  {policy ? <BobCompactionPolicy payload={event.payload ?? {}} /> : null}
                  {measured ? <BobSessionMetrics payload={event.payload ?? {}} /> : null}
                  {closure ? <BobSessionClosure payload={event.payload ?? {}} /> : null}
                  {event.content ? <p>{event.content}</p> : null}
                  {payload ? <pre>{payload}</pre> : null}
                </div>
              ) : null}
            </details>
          )
        })}
      </div>
    </div>
  )
}

function EmptyState({ builderMode }: { builderMode?: 'plugin_builder' | 'skill_builder' | null }) {
  const t = useT()
  if (!builderMode) {
    return (
      <div style={{
        display: 'flex', flexDirection: 'column', alignItems: 'center',
        justifyContent: 'center', gap: 12, marginBottom: 24,
      }}>
        <h1 style={{ fontSize: 32, fontWeight: 500, margin: 0, textAlign: 'center', color: 'var(--text-primary)' }}>
          {t('home.title')}
        </h1>
      </div>
    )
  }
  const hint = builderMode === 'plugin_builder'
    ? t('chat.emptyPluginBuilder')
    : t('chat.emptySkillBuilder')
  return (
    <div style={{
      display: 'flex', flexDirection: 'column', alignItems: 'center',
      justifyContent: 'center', gap: 12, marginBottom: 24,
      color: 'var(--text-muted)', fontSize: 14,
    }}>
      <svg width="36" height="36" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" opacity={.4}>
        <path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>
      </svg>
      <span>{hint}</span>
    </div>
  )
}

function LoadingMessages() {
  const t = useT()
  return (
    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'center',
      height: '100%', color: 'var(--text-muted)', gap: 8 }}>
      <div style={{ width: 16, height: 16, borderRadius: '50%',
        border: '2px solid var(--border)', borderTopColor: 'var(--accent)',
        animation: 'spin 0.8s linear infinite' }} />
      {t('common.loading')}
      <style>{`@keyframes spin { to { transform: rotate(360deg) } }`}</style>
    </div>
  )
}
