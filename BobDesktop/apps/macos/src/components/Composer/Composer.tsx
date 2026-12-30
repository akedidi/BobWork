import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useContextDraftStore } from '../../stores/contextDraftStore'
import { useNavigate } from 'react-router-dom'
import { isIntegrationCommand, parseIntegrationPrompt } from '../../lib/integrationPrompt'
import { open } from '@tauri-apps/plugin-dialog'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  allowComposerAttachments,
  getBobModes,
  getSettings,
  updateSettings,
  peekCachedSettings,
  getVoiceDictationAvailability,
  getNativeAudioRecordingLevel,
  getIntegrationStatuses,
  getMcpServers,
  getDbConnections,
  getPlugins,
  getCapabilityPacks,
  getProjects,
  getSkills,
  listBobSlashCommands,
  getIcaStatus,
  listIcaModels,
  openMacosPrivacyPane,
  readClipboardAttachmentPaths,
  requestVoiceDictationPermission,
  startNativeAudioRecording,
  stopNativeAudioRecording,
  writeClipboardAttachmentImage,
  type IntegrationConnectionStatus,
  type InstalledCapabilityPack,
  type IcaStatus,
} from '../../lib/ipc'
import type { BobMode, BobSlashCommand, DbConnection, McpServer, Plugin, Project, WorkspaceSkill } from '@bob-work/shared-types'
import { isBuiltinPlugin, isBuiltinSkill, isIcaPlugin, isIcaSkill, preferIcaItems, sortPluginsForDisplay } from '../../lib/builtinCatalog'
import { pluginMentionId } from '../../lib/pluginUtils'
import { engineMeta } from '../../lib/dbEngines'
import { CATALOG, isIntegrationVisibleById } from '../../views/IntegrationsTabs/catalogData'
import { PluginIcon, pluginIconPresentation, resolveIconFromText, resolveSkillIcon, resolveIntegrationIcon, resolvePluginIcon } from '../PluginIcon'
import { capabilityIcon, capabilityKindLabel, humanizeCapabilityId, PROMPT_CAPABILITY_COLORS, type PromptCapabilityKind } from '../PromptCapabilityToken'
import AttachmentPreview from './AttachmentPreview'
import { mergeAttachmentPaths, getActiveComposerMentions, getComposerContentParts, getFileName, insertComposerMentionAtSelection, normalizeComposerCapabilityMentions, removeComposerMention, clipboardLooksLikeAttachments, collectPasteAttachmentPaths, type ComposerAttachment, type ComposerMentionCatalog } from './composerAttachments'
import { errorMessage } from '../../lib/errorMessage'
import {
  applyAutocompleteInsert,
  cycleAutocompleteIndex,
  detectAutocompleteQuery,
  filterSlashCommands,
  slashCommandsToItems,
  type PromptAutocompleteItem,
} from '../../lib/promptAutocomplete'
import { useT } from '../../i18n'
import { useAppDialog } from '../AppDialog'
import { isApiServer } from '../../hooks/useMcpServers'
import { isPluginManagedMcp } from '../../lib/mcpVisibility'
import ComposerPermissionsMenu from './ComposerPermissionsMenu'
import { forbiddenTaskPermissionIds, getVisibleTaskPermissions, AGENT_MODE_FOR_PERMISSIONS } from '../../lib/taskPermissions'
import { useTaskPermissionStore } from '../../stores/taskPermissionStore'
import { useAppStore } from '../../stores/appStore'
import { releaseAgentSources, releaseInferenceSources, releaseSupportsAgent } from '../../lib/releaseAgentSupport'
import { AGNO_AUTO_MODE, AGNO_MODES } from '../../lib/agnoModes'

type SpeechRecognitionLike = {
  lang: string
  interimResults: boolean
  continuous: boolean
  resultIndex?: number
  results: ArrayLike<{ isFinal: boolean; [index: number]: { transcript: string } }>
  onresult: ((event: SpeechRecognitionLike) => void) | null
  onend: (() => void) | null
  onerror: (() => void) | null
  start: () => void
  stop: () => void
}

/** OAuth integrations that expose a Bob skill + MCP connector when connected. */
const INTEGRATION_PICKER = [
  { id: 'github', skillSlug: 'bob-work-github', mcpName: 'bob-work-github' },
  { id: 'slack', skillSlug: 'bob-work-slack', mcpName: 'bob-work-slack' },
  { id: 'monday', skillSlug: 'bob-work-monday', mcpName: 'bob-work-monday' },
  { id: 'outlook-mail', skillSlug: 'bob-work-outlook-mail', mcpName: 'bob-work-microsoft' },
  { id: 'teams', skillSlug: 'bob-work-teams', mcpName: 'bob-work-microsoft' },
  { id: 'outlook-calendar', skillSlug: 'bob-work-outlook-calendar', mcpName: 'bob-work-microsoft' },
  { id: 'onedrive', skillSlug: 'bob-work-onedrive', mcpName: 'bob-work-microsoft' },
  { id: 'onenote', skillSlug: 'bob-work-microsoft-onenote', mcpName: 'bob-work-microsoft' },
].filter(integration => isIntegrationVisibleById(integration.id)) as Array<{
  id: string
  skillSlug: string
  mcpName: string
}>

const COMPOSER_MIN_TEXTAREA_HEIGHT = 52
const COMPOSER_MAX_TEXTAREA_HEIGHT = 240
const COMPOSER_VIEWPORT_HEIGHT_RATIO = 0.32

function NoProjectIcon({ size = 16 }: { size?: number }) {
  return (
    <svg
      data-testid="no-project-icon"
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <circle cx="12" cy="12" r="9" />
      <path d="M5.6 5.6 18.4 18.4" />
    </svg>
  )
}

export function resizeComposerTextarea(textarea: HTMLElement, viewportHeight = window.innerHeight): void {
  const maximumHeight = Math.min(
    COMPOSER_MAX_TEXTAREA_HEIGHT,
    Math.max(120, Math.floor(viewportHeight * COMPOSER_VIEWPORT_HEIGHT_RATIO)),
  )
  textarea.style.height = 'auto'
  const contentHeight = Math.max(COMPOSER_MIN_TEXTAREA_HEIGHT, textarea.scrollHeight)
  textarea.style.height = `${Math.min(contentHeight, maximumHeight)}px`
  textarea.style.overflowY = contentHeight > maximumHeight ? 'auto' : 'hidden'
}

const BLOCK_EDITOR_TAGS = new Set(['DIV', 'P'])

function serializeRichEditorNode(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) {
    if (node.parentElement?.dataset.caretAnchor) return (node.textContent ?? '').replace(/\u200b/g, '')
    return node.textContent ?? ''
  }
  if (!(node instanceof HTMLElement)) {
    return Array.from(node.childNodes).map(serializeRichEditorNode).join('')
  }
  if (node.dataset.caretAnchor) return Array.from(node.childNodes).map(serializeRichEditorNode).join('').replace(/\u200b/g, '')
  if (node.dataset.recordingToken) return ''
  const rawToken = node.dataset.rawToken
  if (rawToken) return rawToken
  if (node.tagName === 'BR') return '\n'
  let value = Array.from(node.childNodes).map(serializeRichEditorNode).join('')
  if (BLOCK_EDITOR_TAGS.has(node.tagName) && node.nextSibling && !value.endsWith('\n')) value += '\n'
  return value
}

export function richEditorRawText(root: HTMLElement): string {
  return Array.from(root.childNodes).map(serializeRichEditorNode).join('').replace(/\u00a0/g, ' ').replace(/\u200b/g, '')
}

function richEditorVisibleText(root: HTMLElement): string {
  const visit = (node: Node): string => {
    if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? ''
    if (!(node instanceof HTMLElement)) return Array.from(node.childNodes).map(visit).join('')
    if (node.dataset.rawToken || node.dataset.recordingToken) return ''
    if (node.dataset.caretAnchor) return (node.textContent ?? '').replace(/\u200b/g, '')
    if (node.tagName === 'BR') return '\n'
    return Array.from(node.childNodes).map(visit).join('')
  }
  return Array.from(root.childNodes).map(visit).join('').replace(/\u00a0/g, ' ')
}

function richEditorOffset(root: HTMLElement, container: Node, offset: number): number {
  const range = document.createRange()
  range.selectNodeContents(root)
  try {
    range.setEnd(container, offset)
  } catch {
    return richEditorRawText(root).length
  }
  const fragment = range.cloneContents()
  return Array.from(fragment.childNodes).map(serializeRichEditorNode).join('').replace(/\u00a0/g, ' ').length
}

function readRichEditorSelection(root: HTMLElement): { start: number; end: number } {
  const selection = window.getSelection()
  if (!selection || selection.rangeCount === 0) return { start: 0, end: 0 }
  const range = selection.getRangeAt(0)
  if (!root.contains(range.startContainer) || !root.contains(range.endContainer)) {
    const end = richEditorRawText(root).length
    return { start: end, end }
  }
  return {
    start: richEditorOffset(root, range.startContainer, range.startOffset),
    end: richEditorOffset(root, range.endContainer, range.endOffset),
  }
}

function richEditorDomPoint(root: HTMLElement, rawOffset: number): { node: Node; offset: number } {
  let remaining = Math.max(0, rawOffset)
  const visit = (node: Node): { node: Node; offset: number } | null => {
    if (node.nodeType === Node.TEXT_NODE) {
      const length = node.textContent?.length ?? 0
      if (remaining <= length) return { node, offset: remaining }
      remaining -= length
      return null
    }
    if (node instanceof HTMLElement && node.dataset.rawToken) {
      const length = node.dataset.rawToken.length
      const parent = node.parentNode ?? root
      const index = Array.prototype.indexOf.call(parent.childNodes, node)
      if (remaining < length) return { node: parent, offset: index }
      if (remaining === length) {
        const anchor = node.nextSibling instanceof HTMLElement && node.nextSibling.dataset.caretAnchor
          ? node.nextSibling
          : null
        if (anchor?.firstChild) {
          const anchorText = anchor.firstChild.textContent ?? ''
          return { node: anchor.firstChild, offset: anchorText.startsWith('\u200b') ? 1 : 0 }
        }
        return { node: parent, offset: index + 1 }
      }
      remaining -= length
      return null
    }
    if (node instanceof HTMLElement && node.dataset.caretAnchor) {
      const anchorText = node.textContent ?? ''
      const leadingAnchorLength = anchorText.startsWith('\u200b') ? 1 : 0
      const visibleLength = anchorText.replace(/\u200b/g, '').length
      if (remaining <= visibleLength && node.firstChild) return { node: node.firstChild, offset: Math.min(anchorText.length, remaining + leadingAnchorLength) }
      remaining -= visibleLength
      return null
    }
    if (node instanceof HTMLElement && node.tagName === 'BR') {
      const parent = node.parentNode ?? root
      const index = Array.prototype.indexOf.call(parent.childNodes, node)
      if (remaining === 0) return { node: parent, offset: index }
      remaining -= 1
      return remaining === 0 ? { node: parent, offset: index + 1 } : null
    }
    for (const child of Array.from(node.childNodes)) {
      const point = visit(child)
      if (point) return point
    }
    return null
  }
  return visit(root) ?? { node: root, offset: root.childNodes.length }
}

function setRichEditorSelection(root: HTMLElement, start: number, end = start): void {
  const selection = window.getSelection()
  if (!selection) return
  const range = document.createRange()
  const startPoint = richEditorDomPoint(root, start)
  const endPoint = richEditorDomPoint(root, end)
  range.setStart(startPoint.node, startPoint.offset)
  range.setEnd(endPoint.node, endPoint.offset)
  selection.removeAllRanges()
  selection.addRange(range)
}

type McpPickerItem = {
  id: string
  name: string
  description: string
  icon: string
  insert: string
  kind: 'integration' | 'api' | 'mcp'
}

type AgentProvider = 'bob' | 'ica'
type InferenceKind = 'ica' | 'ollama' | 'custom'
type IcaEffort = 'low' | 'medium' | 'high'

export type ComposerAgentRuntime = {
  agentProvider: AgentProvider
  icaModel?: string
  icaReasoningEffort?: IcaEffort
  icaEndpointKind?: InferenceKind
}

export interface ComposerDraftRequest {
  key: string
  text: string
  mode?: string
  attachmentPaths?: string[]
  projectId?: string
}

interface Props {
  placeholder?: string
  showProjectPill?: boolean
  showModePill?: boolean
  showPermissionsPill?: boolean
  onSend?: (text: string, mode: string, attachmentPaths: string[], projectId?: string, runtime?: ComposerAgentRuntime) => void
  onStop?: () => void
  disabled?: boolean
  busy?: boolean
  queueCount?: number
  /** When true, Enter/Send updates a queued prompt instead of enqueueing/sending. */
  queueEditActive?: boolean
  /** Bump to force a clean remount of the right toolbar (WKWebView paint bugs). */
  toolbarEpoch?: string | number
  draftRequest?: ComposerDraftRequest | null
  initialProjectId?: string
  initialMode?: string
  interactiveCommands?: BobSlashCommand[]
  onProjectChange?: (projectId?: string) => void
  onModeChange?: (mode: string) => void
  focusRequestKey?: string
}

const BUILTIN_MODES: BobMode[] = [
  { slug: 'agent', name: 'Agent', description: 'Exécuter une tâche', groups: ['read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode'], builtin: true, source: 'fallback' },
  { slug: 'plan', name: 'Plan', description: 'Préparer un plan à valider ; seuls les fichiers .md et .txt sont modifiables', groups: ['read', 'edit', 'browser', 'mcp', 'skill', 'todo', 'subagent', 'mode'], builtin: true, source: 'fallback' },
  { slug: 'ask', name: 'Ask', description: 'Répondre sans modifier ni exécuter de commandes', groups: ['read', 'browser', 'mcp', 'skill', 'subagent'], builtin: true, source: 'fallback' },
]

function agnoComposerMode(mode: string): string {
  const slug = mode.trim().toLowerCase()
  if (slug === 'auto') return 'auto'
  if (slug === 'plan' || slug === 'planning') return 'plan'
  if (slug === 'ask' || slug === 'quick_chat') return 'ask'
  // Bob Agent (default work mode) and unknowns → Orchestrator so create/edit/shell work.
  if (slug === 'orchestrator' || slug === 'agent' || slug === 'code' || slug === '') return 'orchestrator'
  return 'orchestrator'
}

function bobComposerMode(mode: string): string {
  // Agno Orchestrator maps back to Bob's Agent; Ask/Plan keep their names.
  if (mode === 'orchestrator') return 'agent'
  if (mode === 'auto') return 'agent'
  return mode
}

function mappedModeForProvider(provider: 'bob' | 'ica', mode: string): string {
  return provider === 'ica' ? agnoComposerMode(mode) : bobComposerMode(mode)
}

async function registerAttachmentPaths(
  incoming: string[],
  setAttachments: React.Dispatch<React.SetStateAction<ComposerAttachment[]>>,
  source: ComposerAttachment['source'] = 'upload',
) {
  if (incoming.length === 0) return []
  try {
    const allowed = await allowComposerAttachments(incoming)
    if (allowed.length === 0) return []
    const items: ComposerAttachment[] = allowed.map(grant => ({
      path: grant.path,
      isDirectory: grant.isDirectory,
      source,
    }))
    setAttachments(prev => mergeAttachmentPaths(prev, items))
    return items
  } catch {
    // Ignore rejected paths (sensitive locations, missing files, etc.)
    return []
  }
}

function formatRecordingDuration(totalSeconds: number) {
  const hours = Math.floor(totalSeconds / 3600)
  const minutes = Math.floor((totalSeconds % 3600) / 60)
  const seconds = totalSeconds % 60
  return hours > 0
    ? `${String(hours).padStart(2, '0')}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`
    : `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`
}

const ICA_EFFORTS: IcaEffort[] = ['low', 'medium', 'high']

export function shortIcaModelId(id: string): string {
  const trimmed = id.trim()
  if (!trimmed) return id
  // A provider-qualified id is the routing contract for multiprovider gateways
  // such as OmniRoute. Keep the provider visible so similarly named models
  // (for example agy/* and dva/*) cannot be confused in the composer.
  if (trimmed.includes('/')) {
    const parts = trimmed.split('/').filter(Boolean)
    if (parts.length >= 2) return `${parts[0]} · ${parts.slice(1).join('/')}`
  }
  // Ollama-style `name:tag` (e.g. qwen3:0.6b) — show the model name, not the size tag.
  const colon = trimmed.indexOf(':')
  if (colon > 0) return trimmed.slice(0, colon)
  return trimmed
}

function persistComposerRuntime(patch: {
  agentProvider?: AgentProvider
  icaDefaultModel?: string
  icaReasoningEffort?: IcaEffort
  icaKnownModels?: string[]
  icaEndpointKind?: InferenceKind
}) {
  const current = peekCachedSettings()
  const apply = (settings: NonNullable<typeof current>) => {
    void updateSettings({ ...settings, ...patch }).catch(() => undefined)
  }
  if (current) {
    apply(current)
    return
  }
  void getSettings().then(settings => apply(settings)).catch(() => undefined)
}

export default function Composer({
  placeholder, showProjectPill, showModePill, showPermissionsPill = true,
  onSend, onStop, disabled, busy = false, queueCount = 0, queueEditActive = false,
  toolbarEpoch, draftRequest, initialProjectId, initialMode, interactiveCommands, onProjectChange, onModeChange, focusRequestKey,
}: Props) {
  const t = useT()
  const dialog = useAppDialog()
  const supportedAgentSources = releaseAgentSources()
  const supportedInferenceKinds = releaseInferenceSources() as InferenceKind[]
  const bobSupported = releaseSupportsAgent('bob')
  const defaultInferenceKind = supportedInferenceKinds[0] ?? 'ica'
  const providerMenuTitle = bobSupported ? t('composer.providerTitle') : t('composer.inferenceProviderTitle')
  const resolvedPlaceholder = placeholder ?? t('composer.placeholder')
  const [text, setText] = useState('')
  useEffect(() => {
    useContextDraftStore.setState({ text })
    return () => { useContextDraftStore.setState({ text: '' }) }
  }, [text])
  const [mode, setMode] = useState(initialMode ?? 'agent')
  const [modes, setModes] = useState<BobMode[]>(BUILTIN_MODES)
  const [projects, setProjects] = useState<Project[]>([])
  const [projectId, setProjectId] = useState<string | undefined>(initialProjectId)
  const [skills, setSkills] = useState<WorkspaceSkill[]>([])
  const [plugins, setPlugins] = useState<Plugin[]>([])
  const [capabilityPacks, setCapabilityPacks] = useState<InstalledCapabilityPack[]>([])
  const [catalogError, setCatalogError] = useState<string | null>(null)
  const [integrationStatuses, setIntegrationStatuses] = useState<IntegrationConnectionStatus[]>([])
  const [mcpServers, setMcpServers] = useState<McpServer[]>([])
  const [dbConnections, setDbConnections] = useState<DbConnection[]>([])
  const [slashCommands, setSlashCommands] = useState<BobSlashCommand[]>([])
  const [autocompleteIndex, setAutocompleteIndex] = useState(0)
  const [autocompleteDismissed, setAutocompleteDismissed] = useState<string | null>(null)
  const [caretIndex, setCaretIndex] = useState(0)
  const [attachments, setAttachments] = useState<ComposerAttachment[]>([])
  const [attachMenu, setAttachMenu] = useState(false)
  const [attachSearch, setAttachSearch] = useState('')
  const [modeMenu, setModeMenu] = useState(false)
  const [modeSearch, setModeSearch] = useState('')
  const [permissionsMenu, setPermissionsMenu] = useState(false)
  const [providerMenu, setProviderMenu] = useState(false)
  const [runtimeMenu, setRuntimeMenu] = useState(false)
  const [modelSearch, setModelSearch] = useState('')
  const [agentProvider, setAgentProvider] = useState<AgentProvider>(bobSupported ? 'bob' : 'ica')
  const [icaEndpointKind, setIcaEndpointKind] = useState<InferenceKind>(defaultInferenceKind)
  const [icaStatuses, setIcaStatuses] = useState<Partial<Record<InferenceKind, IcaStatus>>>({})
  const icaEndpointKindRef = useRef<InferenceKind>(defaultInferenceKind)
  icaEndpointKindRef.current = icaEndpointKind
  const [integrationError, setIntegrationError] = useState('')
  const [icaModel, setIcaModel] = useState('')
  const [icaEffort, setIcaEffort] = useState<IcaEffort>('medium')
  const [icaModels, setIcaModels] = useState<string[]>([])
  const [icaKeyPresent, setIcaKeyPresent] = useState(false)
  const [icaReady, setIcaReady] = useState(false)
  const icaReadyRef = useRef(false)
  const icaPreferredRef = useRef(false)
  const icaLocalOverrideRef = useRef(false)
  const icaModelRef = useRef('')
  const icaEffortRef = useRef<IcaEffort>('medium')
  icaModelRef.current = icaModel
  icaEffortRef.current = icaEffort
  const [projectMenu, setProjectMenu] = useState(false)
  const [runtimeSettings, setRuntimeSettings] = useState({ mcpEnabled: true, subagentsEnabled: true })
  const [listening, setListening] = useState(false)
  const [dictationBusy, setDictationBusy] = useState(false)
  const [recording, setRecording] = useState(false)
  const [recordingBusy, setRecordingBusy] = useState(false)
  const [recordingLevel, setRecordingLevel] = useState(0)
  const [recordingSeconds, setRecordingSeconds] = useState(0)
  const [recordingError, setRecordingError] = useState<string | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const attachButtonRef = useRef<HTMLButtonElement>(null)
  const attachSearchRef = useRef<HTMLInputElement>(null)
  const projectButtonRef = useRef<HTMLButtonElement>(null)
  const modeButtonRef = useRef<HTMLButtonElement>(null)
  const permissionsButtonRef = useRef<HTMLButtonElement>(null)
  const providerButtonRef = useRef<HTMLButtonElement>(null)
  const modelButtonRef = useRef<HTMLButtonElement>(null)
  // modelButtonRef anchors the combined ICA model + effort popover
  const applyVisiblePermissions = useTaskPermissionStore(state => state.applyVisiblePermissions)
  const recordingRef = useRef(false)
  const recognitionRef = useRef<SpeechRecognitionLike | null>(null)
  const recordingActionRef = useRef(false)
  const recordingStartedAtRef = useRef(0)
  const recordingInsertionRef = useRef<{ start: number; end: number } | null>(null)
  const taRef = useRef<HTMLDivElement>(null)
  const selectionRangeRef = useRef({ start: 0, end: 0 })
  const pendingSelectionRef = useRef<{ start: number; end: number } | null>(null)
  const navigate = useNavigate()
  const bobStatus = useAppStore(state => state.bobStatus)
  const apiKeyRequired = agentProvider === 'ica'
    ? !icaReady || (icaEndpointKind !== 'ollama' && !icaKeyPresent)
    : bobStatus === 'unauthenticated'
  const icaSelected = icaReady && agentProvider === 'ica'
  const [isDragging, setIsDragging] = useState(false)
  const dragDepthRef = useRef(0)

  useLayoutEffect(() => {
    const editor = taRef.current as (HTMLDivElement & {
      value?: string
      selectionStart?: number
      selectionEnd?: number
      setSelectionRange?: (start: number, end: number) => void
    }) | null
    if (!editor) return
    let legacyValue: string | null = null
    if (!Object.getOwnPropertyDescriptor(editor, 'value')) Object.defineProperties(editor, {
      value: {
        configurable: true,
        get: () => {
          if (legacyValue !== null) return legacyValue
          const visible = richEditorVisibleText(editor).replace(/[ \t]{2,}/g, ' ')
          return visible.trim() ? visible : ''
        },
        set: (value: string) => {
          legacyValue = String(value ?? '')
          const end = legacyValue.length
          selectionRangeRef.current = { start: end, end }
        },
      },
      selectionStart: { configurable: true, get: () => selectionRangeRef.current.start },
      selectionEnd: { configurable: true, get: () => selectionRangeRef.current.end },
      setSelectionRange: {
        configurable: true,
        value: (start: number, end: number) => {
          selectionRangeRef.current = { start, end }
          setRichEditorSelection(editor, start, end)
        },
      },
    })
    const handleLegacyChange = () => {
      const nextText = legacyValue ?? richEditorRawText(editor)
      legacyValue = null
      const selection = selectionRangeRef.current
      pendingSelectionRef.current = selection
      setCaretIndex(selection.end)
      setAutocompleteDismissed(null)
      setText(nextText)
    }
    const handleLegacySelect = () => {
      const selection = selectionRangeRef.current
      setCaretIndex(selection.end)
      setAutocompleteDismissed(null)
    }
    editor.addEventListener('change', handleLegacyChange)
    editor.addEventListener('select', handleLegacySelect)
    return () => {
      editor.removeEventListener('change', handleLegacyChange)
      editor.removeEventListener('select', handleLegacySelect)
    }
  }, [])

  useEffect(() => {
    if (initialProjectId !== undefined) setProjectId(initialProjectId)
  }, [initialProjectId])

  useEffect(() => {
    setMode(initialMode ?? 'agent')
    setModeMenu(false)
    setModeSearch('')
  }, [initialMode])

  useEffect(() => {
    if (!focusRequestKey || disabled) return
    taRef.current?.focus()
  }, [disabled, focusRequestKey])

  useEffect(() => {
    if (!draftRequest) return
    setText(draftRequest.text)
    if (draftRequest.mode) {
      setMode(draftRequest.mode)
      onModeChange?.(draftRequest.mode)
    }
    if (draftRequest.projectId !== undefined) {
      setProjectId(draftRequest.projectId)
      onProjectChange?.(draftRequest.projectId)
    }
    setAttachments([])
    setAttachMenu(false)
    setProjectMenu(false)
    setModeMenu(false)
    setPermissionsMenu(false)
    setAttachSearch('')
    setModeSearch('')
    if (draftRequest.attachmentPaths?.length) {
      void registerAttachmentPaths(draftRequest.attachmentPaths, setAttachments)
    }
    window.requestAnimationFrame(() => {
      const ta = taRef.current
      if (!ta) return
      ta.focus()
      const end = draftRequest.text.length
      selectionRangeRef.current = { start: end, end }
      setCaretIndex(end)
      setRichEditorSelection(ta, end)
    })
  // Intentionally keyed by draftRequest.key only — callers bump key to reload.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draftRequest?.key])

  useLayoutEffect(() => {
    if (!attachMenu) return
    const input = attachSearchRef.current
    if (!input) return
    input.focus({ preventScroll: true })
    input.setSelectionRange(input.value.length, input.value.length)
  }, [attachMenu])

  useEffect(() => () => {
    if (!recordingRef.current) return
    recordingRef.current = false
    void stopNativeAudioRecording().catch(() => undefined)
  }, [])

  useEffect(() => {
    if (!recording) return
    const updateDuration = () => {
      setRecordingSeconds(Math.max(0, Math.floor((Date.now() - recordingStartedAtRef.current) / 1000)))
    }
    updateDuration()
    const durationTimer = window.setInterval(updateDuration, 250)
    const levelTimer = window.setInterval(() => {
      void getNativeAudioRecordingLevel()
        .then(level => setRecordingLevel(Math.max(0, Math.min(1, level))))
        .catch(() => setRecordingLevel(0))
    }, 90)
    return () => {
      window.clearInterval(durationTimer)
      window.clearInterval(levelTimer)
    }
  }, [recording])

  const focusRichEditorAt = useCallback((start: number, end = start) => {
    selectionRangeRef.current = { start, end }
    pendingSelectionRef.current = { start, end }
    setCaretIndex(end)
    window.requestAnimationFrame(() => {
      const editor = taRef.current
      if (!editor) return
      editor.focus()
      setRichEditorSelection(editor, start, end)
      pendingSelectionRef.current = null
    })
  }, [])

  const preserveRichEditorSelection = useCallback(() => {
    const editor = taRef.current
    const selection = window.getSelection()
    if (!editor || document.activeElement !== editor || !selection || selection.rangeCount === 0) return false
    const range = selection.getRangeAt(0)
    if (!editor.contains(range.startContainer) || !editor.contains(range.endContainer)) return false
    const rawSelection = readRichEditorSelection(editor)
    selectionRangeRef.current = rawSelection
    setCaretIndex(rawSelection.end)
    return true
  }, [])

  useEffect(() => {
    const preserveSelectionChange = () => {
      preserveRichEditorSelection()
    }
    document.addEventListener('selectionchange', preserveSelectionChange)
    return () => document.removeEventListener('selectionchange', preserveSelectionChange)
  }, [preserveRichEditorSelection])

  const insertCapabilityMention = useCallback((mentionValue: string) => {
    const token = mentionValue.trim()
    const inserted = insertComposerMentionAtSelection(
      text,
      token,
      selectionRangeRef.current.start,
      selectionRangeRef.current.end,
    )
    setText(inserted.text)
    focusRichEditorAt(inserted.caret)
  }, [focusRichEditorAt, text])

  const insertPluginMention = useCallback((pluginId: string) => {
    insertCapabilityMention(`@plugin:${pluginId}`)
  }, [insertCapabilityMention])

  const insertSkillMention = useCallback((skillSlug: string) => {
    insertCapabilityMention(`@skill:${skillSlug}`)
  }, [insertCapabilityMention])

  const insertMcpMention = useCallback((insert: string) => {
    insertCapabilityMention(insert)
  }, [insertCapabilityMention])

  const insertDbMention = useCallback((name: string) => {
    insertMcpMention(`@db:${name}`)
  }, [insertMcpMention])

  const refreshMcpIntegrations = useCallback(() => {
    void Promise.all([
      getIntegrationStatuses().then(items => ({ ok: true as const, items })).catch(error => ({ ok: false as const, error })),
      getMcpServers().then(items => ({ ok: true as const, items })).catch(error => ({ ok: false as const, error })),
      getDbConnections().then(items => ({ ok: true as const, items })).catch(error => ({ ok: false as const, error })),
    ]).then(([statusesResult, serversResult, dbResult]) => {
      const errors: string[] = []
      if (statusesResult.ok) setIntegrationStatuses(statusesResult.items)
      else {
        setIntegrationStatuses([])
        errors.push(errorMessage(statusesResult.error, t('composer.catalogError')))
      }
      if (serversResult.ok) setMcpServers(serversResult.items.filter(server => server.enabled))
      else {
        setMcpServers([])
        errors.push(errorMessage(serversResult.error, t('composer.catalogError')))
      }
      if (dbResult.ok) setDbConnections(dbResult.items.filter(item => item.enabled))
      else {
        setDbConnections([])
        errors.push(errorMessage(dbResult.error, t('composer.catalogError')))
      }
      if (errors.length) setCatalogError(errors[0])
    })
  }, [])

  const addAttachmentPaths = useCallback((paths: string[]) => {
    // Attachments stay plain files — never auto-insert @plugin mentions.
    void registerAttachmentPaths(paths, setAttachments)
  }, [])

  const pasteClipboardAttachments = useCallback(async (clipboardData: DataTransfer | null) => {
    const unique = await collectPasteAttachmentPaths(clipboardData, {
      readClipboardPaths: readClipboardAttachmentPaths,
      writeImage: writeClipboardAttachmentImage,
    })
    if (unique.length > 0) addAttachmentPaths(unique)
    return unique.length > 0
  }, [addAttachmentPaths])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined

    getCurrentWindow()
      .onDragDropEvent(event => {
        if (cancelled) return
        const payload = event.payload
        if (payload.type === 'enter' || payload.type === 'over') {
          setIsDragging(true)
        } else if (payload.type === 'drop') {
          setIsDragging(false)
          dragDepthRef.current = 0
          // Window-level Tauri drops only attach when this composer is mounted
          // (home / chat). Ignore empty path lists from cancelled OS drops.
          if (payload.paths.length > 0) addAttachmentPaths(payload.paths)
        } else {
          setIsDragging(false)
          dragDepthRef.current = 0
        }
      })
      .then(fn => {
        if (cancelled) {
          fn()
          return
        }
        unlisten = fn
      })
      .catch(() => {})

    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [addAttachmentPaths])

  useEffect(() => {
    setCatalogError(null)
    const loadCatalog = () => {
      Promise.all([
        getBobModes().catch(() => BUILTIN_MODES),
        getProjects().catch(() => [] as Project[]),
        getSettings().catch(() => null),
        getSkills().then(items => ({ ok: true as const, items })).catch(error => ({ ok: false as const, error })),
        getPlugins().then(items => ({ ok: true as const, items })).catch(error => ({ ok: false as const, error })),
        getCapabilityPacks().catch(() => [] as InstalledCapabilityPack[]),
      ]).then(([detectedModes, detectedProjects, settings, skillsResult, pluginsResult, detectedPacks]) => {
        if (detectedModes.length) setModes(detectedModes)
        setProjects(detectedProjects.filter(project => !project.archived))
        if (settings?.defaultMode && initialMode === undefined) {
          setMode(current => current === 'agent' ? settings.defaultMode : current)
        }
        if (settings) {
          setRuntimeSettings({
            mcpEnabled: settings.mcpEnabled,
            subagentsEnabled: settings.subagentsEnabled,
          })
          icaPreferredRef.current = settings.agentProvider === 'ica' || !bobSupported
          if (!bobSupported || (icaReadyRef.current && icaPreferredRef.current)) {
            setAgentProvider('ica')
            setMode(current => mappedModeForProvider('ica', current))
          } else {
            setAgentProvider('bob')
            setMode(current => mappedModeForProvider('bob', current))
          }
          setIcaModel(settings.icaDefaultModel ?? '')
          const configuredKind = settings.icaEndpointKind as InferenceKind | undefined
          const allowedKind = configuredKind && supportedInferenceKinds.includes(configuredKind)
            ? configuredKind
            : defaultInferenceKind
          setIcaEndpointKind(allowedKind)
          icaEndpointKindRef.current = allowedKind
          setIcaEffort(settings.icaReasoningEffort === 'low' || settings.icaReasoningEffort === 'high'
            ? settings.icaReasoningEffort
            : 'medium')
          setIcaModels(settings.icaKnownModels ?? [])
        }
        const errors: string[] = []
        if (skillsResult.ok) {
          setSkills(skillsResult.items.filter(skill => skill.enabled))
        } else {
          setSkills([])
          errors.push(errorMessage(skillsResult.error, t('composer.catalogError')))
        }
        if (pluginsResult.ok) {
          setPlugins(pluginsResult.items.filter(plugin => plugin.installState === 'installed'))
        } else {
          setPlugins([])
          errors.push(errorMessage(pluginsResult.error, t('composer.catalogError')))
        }
        setCapabilityPacks(detectedPacks.filter(pack => pack.enabled))
        setCatalogError(errors[0] ?? null)
      })
    }
    loadCatalog()
    refreshMcpIntegrations()
    const onModes = () => { void getBobModes().then(items => { if (items.length) setModes(items) }).catch(() => {}) }
    window.addEventListener('bob-modes-updated', onModes)
    let unlistenPlugins: (() => void) | undefined
    let unlistenPacks: (() => void) | undefined
    void listen<number>('plugins-refreshed', () => {
      void getPlugins()
        .then(items => setPlugins(items.filter(plugin => plugin.installState === 'installed')))
        .catch(() => {})
    }).then(fn => { unlistenPlugins = fn }).catch(() => {})
    void listen<string>('capability-packs-refreshed', () => {
      void getCapabilityPacks()
        .then(items => setCapabilityPacks(items.filter(pack => pack.enabled)))
        .catch(() => {})
    }).then(fn => { unlistenPacks = fn }).catch(() => {})
    return () => {
      window.removeEventListener('bob-modes-updated', onModes)
      unlistenPlugins?.()
      unlistenPacks?.()
    }
  }, [refreshMcpIntegrations])

  useEffect(() => {
    let cancelled = false
    const applyIcaSettings = (settings: {
      agentProvider?: string
      icaEndpointKind?: string
      icaDefaultModel?: string
      icaReasoningEffort?: string
      icaKnownModels?: string[]
    }, options?: { authoritative?: boolean }) => {
      icaPreferredRef.current = settings.agentProvider === 'ica' || !bobSupported
      if ((settings.icaEndpointKind === 'ollama' || settings.icaEndpointKind === 'custom' || settings.icaEndpointKind === 'ica')
        && supportedInferenceKinds.includes(settings.icaEndpointKind)) {
        setIcaEndpointKind(settings.icaEndpointKind)
        icaEndpointKindRef.current = settings.icaEndpointKind
      }
      if (settings.icaDefaultModel !== undefined) {
        if (options?.authoritative || !icaLocalOverrideRef.current) {
          setIcaModel(settings.icaDefaultModel ?? '')
          if (options?.authoritative) icaLocalOverrideRef.current = false
        }
      }
      if (settings.icaReasoningEffort !== undefined) {
        if (options?.authoritative || !icaLocalOverrideRef.current) {
          setIcaEffort(settings.icaReasoningEffort === 'low' || settings.icaReasoningEffort === 'high'
            ? settings.icaReasoningEffort
            : 'medium')
          if (options?.authoritative) icaLocalOverrideRef.current = false
        }
      }
      if (settings.icaKnownModels) setIcaModels(settings.icaKnownModels)
    }
    const syncIcaProvider = () => {
      if (icaReadyRef.current && icaPreferredRef.current) {
        setAgentProvider('ica')
        setMode(current => mappedModeForProvider('ica', current))
        return
      }
      if (!bobSupported) {
        setAgentProvider('ica')
        setMode(current => mappedModeForProvider('ica', current))
        setProviderMenu(false)
        return
      }
      setAgentProvider(prev => {
        if (prev === 'ica') persistComposerRuntime({ agentProvider: 'bob' })
        return 'bob'
      })
      setMode(current => mappedModeForProvider('bob', current))
      setProviderMenu(false)
      setRuntimeMenu(false)
    }
    const refreshIca = (options?: { syncSelection?: boolean }) => {
      if (supportedInferenceKinds.length === 0) {
        setIcaStatuses({})
        icaReadyRef.current = false
        setIcaReady(false)
        setAgentProvider('bob')
        return
      }
      void Promise.all(supportedInferenceKinds.map(async kind =>
        [kind, await getIcaStatus(kind).catch(() => null)] as const,
      ))
        .then(entries => {
          if (cancelled) return
          const statuses = Object.fromEntries(entries.filter(([, status]) => status !== null)) as Partial<Record<InferenceKind, IcaStatus>>
          setIcaStatuses(statuses)
          const status = statuses[icaEndpointKindRef.current]
          const ready = status?.ready === true
          icaReadyRef.current = ready
          setIcaReady(ready)
          setIcaKeyPresent(status?.keyPresent === true)
          if (status?.models?.length) setIcaModels(status.models)
          const syncSelection = options?.syncSelection === true || !icaLocalOverrideRef.current
          if (syncSelection && status?.defaultModel) setIcaModel(status.defaultModel)
          if (syncSelection && (status?.reasoningEffort === 'low' || status?.reasoningEffort === 'high' || status?.reasoningEffort === 'medium')) {
            setIcaEffort(status.reasoningEffort)
          }
          if (syncSelection) icaLocalOverrideRef.current = false
          syncIcaProvider()
        })
        .catch(() => {
          if (cancelled) return
          icaReadyRef.current = false
          setIcaReady(false)
          setIcaKeyPresent(false)
          syncIcaProvider()
        })
    }
    refreshIca({ syncSelection: true })
    const selectionChanged = (payload?: {
      icaDefaultModel?: string
      icaReasoningEffort?: string
    } | null) =>
      payload?.icaDefaultModel !== undefined || payload?.icaReasoningEffort !== undefined
    const onSettings = (event: Event) => {
      const detail = (event as CustomEvent).detail as {
        agentProvider?: string
        icaEndpointKind?: string
        icaDefaultModel?: string
        icaReasoningEffort?: string
        icaKnownModels?: string[]
      } | undefined
      const syncSelection = selectionChanged(detail) || !icaLocalOverrideRef.current
      if (detail) applyIcaSettings(detail, { authoritative: selectionChanged(detail) })
      refreshIca({ syncSelection })
    }
    window.addEventListener('bob-settings-updated', onSettings)
    let unlistenSettings: (() => void) | undefined
    void listen<{
      agentProvider?: string
      icaEndpointKind?: string
      icaDefaultModel?: string
      icaReasoningEffort?: string
    }>('settings-updated', event => {
      const syncSelection = selectionChanged(event.payload) || !icaLocalOverrideRef.current
      if (event.payload) applyIcaSettings(event.payload, { authoritative: selectionChanged(event.payload) })
      refreshIca({ syncSelection })
    }).then(fn => { unlistenSettings = fn }).catch(() => {})
    return () => {
      cancelled = true
      window.removeEventListener('bob-settings-updated', onSettings)
      unlistenSettings?.()
    }
  }, [icaEndpointKind])

  const inferenceProviderName = icaEndpointKind === 'ollama'
    ? t('composer.providerOllama')
    : icaEndpointKind === 'custom'
      ? (() => {
          const url = (icaStatuses.custom?.apiUrl ?? '').replace(/\/+$/, '')
          if (url === 'https://api.openai.com/v1') return t('composer.providerCustomOpenAI')
          if (url === 'https://api.anthropic.com/v1') return t('composer.providerCustomAnthropic')
          return t('composer.providerCustom')
        })()
      : t('composer.providerIca')
  const inferenceProviderDescription = icaEndpointKind === 'ollama'
    ? t('composer.providerOllamaDesc')
    : icaEndpointKind === 'custom'
      ? t('composer.providerCustomDesc')
      : t('composer.providerIcaDesc')

  useEffect(() => {
    let cancelled = false
    let generation = 0
    const refresh = () => {
      const request = ++generation
      void listBobSlashCommands()
        .then(commands => {
          if (!cancelled && request === generation) setSlashCommands(commands)
        })
        .catch(() => {
          if (!cancelled && request === generation) setSlashCommands([])
        })
    }
    refresh()
    window.addEventListener('bob-shell-changed', refresh)
    return () => {
      cancelled = true
      window.removeEventListener('bob-shell-changed', refresh)
    }
  }, [])

  const resizeTextarea = useCallback(() => {
    const ta = taRef.current
    if (!ta) return
    resizeComposerTextarea(ta)
  }, [])

  useLayoutEffect(() => {
    resizeTextarea()
  }, [resizeTextarea, text])

  useEffect(() => {
    window.addEventListener('resize', resizeTextarea)
    return () => window.removeEventListener('resize', resizeTextarea)
  }, [resizeTextarea])

  const closeMenus = useCallback(() => {
    setAttachMenu(false)
    setAttachSearch('')
    setProjectMenu(false)
    setModeMenu(false)
    setModeSearch('')
    setPermissionsMenu(false)
    setProviderMenu(false)
    setRuntimeMenu(false)
    setModelSearch('')
  }, [])

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Element)) return
      if (rootRef.current?.contains(target) || target.closest('[data-composer-popover="true"]')) return
      closeMenus()
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') closeMenus()
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [closeMenus])

  const toggleMenu = (target: 'attach' | 'project' | 'mode' | 'permissions' | 'provider' | 'runtime') => {
    const shouldOpen = target === 'attach'
      ? !attachMenu
      : target === 'project'
        ? !projectMenu
        : target === 'permissions'
          ? !permissionsMenu
          : target === 'provider'
            ? !providerMenu
            : target === 'runtime'
              ? !runtimeMenu
              : !modeMenu
    setAttachMenu(target === 'attach' && shouldOpen)
    setProjectMenu(target === 'project' && shouldOpen)
    setModeMenu(target === 'mode' && shouldOpen)
    setPermissionsMenu(target === 'permissions' && shouldOpen)
    setProviderMenu(target === 'provider' && shouldOpen)
    setRuntimeMenu(target === 'runtime' && shouldOpen)
    if (target !== 'mode' || !shouldOpen) setModeSearch('')
    if (target !== 'runtime' || !shouldOpen) setModelSearch('')
    if (target !== 'attach' || !shouldOpen) setAttachSearch('')
    if (target === 'attach' && shouldOpen) refreshMcpIntegrations()
    if (target === 'runtime' && shouldOpen && icaReady) {
      void listIcaModels()
        .then(models => {
          if (!models.length) return
          setIcaModels(models)
          persistComposerRuntime({ icaKnownModels: models })
        })
        .catch(() => {})
    }
  }

  const handleSend = () => {
    if (!text.trim() || disabled || recording || recordingBusy) return
    const integration = parseIntegrationPrompt(text)
    if (isIntegrationCommand(text) && !integration) {
      setIntegrationError('Commande d’intégration incomplète ou risquée. Utilisez « Connecte API nom https://hôte/chemin » ou « Connecte DB nom sqlite /chemin/absolu ». Saisissez les secrets uniquement dans le menu Intégrations.')
      return
    }
    if (integration) {
      // Keep the draft for review when navigating back; never submit an
      // integration command (or a secret) as a chat message to the LLM.
      navigate('/integrations', { state: integration })
      setIntegrationError('')
      closeMenus()
      return
    }
    if (apiKeyRequired) return
    const prompt = normalizeComposerCapabilityMentions(text, mentionCatalog)
    setIntegrationError('')
    const sendMode = mappedModeForProvider(agentProvider, mode)
    const selectedModel = icaModelRef.current || icaModels[0] || undefined
    const selectedEffort = icaEffortRef.current
    const runtime: ComposerAgentRuntime = icaSelected
      ? {
          agentProvider: 'ica',
          icaEndpointKind,
          icaModel: selectedModel,
          icaReasoningEffort: selectedEffort,
        }
      : { agentProvider: 'bob' }
    if (onSend) {
      onSend(prompt, sendMode, attachments.map(item => item.path), projectId, runtime)
    } else {
      navigate('/chat', { state: { initialPrompt: prompt, mode: sendMode, attachmentPaths: attachments.map(item => item.path), projectId, ...runtime } })
    }
    setText('')
    setAttachments([])
    closeMenus()
  }

  const chooseFiles = async () => {
    setAttachMenu(false)
    const selected = await open({ multiple: true, directory: false, title: t('composer.attachFiles') })
    if (!selected) return
    const paths = Array.isArray(selected) ? selected : [selected]
    addAttachmentPaths(paths)
  }

  const chooseFolder = async () => {
    setAttachMenu(false)
    const selected = await open({ multiple: false, directory: true, title: t('composer.attachFolder') })
    if (typeof selected === 'string') addAttachmentPaths([selected])
  }

  const toggleRecording = async () => {
    if (recordingActionRef.current) return
    recordingActionRef.current = true
    setRecordingBusy(true)
    setRecordingError(null)
    try {
      if (recordingRef.current) {
        const asset = await stopNativeAudioRecording()
        recordingRef.current = false
        setRecording(false)
        setRecordingLevel(0)
        const registered = await registerAttachmentPaths([asset.recordingPath], setAttachments, 'recording')
        if (registered.length > 0) {
          const id = getFileName(asset.recordingPath)
          const token = `@audio:${id}`
          const target = recordingInsertionRef.current ?? selectionRangeRef.current
          const inserted = insertComposerMentionAtSelection(text, token, target.start, target.end)
          setText(inserted.text)
          focusRichEditorAt(inserted.caret)
        }
        recordingInsertionRef.current = null
      } else {
        recordingInsertionRef.current = { ...selectionRangeRef.current }
        await startNativeAudioRecording()
        recordingStartedAtRef.current = Date.now()
        recordingRef.current = true
        setRecordingSeconds(0)
        setRecording(true)
      }
    } catch (error) {
      const message = errorMessage(error)
      setRecordingError(t(recordingRef.current ? 'composer.recordingSaveFailed' : 'composer.recordingStartFailed', { error: message }))
      recordingInsertionRef.current = null
      if (recordingRef.current) {
        recordingRef.current = false
        setRecording(false)
        setRecordingLevel(0)
      }
    } finally {
      recordingActionRef.current = false
      setRecordingBusy(false)
    }
  }

  const toggleDictation = async () => {
    const active = recognitionRef.current
    if (active) {
      recognitionRef.current = null
      setListening(false)
      try { active.stop() } catch { /* the engine may already be stopped */ }
      return
    }
    if (dictationBusy) return
    setDictationBusy(true)
    try {
      const availability = await getVoiceDictationAvailability()
      if (!availability.available) {
        await dialog.alert({
          message: availability.reason === 'requires_app_bundle'
            ? t('composer.dictationRequiresApp')
            : availability.reason === 'missing_usage_description'
              ? t('composer.dictationMissingUsageDescription')
              : t('composer.dictationUnavailable'),
        })
        return
      }
      const permission = await requestVoiceDictationPermission()
      const deniedPane = permission.microphone !== 'authorized' ? 'microphone' : permission.speechRecognition !== 'authorized' ? 'speech' : null
      if (deniedPane) {
        const openSettings = await dialog.confirm({ title: t('composer.voicePermissionTitle'), message: t('composer.voicePermissionDenied'), confirmLabel: deniedPane === 'microphone' ? t('composer.openMicrophoneSettings') : t('composer.openSpeechSettings') })
        if (openSettings) void openMacosPrivacyPane(deniedPane).catch(() => undefined)
        return
      }
      const Recognition = (window as unknown as { SpeechRecognition?: new () => SpeechRecognitionLike; webkitSpeechRecognition?: new () => SpeechRecognitionLike }).SpeechRecognition
        ?? (window as unknown as { webkitSpeechRecognition?: new () => SpeechRecognitionLike }).webkitSpeechRecognition
      if (!Recognition) { await dialog.alert({ message: t('composer.dictationWebkitUnavailable') }); return }
      const recognition = new Recognition()
      recognition.lang = navigator.language || 'fr-FR'
      recognition.interimResults = true
      recognition.continuous = true
      let committed = text
      recognition.onresult = event => {
        let interim = ''
        for (let index = event.resultIndex ?? 0; index < event.results.length; index += 1) {
          const result = event.results[index]
          if (!result) continue
          const value = result[0]?.transcript?.trim()
          if (!value) continue
          if (result.isFinal) committed = `${committed}${committed && !committed.endsWith(' ') ? ' ' : ''}${value}`
          else interim += `${interim ? ' ' : ''}${value}`
        }
        setText(`${committed}${committed && interim ? ' ' : ''}${interim}`)
      }
      recognition.onend = () => { if (recognitionRef.current === recognition) { recognitionRef.current = null; setListening(false) } }
      recognition.onerror = () => undefined
      recognitionRef.current = recognition
      setListening(true)
      recognition.start()
    } catch (error) {
      setListening(false)
      recognitionRef.current = null
      await dialog.alert({ message: t('composer.dictationStartFailed', { error: errorMessage(error) }) })
    } finally { setDictationBusy(false) }
  }

  const selectedProject = projects.find(project => project.id === projectId)
  const allowedSkills = skills
  const allowedPlugins = useMemo(() => {
    return sortPluginsForDisplay(plugins)
  }, [plugins])
  const composerPlugins = useMemo(
    () => preferIcaItems(allowedPlugins, isIcaPlugin, icaSelected),
    [allowedPlugins, icaSelected],
  )
  const composerSkills = useMemo(
    () => preferIcaItems(allowedSkills, isIcaSkill, icaSelected),
    [allowedSkills, icaSelected],
  )
  const mentionCatalog = useMemo<ComposerMentionCatalog>(() => ({
    pluginIds: plugins.flatMap(plugin => {
      const mentionId = pluginMentionId(plugin)
      return mentionId === plugin.id ? [mentionId] : [mentionId, plugin.id]
    }),
    skillSlugs: skills.map(skill => skill.slug),
    agentIds: capabilityPacks.filter(pack => pack.enabled).flatMap(pack => pack.components.filter(component => component.kind === 'agent').map(component => component.id)),
    teamIds: capabilityPacks.filter(pack => pack.enabled).flatMap(pack => pack.components.filter(component => component.kind === 'team').map(component => component.id)),
    workflowIds: capabilityPacks.filter(pack => pack.enabled).flatMap(pack => pack.components.filter(component => component.kind === 'workflow').map(component => component.id)),
  }), [capabilityPacks, plugins, skills])
  const packMentionItems = useMemo(() => capabilityPacks.filter(pack => pack.enabled).flatMap(pack => pack.components
    .filter(component => component.kind === 'agent' || component.kind === 'team' || component.kind === 'workflow')
    .map(component => ({ id: `${component.kind}:${component.id}`, label: component.name, subtitle: `${component.kind} · ${pack.packId} · ${agentProvider === 'bob' ? 'Bob Shell' : 'Agno'}`, insert: `@${component.kind}:${component.id} ` }))), [agentProvider, capabilityPacks])
  const mcpPickerItems = useMemo(() => {
    const connectedIds = new Set(
      integrationStatuses.filter(status => status.connected).map(status => status.integrationId),
    )
    const items: McpPickerItem[] = []
    for (const integration of INTEGRATION_PICKER) {
      if (!connectedIds.has(integration.id)) continue
      const catalog = CATALOG.find(item => item.id === integration.id)
      items.push({
        id: `integration:${integration.id}`,
        name: integration.id === 'outlook-calendar' ? t('integrations.outlookCalendar') : (catalog?.name ?? integration.id),
        description: catalog ? t(catalog.shortKey) : '',
        icon: resolveIntegrationIcon(integration.id),
        insert: `@integration:${integration.id}`,
        kind: 'integration',
      })
    }
    const coveredMcp = new Set<string>(
      INTEGRATION_PICKER
        .filter(integration => connectedIds.has(integration.id))
        .map(integration => integration.mcpName),
    )
    for (const server of mcpServers) {
      if (isPluginManagedMcp(server)) continue
      if (coveredMcp.has(server.name)) continue
      if ((server.raw?.env as Record<string, unknown> | undefined)?.BOB_WORK_API_CREDENTIAL_ONLY === '1') continue
      const api = isApiServer(server)
      items.push({
        id: `${api ? 'api' : 'mcp'}:${server.name}`,
        name: server.name,
        description: api
          ? `REST · ${String((server.raw?.env as Record<string, unknown> | undefined)?.BOB_WORK_API_BASE_URL || '')}`
          : `${server.transport} · ${server.commandOrUrl || t('composer.mcpServerFallback')}`,
        icon: 'plugin',
        insert: `@${api ? 'api' : 'mcp'}:${server.name}`,
        kind: api ? 'api' : 'mcp',
      })
    }
    return items
  }, [integrationStatuses, mcpServers, t])

  const autocompleteQuery = detectAutocompleteQuery(text, caretIndex)
  const mention = autocompleteQuery?.trigger === '@' ? autocompleteQuery.query.toLowerCase() : undefined
  const mentionItems = mention === undefined ? [] : [
    ...composerPlugins.map(plugin => ({ id: `plugin:${pluginMentionId(plugin)}`, label: plugin.name, subtitle: isIcaPlugin(plugin) ? 'ICA' : 'Plugin', insert: `@plugin:${pluginMentionId(plugin)} ` })),
    ...composerSkills.map(skill => ({ id: `skill:${skill.slug}`, label: skill.name, subtitle: isIcaSkill(skill) ? 'ICA' : 'Skill', insert: `@skill:${skill.slug} ` })),
    ...packMentionItems,
    ...mcpPickerItems.map(item => ({ id: item.id, label: item.name, subtitle: item.kind === 'integration' ? t('composer.integrationKind') : item.kind === 'api' ? t('composer.apiKind') : t('composer.mcpKind'), insert: `${item.insert} ` })),
    ...dbConnections.map(item => ({ id: `db:${item.name}`, label: item.name, subtitle: 'DB', insert: `@db:${item.name} ` })),
  ].filter(item => item.label.toLowerCase().includes(mention) || item.id.toLowerCase().includes(mention)).slice(0, 8)

  const autocompleteItems: PromptAutocompleteItem[] = useMemo(() => {
    if (!autocompleteQuery) return []
    if (autocompleteQuery.trigger === '/') {
      const commands = agentProvider === 'bob' && interactiveCommands !== undefined ? interactiveCommands : slashCommands
      return slashCommandsToItems(filterSlashCommands(commands, autocompleteQuery.query)).slice(0, 12)
    }
    return mentionItems.map(item => ({
      id: item.id,
      trigger: '@' as const,
      label: item.label,
      subtitle: item.subtitle,
      insert: item.insert,
    }))
  }, [autocompleteQuery, mentionItems, slashCommands, interactiveCommands, agentProvider])

  useEffect(() => {
    setAutocompleteIndex(0)
  }, [autocompleteQuery?.trigger, autocompleteQuery?.query, autocompleteItems.length])

  const visibleAutocompleteItems = autocompleteDismissed === `${text}:${caretIndex}` ? [] : autocompleteItems

  const insertAutocomplete = (item: PromptAutocompleteItem) => {
    const query = detectAutocompleteQuery(text, caretIndex)
    if (!query) return
    const nextRawText = applyAutocompleteInsert(text, query, item.insert)
    const nextCaretIndex = query.startIndex + item.insert.length
    setAutocompleteDismissed(null)
    setText(nextRawText)
    focusRichEditorAt(nextCaretIndex)
  }
  const selectPlugin = (plugin: Plugin) => {
    insertPluginMention(pluginMentionId(plugin))
    setAttachMenu(false)
    setAttachSearch('')
  }

  const selectSkill = (skill: WorkspaceSkill) => {
    insertSkillMention(skill.slug)
    setAttachMenu(false)
    setAttachSearch('')
  }

  const selectPackMember = (kind: 'agent' | 'team', id: string) => {
    insertMcpMention(`@${kind}:${id}`)
    setAttachMenu(false)
    setAttachSearch('')
  }

  const selectMcpItem = (item: McpPickerItem) => {
    insertMcpMention(item.insert)
    setAttachMenu(false)
    setAttachSearch('')
  }

  const attachQuery = attachSearch.trim().toLocaleLowerCase()

  const visibleSkills = useMemo(() => {
    const filtered = attachQuery
      ? composerSkills.filter(skill =>
          `${skill.name} ${skill.description ?? ''} ${skill.slug}`.toLocaleLowerCase().includes(attachQuery),
        )
      : composerSkills
    return filtered
  }, [composerSkills, attachQuery])

  const visiblePlugins = useMemo(() => {
    if (!attachQuery) return composerPlugins
    return composerPlugins.filter(plugin => `${plugin.name} ${plugin.description ?? ''}`.toLocaleLowerCase().includes(attachQuery))
  }, [composerPlugins, attachQuery])

  const visiblePackMembers = useMemo(() => {
    const members = capabilityPacks
      .filter(pack => pack.enabled)
      .flatMap(pack => pack.components
        .filter(component => component.kind === 'agent' || component.kind === 'team')
        .map(component => ({ ...component, packId: pack.packId })))
    if (!attachQuery) return members
    return members.filter(component =>
      `${component.name} ${component.description ?? ''} ${component.id} ${component.packId}`
        .toLocaleLowerCase()
        .includes(attachQuery),
    )
  }, [attachQuery, capabilityPacks])

  const apiPickerItems = useMemo(
    () => mcpPickerItems.filter(item => item.kind === 'api'),
    [mcpPickerItems],
  )
  const integrationMcpPickerItems = useMemo(
    () => mcpPickerItems.filter(item => item.kind !== 'api'),
    [mcpPickerItems],
  )

  const visibleMcpItems = useMemo(() => {
    if (!attachQuery) return integrationMcpPickerItems
    return integrationMcpPickerItems.filter(item =>
      `${item.name} ${item.description} ${item.insert}`.toLocaleLowerCase().includes(attachQuery),
    )
  }, [attachQuery, integrationMcpPickerItems])

  const visibleApiItems = useMemo(() => {
    if (!attachQuery) return apiPickerItems
    return apiPickerItems.filter(item =>
      `${item.name} ${item.description} ${item.insert}`.toLocaleLowerCase().includes(attachQuery),
    )
  }, [apiPickerItems, attachQuery])

  const visibleDbItems = useMemo(() => {
    if (!attachQuery) return dbConnections
    return dbConnections.filter(item =>
      `${item.name} ${item.engine}`.toLocaleLowerCase().includes(attachQuery),
    )
  }, [attachQuery, dbConnections])

  const filteredModes = useMemo(() => {
    const query = modeSearch.trim().toLowerCase()
    if (!query) return modes
    return modes.filter(item => item.name.toLowerCase().includes(query) || item.slug.includes(query) || item.description?.toLowerCase().includes(query))
  }, [modeSearch, modes])
  const filteredIcaModels = useMemo(() => {
    const query = modelSearch.trim().toLowerCase()
    if (!query) return icaModels
    return icaModels.filter(item => item.toLowerCase().includes(query))
  }, [icaModels, modelSearch])
  const selectProvider = (next: AgentProvider, kind: InferenceKind = icaEndpointKind) => {
    if (next === 'bob' && !bobSupported) return
    if (next === 'ica' && !supportedInferenceKinds.includes(kind)) return
    const status = icaStatuses[kind]
    if (next === 'ica' && !status?.ready) return
    if (next === 'ica' && status) {
      icaEndpointKindRef.current = kind
      setIcaEndpointKind(kind)
      icaReadyRef.current = true
      setIcaReady(true)
      setIcaKeyPresent(status.keyPresent)
      setIcaModels(status.models)
      setIcaModel(status.defaultModel)
      setIcaEffort(status.reasoningEffort === 'low' || status.reasoningEffort === 'high' ? status.reasoningEffort : 'medium')
      icaLocalOverrideRef.current = false
    }
    icaPreferredRef.current = next === 'ica'
    setAgentProvider(next)
    setMode(current => {
      const mapped = mappedModeForProvider(next, current)
      if (mapped !== current) onModeChange?.(mapped)
      return mapped
    })
    if (next === 'ica' && status) {
      const current = peekCachedSettings()
      const save = (settings: NonNullable<typeof current>) => {
        const oldKind = settings.icaEndpointKind ?? 'ica'
        const oldProfile = {
          apiUrl: settings.icaApiUrl,
          defaultModel: settings.icaDefaultModel,
          reasoningEffort: settings.icaReasoningEffort,
          knownModels: settings.icaKnownModels,
          verifiedUrl: settings.icaVerifiedUrl,
        }
        void updateSettings({
          ...settings,
          agentProvider: 'ica',
          icaProfiles: { ...settings.icaProfiles, [oldKind]: oldProfile },
          icaEndpointKind: kind,
          icaApiUrl: status.apiUrl,
          icaVerifiedUrl: status.verifiedUrl ?? '',
          icaDefaultModel: status.defaultModel,
          icaKnownModels: status.models,
          icaReasoningEffort: status.reasoningEffort === 'low' || status.reasoningEffort === 'high' ? status.reasoningEffort : 'medium',
        }).catch(() => undefined)
      }
      if (current) save(current)
      else void getSettings().then(save).catch(() => undefined)
    } else persistComposerRuntime({ agentProvider: next })
    setProviderMenu(false)
  }
  const selectIcaModel = (next: string) => {
    icaLocalOverrideRef.current = true
    setIcaModel(next)
    persistComposerRuntime({ icaDefaultModel: next })
    setModelSearch('')
    setRuntimeMenu(false)
  }
  const selectIcaEffort = (next: IcaEffort) => {
    icaLocalOverrideRef.current = true
    setIcaEffort(next)
    persistComposerRuntime({ icaReasoningEffort: next })
    setRuntimeMenu(false)
  }
  const selectedMode = icaSelected
    ? (agnoComposerMode(mode) === 'auto' ? AGNO_AUTO_MODE : (AGNO_MODES.find(item => item.slug === agnoComposerMode(mode)) ?? AGNO_MODES.find(item => item.slug === 'orchestrator') ?? AGNO_MODES[0]))
    : (modes.find(item => item.slug === mode) ?? BUILTIN_MODES[0])
  // Keep preferences for other modes; the menu and submitted task are scoped
  // separately so visiting Ask does not erase Agent's Edit/Execute selections.
  const visiblePermissionIds = useMemo(
    () => getVisibleTaskPermissions(
      AGENT_MODE_FOR_PERMISSIONS,
      forbiddenTaskPermissionIds({ ...runtimeSettings }),
    ).map(permission => permission.id),
    [runtimeSettings],
  )

  useEffect(() => {
    applyVisiblePermissions(visiblePermissionIds)
  }, [applyVisiblePermissions, visiblePermissionIds])

  const mentionChips = useMemo(() => {
    type Chip = {
      key: string
      kind: 'plugin' | 'skill' | 'agent' | 'team' | 'workflow' | 'integration' | 'api' | 'mcp' | 'db'
      id: string
      name: string
      subtitle: string
      icon: string
    }
    const chips: Chip[] = []
    for (const mention of getActiveComposerMentions(text, mentionCatalog)) {
      if (mention.kind === 'agent' || mention.kind === 'team' || mention.kind === 'workflow') {
        const component = capabilityPacks.flatMap(pack => pack.components).find(item => item.id === mention.id && item.kind === mention.kind)
        if (!component) continue
        const declaredIcon = typeof component.metadata?.icon === 'string' ? component.metadata.icon : undefined
        chips.push({
          key: `${mention.kind}:${mention.id}`,
          kind: mention.kind,
          id: mention.id,
          name: component.name,
          subtitle: mention.kind === 'agent' ? 'Agent' : mention.kind === 'team' ? 'Équipe' : 'Workflow',
          icon: declaredIcon || resolveIconFromText(`${component.id} ${component.name} ${component.description}`),
        })
        continue
      }
      if (mention.kind === 'plugin') {
        const plugin = plugins.find(item => item.id === mention.id || pluginMentionId(item) === mention.id)
        if (!plugin) continue
        const mentionId = pluginMentionId(plugin)
        chips.push({
          key: `plugin:${plugin.id}`,
          kind: 'plugin',
          id: mentionId,
          name: plugin.name,
          subtitle: plugin.manifest && typeof plugin.manifest === 'object' && 'specializedMode' in (plugin.manifest as object)
            ? t('composer.workMode')
            : t('composer.plugins'),
          icon: resolvePluginIcon(plugin),
        })
        continue
      }
      if (mention.kind === 'skill') {
        const skill = skills.find(item => item.slug === mention.id)
        if (!skill) {
          const integration = mcpPickerItems.find(item => item.insert === `@skill:${mention.id}`)
          if (!integration) continue
          chips.push({
            key: `skill:${mention.id}`,
            kind: 'skill',
            id: mention.id,
            name: integration.name,
            subtitle: t('composer.integrationKind'),
            icon: integration.icon,
          })
          continue
        }
        chips.push({
          key: `skill:${skill.slug}`,
          kind: 'skill',
          id: skill.slug,
          name: skill.name,
          subtitle: t('composer.instructionsKind'),
          icon: resolveSkillIcon(skill),
        })
        continue
      }
      if (mention.kind === 'integration') {
        const integration = mcpPickerItems.find(item => item.id === `integration:${mention.id}`)
        if (!integration) continue
        chips.push({
          key: `integration:${mention.id}`,
          kind: 'integration',
          id: mention.id,
          name: integration.name,
          subtitle: t('composer.integrationKind'),
          icon: integration.icon,
        })
        continue
      }
      if (mention.kind === 'api') {
        const api = mcpPickerItems.find(item => item.id === `api:${mention.id}`)
        chips.push({
          key: `api:${mention.id}`,
          kind: 'api',
          id: mention.id,
          name: api?.name ?? mention.id,
          subtitle: t('composer.apiKind'),
          icon: api?.icon ?? 'plugin',
        })
        continue
      }
      if (mention.kind === 'db') {
        const connection = dbConnections.find(item => item.name === mention.id)
        chips.push({
          key: `db:${mention.id}`,
          kind: 'db',
          id: mention.id,
          name: connection?.name ?? mention.id,
          subtitle: 'DB',
          icon: 'plugin',
        })
        continue
      }
      const mcp = mcpPickerItems.find(item => item.insert === `@mcp:${mention.id}` || item.id === `mcp:${mention.id}`)
      chips.push({
        key: `mcp:${mention.id}`,
        kind: 'mcp',
        id: mention.id,
        name: mcp?.name ?? mention.id,
        subtitle: 'MCP',
        icon: mcp?.icon ?? 'plugin',
      })
    }
    return chips
  }, [capabilityPacks, dbConnections, mcpPickerItems, mentionCatalog, plugins, skills, t, text])

  const mentionChipByKey = useMemo(
    () => new Map(mentionChips.map(chip => [`${chip.kind}:${chip.id}`, chip])),
    [mentionChips],
  )
  const recordedAudioAttachments = useMemo(() => attachments.filter(item => item.source === 'recording'), [attachments])
  const uploadedAttachments = useMemo(() => attachments.filter(item => item.source !== 'recording'), [attachments])
  const editorParts = useMemo(() => getComposerContentParts(text, mentionCatalog), [mentionCatalog, text])

  const removeMentionChip = useCallback((kind: 'plugin' | 'skill' | 'agent' | 'team' | 'workflow' | 'integration' | 'api' | 'mcp' | 'db', id: string) => {
    const token = `@${kind}:${id}`
    const tokenIndex = text.indexOf(token)
    const nextText = removeComposerMention(text, kind, id)
    setText(nextText)
    focusRichEditorAt(Math.max(0, Math.min(tokenIndex < 0 ? nextText.length : tokenIndex, nextText.length)))
  }, [focusRichEditorAt, text])

  useLayoutEffect(() => {
    const editor = taRef.current
    if (!editor) return

    const mentionParts = editorParts.filter((part): part is Extract<(typeof editorParts)[number], { type: 'mention' }> => part.type === 'mention')
    const renderedTokens = Array.from(editor.querySelectorAll<HTMLElement>('[data-raw-token]'))
    const renderedStructureMatches = renderedTokens.length === mentionParts.length && mentionParts.every((part, index) => {
      const token = renderedTokens[index]
      if (!token || token.dataset.rawToken !== part.token) return false
      const chip = part.mention.kind === 'audio'
        ? recordedAudioAttachments.find(item => getFileName(item.path) === part.mention.id)
        : mentionChipByKey.get(`${part.mention.kind}:${part.mention.id}`)
      const expectedLabel = part.mention.kind === 'audio'
        ? (chip && 'path' in chip ? getFileName(chip.path) : part.mention.id)
        : (chip && 'name' in chip ? chip.name : humanizeCapabilityId(part.mention.id))
      return token.querySelector('.prompt-capability-token__label')?.textContent === expectedLabel
    })

    // Native editing already produced the correct DOM. Replacing every node on
    // each keystroke invalidates WebKit's live selection and can crash the view.
    if (richEditorRawText(editor) === text && renderedStructureMatches) {
      const pending = pendingSelectionRef.current
      if (pending) {
        setRichEditorSelection(editor, pending.start, pending.end)
        pendingSelectionRef.current = null
      }
      resizeComposerTextarea(editor)
      return
    }
    const fragment = document.createDocumentFragment()

    const appendCapability = ({
      kind,
      id,
      label,
      detail,
      icon,
      rawToken,
      onRemove,
    }: {
      kind: PromptCapabilityKind
      id: string
      label?: string
      detail?: string
      icon?: string
      rawToken: string
      onRemove: () => void
    }) => {
      const displayLabel = label || (kind === 'audio' ? capabilityKindLabel('audio') : humanizeCapabilityId(id))
      const token = document.createElement('span')
      token.className = `prompt-capability-token prompt-capability-token--${kind}`
      token.setAttribute('aria-label', `${capabilityKindLabel(kind)} : ${displayLabel}`)
      token.title = detail || `${capabilityKindLabel(kind)} · ${displayLabel}`
      token.dataset.capabilityKind = kind
      token.dataset.capabilityId = id
      token.dataset.rawToken = rawToken
      token.contentEditable = 'false'
      token.style.color = PROMPT_CAPABILITY_COLORS[kind]

      const presentation = pluginIconPresentation(icon || capabilityIcon(kind, id, displayLabel))
      const iconElement = document.createElement('span')
      iconElement.className = `plugin-icon ${presentation.remote ? 'plugin-icon--remote' : `plugin-icon--${presentation.id}`} plugin-icon--sm prompt-capability-token__icon`
      iconElement.setAttribute('aria-hidden', 'true')
      const image = document.createElement('img')
      image.src = presentation.src
      image.alt = ''
      image.className = 'plugin-icon-image'
      image.draggable = false
      iconElement.append(image)
      token.append(iconElement)

      const labelElement = document.createElement('span')
      labelElement.className = 'prompt-capability-token__label'
      labelElement.textContent = displayLabel
      labelElement.style.color = PROMPT_CAPABILITY_COLORS[kind]
      token.append(labelElement)

      const remove = document.createElement('button')
      remove.type = 'button'
      remove.className = 'prompt-capability-token__remove'
      remove.setAttribute('aria-label', `Retirer ${displayLabel}`)
      remove.textContent = '×'
      remove.addEventListener('mousedown', event => event.preventDefault())
      remove.addEventListener('click', onRemove)
      token.append(remove)
      fragment.append(token)

      // WebKit does not reliably paint a caret directly beside a
      // contenteditable=false element. Keep an editable, zero-width landing
      // point after every capability without adding anything to raw prompt text.
      const caretAnchor = document.createElement('span')
      caretAnchor.className = 'prompt-caret-anchor'
      caretAnchor.dataset.caretAnchor = 'true'
      caretAnchor.setAttribute('aria-hidden', 'true')
      caretAnchor.textContent = '\u200b'
      fragment.append(caretAnchor)
    }

    for (const part of editorParts) {
      if (part.type === 'text') {
        const span = document.createElement('span')
        span.textContent = part.value
        fragment.append(span)
        continue
      }
      if (part.mention.kind === 'audio') {
        const attachment = recordedAudioAttachments.find(item => getFileName(item.path) === part.mention.id)
        appendCapability({
          kind: 'audio',
          id: part.mention.id,
          label: attachment ? getFileName(attachment.path) : part.mention.id,
          detail: t('composer.recordingAttachment'),
          rawToken: part.token,
          onRemove: () => {
            if (attachment) setAttachments(items => items.filter(entry => entry.path !== attachment.path))
            const nextText = removeComposerMention(text, 'audio', part.mention.id)
            setText(nextText)
            focusRichEditorAt(Math.min(part.start, nextText.length))
          },
        })
        continue
      }
      const mention = part.mention as Exclude<typeof part.mention, { kind: 'audio' }>
      const chip = mentionChipByKey.get(`${mention.kind}:${mention.id}`)
      appendCapability({
        kind: mention.kind,
        id: mention.id,
        label: chip?.name,
        detail: chip?.subtitle,
        icon: chip?.icon,
        rawToken: part.token,
        onRemove: () => removeMentionChip(mention.kind, mention.id),
      })
    }

    editor.replaceChildren(fragment)
    const pending = pendingSelectionRef.current
    if (pending) {
      editor.focus({ preventScroll: true })
      setRichEditorSelection(editor, pending.start, pending.end)
      pendingSelectionRef.current = null
    }
    resizeComposerTextarea(editor)
  }, [editorParts, focusRichEditorAt, mentionChipByKey, recordedAudioAttachments, removeMentionChip, t, text])

  return (
    <div ref={rootRef} className="composer-root">
      {visibleAutocompleteItems.length > 0 && (
        <div className="composer-popover" role="listbox" aria-label={t('composer.commandAutocomplete')} style={{ left: 16, right: 16, bottom: 'calc(100% + 8px)' }}>
          <div className="composer-popover-title">{autocompleteQuery?.trigger === '/' ? t('composer.bobCommands') : t('composer.addToPrompt')}</div>
          {visibleAutocompleteItems.map((item, index) => (
            <button
              key={item.id}
              type="button"
              role="option"
              aria-selected={index === autocompleteIndex}
              className={`composer-popover-row${index === autocompleteIndex ? ' selected' : ''}`}
              onMouseDown={event => event.preventDefault()}
              onClick={() => insertAutocomplete(item)}
            >
              <span>{item.label}</span><small>{item.subtitle}</small>
            </button>
          ))}
        </div>
      )}

      <div
        className={`composer ${isDragging ? 'composer-dragging' : ''}`}
        onDragEnter={event => {
          event.preventDefault()
          dragDepthRef.current += 1
          setIsDragging(true)
        }}
        onDragOver={event => {
          event.preventDefault()
          event.dataTransfer.dropEffect = 'copy'
          setIsDragging(true)
        }}
        onDragLeave={event => {
          event.preventDefault()
          dragDepthRef.current = Math.max(0, dragDepthRef.current - 1)
          if (dragDepthRef.current === 0) setIsDragging(false)
        }}
        onDrop={event => {
          event.preventDefault()
          dragDepthRef.current = 0
          setIsDragging(false)
          const files = Array.from(event.dataTransfer.files)
          const paths = files
            .map(file => (file as File & { path?: string }).path)
            .filter((path): path is string => Boolean(path))
          if (paths.length > 0) {
            addAttachmentPaths(paths)
          }
        }}
      >
        {isDragging && (
          <div className="composer-drop-hint" aria-hidden="true">
            <span>{t('composer.dropToAttach')}</span>
          </div>
        )}
        {uploadedAttachments.length > 0 && (
          <>
            <div className="composer-attachments">
              {uploadedAttachments.map(item => (
                <AttachmentPreview
                  key={item.path}
                  path={item.path}
                  isDirectory={item.isDirectory}
                  onRemove={() => setAttachments(items => items.filter(entry => entry.path !== item.path))}
                />
              ))}
            </div>
          </>
        )}
        {recordingError && <p className="composer-recording-error" role="alert">{recordingError}</p>}

        <div
          ref={taRef}
          className="composer-rich-editor composer-textarea"
          role="textbox"
          aria-label={t('composer.promptComponents')}
          aria-multiline="true"
          aria-disabled={disabled || undefined}
          contentEditable={!disabled}
          suppressContentEditableWarning
          data-placeholder={resolvedPlaceholder}
          {...{ placeholder: resolvedPlaceholder, autoComplete: 'off' }}
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          onPointerDown={closeMenus}
          onBeforeInput={event => {
            const nativeEvent = event.nativeEvent as InputEvent
            const inputType = nativeEvent.inputType
            const editor = event.currentTarget
            const selection = readRichEditorSelection(editor)
            let start = selection.start
            let end = selection.end
            let insertedText: string | null = null

            if (inputType === 'insertText' || inputType === 'insertCompositionText' || inputType === 'insertParagraph' || inputType === 'insertLineBreak') {
              // Let WebKit mutate plain text natively. onInput serializes it
              // without rebuilding the contenteditable tree.
              return
            } else if (inputType === 'deleteContentBackward') {
              if (start === end && start > 0) {
                const previousMention = editorParts.find(part => part.type === 'mention' && part.end === start)
                if (!previousMention) return
                start = previousMention.start
              } else {
                return
              }
              insertedText = ''
            } else if (inputType === 'deleteContentForward') {
              if (start === end && end < text.length) {
                const nextMention = editorParts.find(part => part.type === 'mention' && part.start === end)
                if (!nextMention) return
                end = nextMention.end
              } else {
                return
              }
              insertedText = ''
            }

            if (insertedText === null) return
            event.preventDefault()
            const nextText = `${text.slice(0, start)}${insertedText}${text.slice(end)}`
            const nextCaret = start + insertedText.length
            setAutocompleteDismissed(null)
            setText(nextText)
            focusRichEditorAt(nextCaret)
          }}
          onInput={event => {
            const editor = event.currentTarget
            const nextText = richEditorRawText(editor)
            const selection = readRichEditorSelection(editor)
            selectionRangeRef.current = selection
            pendingSelectionRef.current = selection
            setCaretIndex(selection.end)
            setAutocompleteDismissed(null)
            setText(nextText)
          }}
          onChange={event => {
            const editor = event.currentTarget
            const nextText = richEditorRawText(editor)
            const selection = selectionRangeRef.current
            pendingSelectionRef.current = selection
            setCaretIndex(selection.end)
            setAutocompleteDismissed(null)
            setText(nextText)
          }}
          onMouseUp={event => {
            const selection = readRichEditorSelection(event.currentTarget)
            selectionRangeRef.current = selection
            setCaretIndex(selection.end)
          }}
          onSelect={event => {
            const selection = readRichEditorSelection(event.currentTarget)
            selectionRangeRef.current = selection
            setCaretIndex(selection.end)
          }}
          onKeyUp={event => {
            const selection = readRichEditorSelection(event.currentTarget)
            selectionRangeRef.current = selection
            setCaretIndex(selection.end)
          }}
          onPaste={event => {
            const data = event.clipboardData
            if (clipboardLooksLikeAttachments(data)) {
              event.preventDefault()
              void pasteClipboardAttachments(data)
              return
            }
            const plainText = data.getData('text/plain')
            if (plainText) {
              event.preventDefault()
              const selection = readRichEditorSelection(event.currentTarget)
              const nextText = `${text.slice(0, selection.start)}${plainText}${text.slice(selection.end)}`
              const nextCaret = selection.start + plainText.length
              setText(nextText)
              focusRichEditorAt(nextCaret)
            }
            // Finder copies may omit web MIME types — attach without blocking text paste.
            void readClipboardAttachmentPaths()
              .then(paths => { if (paths.length) addAttachmentPaths(paths) })
              .catch(() => undefined)
          }}
          onKeyDown={event => {
            if (visibleAutocompleteItems.length > 0) {
              if (event.key === 'ArrowDown') {
                event.preventDefault()
                setAutocompleteIndex(current => cycleAutocompleteIndex(current, 1, visibleAutocompleteItems.length))
                return
              }
              if (event.key === 'ArrowUp') {
                event.preventDefault()
                setAutocompleteIndex(current => cycleAutocompleteIndex(current, -1, visibleAutocompleteItems.length))
                return
              }
              if (event.key === 'Tab' || event.key === 'Enter') {
                event.preventDefault()
                const selected = visibleAutocompleteItems[autocompleteIndex] ?? visibleAutocompleteItems[0]
                if (selected) insertAutocomplete(selected)
                return
              }
              if (event.key === 'Escape') {
                event.preventDefault()
                event.stopPropagation()
                setAutocompleteDismissed(`${text}:${caretIndex}`)
                return
              }
            }
            if (event.key === 'Enter' && !event.shiftKey) {
              event.preventDefault()
              handleSend()
            }
          }}
        />

        <div className="composer-toolbar">
          <div className="composer-toolbar-start">
          <div>
            <button ref={attachButtonRef} className="icon-btn" title={t('composer.attachFileOrFolder')} aria-haspopup="menu" aria-expanded={attachMenu} onPointerDown={preserveRichEditorSelection} onClick={() => toggleMenu('attach')}>
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
            </button>
            {attachMenu && (
              <ComposerPopover anchorRef={attachButtonRef} ariaLabel={t('composer.attachMenuAria')} className="attach-popover">
                <div className="attach-popover-header">
                  <div className="composer-popover-title">{t('composer.add')}</div>
                  <button type="button" className="composer-popover-row attach-plugin-row" onClick={chooseFiles}>
                    <span className="attach-row-icon" aria-hidden="true">
                      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/></svg>
                    </span>
                    <span className="attach-plugin-copy"><strong>{t('composer.files')}</strong></span>
                  </button>
                  <button type="button" className="composer-popover-row attach-plugin-row" onClick={chooseFolder}>
                    <span className="attach-row-icon" aria-hidden="true">
                      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                    </span>
                    <span className="attach-plugin-copy"><strong>{t('composer.folder')}</strong></span>
                  </button>
                  <input
                    ref={attachSearchRef}
                    autoFocus
                    value={attachSearch}
                    onChange={event => setAttachSearch(event.target.value)}
                    placeholder={t('composer.searchCatalog')}
                    aria-label={t('composer.searchCatalog')}
                    className="popover-search"
                  />
                </div>
                <div className="attach-popover-scroll">
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="agents">{t('composer.agentsAndTeams')}</div>
                  <p className="composer-popover-explanation">{t('composer.agentsExplanation', { runtime: agentProvider === 'bob' ? 'Bob Shell' : 'Agno' })}</p>
                  {visiblePackMembers.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visiblePackMembers.map(component => (
                        <button
                          type="button"
                          className="composer-popover-row attach-plugin-row"
                          key={`${component.kind}:${component.id}`}
                          onClick={() => selectPackMember(component.kind as 'agent' | 'team', component.id)}
                        >
                          <span className="attach-row-icon" aria-hidden="true">
                            <PluginIcon icon="plugin" size="sm" className="attach-plugin-icon" />
                          </span>
                          <span className="attach-plugin-copy">
                            <span className="attach-plugin-title">
                              <span className="catalog-kind-badge catalog-kind-badge--agent">
                                {component.kind === 'agent' ? t('composer.agentKind') : t('composer.teamKind')}
                              </span>
                              <strong>{component.name}</strong>
                              <span className="skill-builtin-badge">{component.packId}</span>
                            </span>
                            <small>{component.description || t('composer.packMemberRuntime', { runtime: agentProvider === 'bob' ? 'Bob Shell' : 'Agno' })}</small>
                          </span>
                          <span className="attach-row-action" aria-hidden="true">+</span>
                        </button>
                      ))}
                    </div>
                  ) : <p className="composer-popover-empty">{t('composer.noAgentMatch')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/plugins', { state: { catalogView: 'packs' } }) }}>{t('composer.manageAgentPacks')}</button>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="plugins">{t('composer.pluginsAndModes')}</div>
                  <p className="composer-popover-explanation">{t('composer.pluginsExplanation')}</p>
                  {catalogError && allowedPlugins.length === 0 ? (
                    <p className="composer-popover-empty">{catalogError}</p>
                  ) : allowedPlugins.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visiblePlugins.length > 0 ? visiblePlugins.map(plugin => {
                        const isWorkMode = plugin.manifest && typeof plugin.manifest === 'object' && 'specializedMode' in (plugin.manifest as object)
                        return (
                          <button type="button" className="composer-popover-row attach-plugin-row" key={plugin.id} onClick={() => selectPlugin(plugin)}>
                            <span className="attach-row-icon">
                              <PluginIcon icon={resolvePluginIcon(plugin)} size="sm" className="attach-plugin-icon" />
                            </span>
                            <span className="attach-plugin-copy">
                              <span className="attach-plugin-title">
                                <span className="catalog-kind-badge catalog-kind-badge--plugin">{isIcaPlugin(plugin) ? t('composer.icaKind') : t('composer.pluginKind')}</span>
                                <strong>{plugin.name}</strong>
                                {isIcaPlugin(plugin) ? <span className="skill-builtin-badge">{t('composer.icaKind')}</span> : isBuiltinPlugin(plugin) ? <span className="skill-builtin-badge">{t('composer.builtin')}</span> : null}
                              </span>
                              <small>{isWorkMode ? t('composer.workMode') : (plugin.description || t('composer.pluginEnabled'))}</small>
                            </span>
                            <span className="attach-row-action" aria-hidden="true">+</span>
                          </button>
                        )
                      }) : <p className="composer-popover-empty">{t('composer.noPluginMatch')}</p>}
                    </div>
                  ) : <p className="composer-popover-empty">{t('composer.noPlugins')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/plugins') }}>{t('composer.managePlugins')}</button>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="skills">{t('composer.skillsInstructions')}</div>
                  <p className="composer-popover-explanation">{t('composer.skillsExplanation')}</p>
                  {catalogError && allowedSkills.length === 0 ? (
                    <p className="composer-popover-empty">{catalogError}</p>
                  ) : allowedSkills.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visibleSkills.length > 0 ? visibleSkills.map(skill => (
                        <button type="button" className="composer-popover-row attach-plugin-row" key={`${skill.scope}:${skill.slug}`} onClick={() => selectSkill(skill)}>
                          <span className="attach-row-icon">
                            <PluginIcon icon={resolveSkillIcon(skill)} size="sm" className="attach-plugin-icon" />
                          </span>
                          <span className="attach-plugin-copy">
                            <span className="attach-plugin-title">
                              <span className="catalog-kind-badge catalog-kind-badge--skill">{isIcaSkill(skill) ? t('composer.icaKind') : t('composer.skillKind')}</span>
                              <strong>{skill.name}</strong>
                              {isIcaSkill(skill) ? <span className="skill-builtin-badge">{t('composer.icaKind')}</span> : isBuiltinSkill(skill) ? <span className="skill-builtin-badge">{t('composer.builtin')}</span> : null}
                            </span>
                            <small>{skill.description || t('composer.skillEnabled')}</small>
                          </span>
                          <span className="attach-row-action" aria-hidden="true">+</span>
                        </button>
                      )) : <p className="composer-popover-empty">{t('composer.noSkillMatch')}</p>}
                    </div>
                  ) : <p className="composer-popover-empty">{t('composer.noSkills')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/skills') }}>{t('composer.manageSkills')}</button>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="integrations">{t('composer.mcpIntegrations')}</div>
                  {integrationMcpPickerItems.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visibleMcpItems.length > 0 ? visibleMcpItems.map(item => (
                        <button type="button" className="composer-popover-row attach-plugin-row" key={item.id} onClick={() => selectMcpItem(item)}>
                          <span className="attach-row-icon">
                            <PluginIcon icon={item.icon} size="sm" className="attach-plugin-icon" />
                          </span>
                          <span className="attach-plugin-copy">
                            <span className="attach-plugin-title">
                              <span className={`catalog-kind-badge catalog-kind-badge--${item.kind}`}>
                                {item.kind === 'integration' ? t('composer.integrationKind') : t('composer.mcpKind')}
                              </span>
                              <strong>{item.name}</strong>
                            </span>
                            <small>{item.kind === 'integration' ? t('composer.connectorLine', { description: item.description }) : item.description}</small>
                          </span>
                          <span className="attach-row-action" aria-hidden="true">+</span>
                        </button>
                      )) : <p className="composer-popover-empty">{t('composer.noMcpMatch')}</p>}
                    </div>
                  ) : <p className="composer-popover-empty">{selectedProject ? t('composer.noMcpConnectedForProject') : t('composer.noMcpConnected')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/integrations') }}>{t('composer.manageIntegrations')}</button>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="apis">{t('composer.apis')}</div>
                  {apiPickerItems.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visibleApiItems.length > 0 ? visibleApiItems.map(item => (
                        <button type="button" className="composer-popover-row attach-plugin-row" key={item.id} onClick={() => selectMcpItem(item)}>
                          <span className="attach-row-icon">
                            <PluginIcon icon={item.icon} size="sm" className="attach-plugin-icon" />
                          </span>
                          <span className="attach-plugin-copy">
                            <span className="attach-plugin-title"><strong>{item.name}</strong></span>
                            <small>{item.description}</small>
                          </span>
                          <span className="attach-row-action" aria-hidden="true">+</span>
                        </button>
                      )) : <p className="composer-popover-empty">{t('composer.noApiMatch')}</p>}
                    </div>
                  ) : <p className="composer-popover-empty">{t('composer.noApis')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/integrations', { state: { tab: 'apis' } }) }}>{t('composer.manageApis')}</button>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title attach-popover-section-title" data-catalog-section="databases">{t('composer.databases')}</div>
                  {dbConnections.length > 0 ? (
                    <div className="attach-plugin-list">
                      {visibleDbItems.length > 0 ? visibleDbItems.map(item => (
                        <button type="button" className="composer-popover-row attach-plugin-row" key={item.id} onClick={() => { insertDbMention(item.name); setAttachMenu(false); setAttachSearch('') }}>
                          <span className="attach-row-icon" aria-hidden="true">
                            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"/><path d="M3 12c0 1.66 4 3 9 3s9-1.34 9-3"/></svg>
                          </span>
                          <span className="attach-plugin-copy">
                            <span className="attach-plugin-title"><strong>{item.name}</strong></span>
                            <small>{engineMeta(item.engine).label}</small>
                          </span>
                          <span className="attach-row-action" aria-hidden="true">+</span>
                        </button>
                      )) : <p className="composer-popover-empty">{t('composer.noDbMatch')}</p>}
                    </div>
                  ) : <p className="composer-popover-empty">{t('composer.noDatabases')}</p>}
                  <button className="composer-popover-manage" onClick={() => { setAttachMenu(false); navigate('/integrations', { state: { tab: 'db' } }) }}>{t('composer.manageDatabases')}</button>
                </div>
              </ComposerPopover>
            )}
          </div>

          <button
            type="button"
            className={`icon-btn ${listening ? 'recording' : ''}`}
            title={t('composer.dictationLabel')}
            aria-label={t('composer.dictationLabel')}
            aria-pressed={listening}
            disabled={dictationBusy || recording}
            onClick={toggleDictation}
          >
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10a7 7 0 0 0 14 0M12 17v5M8 22h8"/></svg>
          </button>

          <button
            type="button"
            className={`icon-btn recording-control ${recording ? 'recording' : ''}`}
            title={recording ? `${t('composer.recordingStopLabel')} · ${formatRecordingDuration(recordingSeconds)}` : t('composer.recordingStartLabel')}
            aria-label={recording ? t('composer.recordingStopLabel') : t('composer.recordingStartLabel')}
            aria-pressed={recording}
            disabled={recordingBusy}
            onPointerDown={() => {
              if (preserveRichEditorSelection()) recordingInsertionRef.current = { ...selectionRangeRef.current }
            }}
            onClick={toggleRecording}
          >
            {recording ? (
              <span className="live-audio-meter" aria-hidden="true">
                {[0.45, 0.75, 1, 0.62].map((weight, index) => (
                  <span
                    className="live-audio-meter__bar"
                    key={index}
                    style={{ height: `${3 + Math.round(recordingLevel * weight * 11)}px` }}
                  />
                ))}
                <span className="live-audio-meter__stop" />
              </span>
            ) : (
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><circle cx="12" cy="12" r="6" fill="currentColor" stroke="currentColor"/></svg>
            )}
          </button>
          {recording && <span className="composer-recording-duration" aria-live="off">{formatRecordingDuration(recordingSeconds)}</span>}

          {showProjectPill && (
            <div className="composer-toolbar-control">
              <button
                ref={projectButtonRef}
                className="composer-pill composer-pill-project"
                aria-haspopup="menu"
                aria-expanded={projectMenu}
                aria-label={selectedProject?.name ?? 'Projet'}
                onClick={() => toggleMenu('project')}
              >
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" aria-hidden="true"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                <span className="composer-pill-label">{selectedProject?.name ?? 'Projet'}</span>
                <span aria-hidden="true">⌄</span>
              </button>
              {projectMenu && (
                <ComposerPopover anchorRef={projectButtonRef} ariaLabel="Choisir un projet" className="project-popover">
                  <button className="composer-popover-row" onClick={() => { setProjectId(undefined); onProjectChange?.(undefined); setProjectMenu(false) }}>
                    <span className="composer-project-option"><NoProjectIcon />{t('composer.noProject')}</span>
                  </button>
                  {projects.map(project => <button className="composer-popover-row" key={project.id} onClick={() => { setProjectId(project.id); onProjectChange?.(project.id); if (project.defaultMode) { const nextMode = mappedModeForProvider(agentProvider, project.defaultMode); setMode(nextMode); onModeChange?.(nextMode) } setProjectMenu(false) }}>{project.name}</button>)}
                </ComposerPopover>
              )}
            </div>
          )}
          </div>

          <div className="composer-toolbar-end" key={toolbarEpoch ?? 'composer-toolbar-end'}>
          {/* Order: Provider (left) → Model source → Agno modes → Permissions (right) → Send */}
          {supportedAgentSources.length > 1 && Object.values(icaStatuses).some(status => status?.ready) && (
          <div className="composer-toolbar-control">
            <button
              ref={providerButtonRef}
              className={`composer-pill composer-provider-pill${agentProvider === 'ica' ? ' is-ica' : ''}`}
              aria-haspopup="menu"
              aria-expanded={providerMenu}
              aria-label={providerMenuTitle}
              onClick={() => toggleMenu('provider')}
            >
              {agentProvider === 'ica' ? inferenceProviderName : t('composer.providerBob')}
              <span aria-hidden="true">⌄</span>
            </button>
            {providerMenu && (
              <ComposerPopover
                anchorRef={providerButtonRef}
                align="end"
                ariaLabel={providerMenuTitle}
                className="mode-popover"
              >
                <div className="composer-popover-title">{providerMenuTitle}</div>
                {bobSupported && (
                <button
                  className={`composer-popover-row mode-row ${agentProvider === 'bob' ? 'selected' : ''}`}
                  onClick={() => selectProvider('bob')}
                >
                  <span>
                    <strong>{t('composer.providerBob')}</strong>
                    <small>{t('composer.providerBobDesc')}</small>
                  </span>
                  {agentProvider === 'bob' && <span>✓</span>}
                </button>
                )}
                {supportedInferenceKinds.map(kind => (
                  <button
                    key={kind}
                    className={`composer-popover-row mode-row ${agentProvider === 'ica' && icaEndpointKind === kind ? 'selected' : ''}`}
                    disabled={!icaStatuses[kind]?.ready}
                    onClick={() => selectProvider('ica', kind)}
                  >
                    <span>
                      <strong>{t(kind === 'ica' ? 'composer.providerIca' : kind === 'ollama' ? 'composer.providerOllama' : 'composer.providerCustom')}</strong>
                      <small>{t(kind === 'ica' ? 'composer.providerIcaDesc' : kind === 'ollama' ? 'composer.providerOllamaDesc' : 'composer.providerCustomDesc')}</small>
                    </span>
                    {agentProvider === 'ica' && icaEndpointKind === kind && <span>✓</span>}
                  </button>
                ))}
              </ComposerPopover>
            )}
          </div>
          )}

          {icaSelected && (
            <div className="composer-toolbar-control">
              <button
                ref={modelButtonRef}
                className="composer-pill composer-pill-runtime"
                aria-haspopup="menu"
                aria-expanded={runtimeMenu}
                aria-label={t('composer.icaRuntime')}
                onClick={() => toggleMenu('runtime')}
                title={icaModel ? `${icaModel} · ${icaEffort}` : t('composer.icaRuntime')}
              >
                <span className="composer-pill-label">
                  {icaModel ? shortIcaModelId(icaModel) : t('composer.icaModels')}
                </span>
                <span className="composer-pill-effort" aria-hidden="true">{icaEffort}</span>
                <span aria-hidden="true">⌄</span>
              </button>
              {runtimeMenu && (
                <ComposerPopover anchorRef={modelButtonRef} align="end" ariaLabel={t('composer.icaRuntime')} className="mode-popover">
                  <div className="composer-popover-title">{t('composer.icaModels')}</div>
                  <input autoFocus value={modelSearch} onChange={event => setModelSearch(event.target.value)} placeholder={t('composer.searchModel')} className="popover-search" />
                  <div className="mode-popover-list">
                    {filteredIcaModels.map(item => (
                      <button className={`composer-popover-row mode-row ${item === icaModel ? 'selected' : ''}`} key={item} onClick={() => selectIcaModel(item)}>
                        <span><strong>{shortIcaModelId(item)}</strong><small>{item}</small></span>
                        {item === icaModel && <span>✓</span>}
                      </button>
                    ))}
                    {filteredIcaModels.length === 0 && (
                      <p className="composer-popover-empty">{t('composer.icaNoModels')}</p>
                    )}
                  </div>
                  <div className="composer-popover-separator" />
                  <div className="composer-popover-title">{t('composer.icaReasoning')}</div>
                  {ICA_EFFORTS.map(item => (
                    <button className={`composer-popover-row mode-row ${item === icaEffort ? 'selected' : ''}`} key={item} onClick={() => selectIcaEffort(item)}>
                      <span><strong>{item}</strong></span>
                      {item === icaEffort && <span>✓</span>}
                    </button>
                  ))}
                  <button className="composer-popover-manage" onClick={() => { setRuntimeMenu(false); navigate('/settings', { state: { tab: 'ica' } }) }}>{t('composer.icaOpenSettings')}</button>
                </ComposerPopover>
              )}
            </div>
          )}

          {showModePill && !icaSelected && (
            <div className="composer-toolbar-control">
              <button ref={modeButtonRef} className="composer-pill" aria-label={`${t('composer.bobModes')} : ${selectedMode.name}`} aria-haspopup="menu" aria-expanded={modeMenu} onClick={() => toggleMenu('mode')}>{selectedMode.name}<span aria-hidden="true">⌄</span></button>
              {modeMenu && (
                <ComposerPopover anchorRef={modeButtonRef} align="end" ariaLabel={t('composer.bobModes')} className="mode-popover">
                  <div className="composer-popover-title">{t('composer.bobModes')}</div>
                  <input autoFocus value={modeSearch} onChange={event => setModeSearch(event.target.value)} placeholder={t('composer.searchMode')} className="popover-search" />
                  <div className="mode-popover-list">
                    {filteredModes.map(item => (
                      <button className={`composer-popover-row mode-row ${item.slug === mode ? 'selected' : ''}`} key={item.slug} onClick={() => { setMode(item.slug); onModeChange?.(item.slug); setModeMenu(false); setModeSearch('') }}>
                        <span><strong>{item.name}</strong><small>{item.description ?? item.slug}</small></span>
                        {item.slug === mode && <span>✓</span>}
                      </button>
                    ))}
                  </div>
                </ComposerPopover>
              )}
            </div>
          )}

          {showModePill && icaSelected && (
            <div className="composer-toolbar-control">
              <button ref={modeButtonRef} className="composer-pill" aria-label={`${t('composer.icaModes')} : ${selectedMode.name}`} aria-haspopup="menu" aria-expanded={modeMenu} onClick={() => toggleMenu('mode')}>{selectedMode.name}<span aria-hidden="true">⌄</span></button>
              {modeMenu && (
                <ComposerPopover anchorRef={modeButtonRef} align="end" ariaLabel={t('composer.icaModes')} className="mode-popover">
                  <div className="composer-popover-title">{t('composer.icaModes')}</div>
                  <div className="mode-popover-list">
                    <button className={`composer-popover-row mode-row ${mode === 'auto' ? 'selected' : ''}`} onClick={() => { setMode('auto'); onModeChange?.('auto'); setModeMenu(false) }}>
                      <span><strong>{t('composer.autoMode')}</strong><small>{t('composer.autoModeDesc')}</small></span>
                      {mode === 'auto' && <span>✓</span>}
                    </button>
                    {AGNO_MODES.map(item => (
                      <button className={`composer-popover-row mode-row ${item.slug === selectedMode.slug ? 'selected' : ''}`} key={item.slug} onClick={() => { setMode(item.slug); onModeChange?.(item.slug); setModeMenu(false) }}>
                        <span><strong>{item.name}</strong><small>{t(`modes.agno_${item.slug}Desc`)}</small></span>
                        {item.slug === selectedMode.slug && <span>✓</span>}
                      </button>
                    ))}
                  </div>
                </ComposerPopover>
              )}
            </div>
          )}

          {showPermissionsPill && showModePill && (
            <div className="composer-toolbar-control">
              <button
                ref={permissionsButtonRef}
                className="composer-pill composer-permissions-pill"
                aria-haspopup="menu"
                aria-expanded={permissionsMenu}
                aria-label={t('composer.permissions.title')}
                onClick={() => toggleMenu('permissions')}
              >
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" aria-hidden="true">
                  <path d="M12 3l8 4v5c0 5-3.5 8.5-8 9-4.5-.5-8-4-8-9V7l8-4z" />
                </svg>
                {t('composer.permissions.pill')}
                <span aria-hidden="true">⌄</span>
              </button>
              {permissionsMenu && (
                <ComposerPopover
                  anchorRef={permissionsButtonRef}
                  align="end"
                  ariaLabel={t('composer.permissions.title')}
                  className="permissions-popover-shell"
                >
                  <ComposerPermissionsMenu
                    selectedMode={selectedMode}
                    mcpEnabled={runtimeSettings.mcpEnabled}
                    subagentsEnabled={runtimeSettings.subagentsEnabled}
                  />
                </ComposerPopover>
              )}
            </div>
          )}

          {busy && onStop && (
            <button className="composer-stop-btn" onClick={onStop} title={t('composer.stopActive')} aria-label={t('composer.stopActive')}><svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><rect x="4" y="4" width="16" height="16" rx="2"/></svg></button>
          )}
          <button
            className={`send-btn ${busy && !queueEditActive ? 'queue-send-btn' : ''}`}
            disabled={!text.trim() || !!disabled || recording || recordingBusy || (apiKeyRequired && !isIntegrationCommand(text))}
            onClick={handleSend}
            title={
              queueEditActive
                ? t('composer.updateQueuedPrompt')
                : busy
                  ? `Ajouter à la file${queueCount ? ` (${queueCount} en attente)` : ''}`
                  : 'Envoyer'
            }
            aria-label={
              queueEditActive
                ? t('composer.updateQueuedPrompt')
                : busy
                  ? 'Ajouter le prompt à la file'
                  : t('composer.send')
            }
          >
            {queueEditActive ? (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>
            ) : busy ? (
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2"><path d="M4 6h10M4 12h7M4 18h5"/><path d="M17 11v8M13 15h8"/></svg>
            ) : (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5"><line x1="22" y1="2" x2="11" y2="13"/><polygon points="22 2 15 22 11 13 2 9 22 2"/></svg>
            )}
          </button>
          </div>
        </div>
      </div>
      {integrationError && <p className="composer-auth-hint" role="alert">{integrationError}</p>}
      {apiKeyRequired && (
        <p className="composer-auth-hint" role="alert">
          {t('composer.apiKeyRequired')}{' '}
          <button
            type="button"
            className="composer-auth-hint-link"
            onClick={() => navigate('/settings', { state: { tab: agentProvider === 'ica' ? 'ica' : 'bob' } })}
          >
            {agentProvider === 'ica' ? t('composer.apiKeyRequiredLinkIca') : t('composer.apiKeyRequiredLink')}
          </button>
        </p>
      )}
    </div>
  )
}

function ComposerPopover({
  anchorRef, align = 'start', ariaLabel, className = '', children,
}: {
  anchorRef: React.RefObject<HTMLElement | null>
  align?: 'start' | 'end'
  ariaLabel: string
  className?: string
  children: React.ReactNode
}) {
  const popoverRef = useRef<HTMLDivElement>(null)
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null)

  useLayoutEffect(() => {
    const updatePosition = () => {
      const anchor = anchorRef.current
      const popover = popoverRef.current
      if (!anchor || !popover) return

      const gap = 8
      const viewportPadding = 12
      const anchorRect = anchor.getBoundingClientRect()
      const popoverRect = popover.getBoundingClientRect()
      let top = anchorRect.top - popoverRect.height - gap
      if (top < viewportPadding) top = Math.min(anchorRect.bottom + gap, window.innerHeight - popoverRect.height - viewportPadding)

      let left = align === 'end' ? anchorRect.right - popoverRect.width : anchorRect.left
      left = Math.max(viewportPadding, Math.min(left, window.innerWidth - popoverRect.width - viewportPadding))
      setPosition({ top: Math.max(viewportPadding, top), left })
    }

    updatePosition()
    window.addEventListener('resize', updatePosition)
    window.addEventListener('scroll', updatePosition, true)
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(updatePosition)
    if (anchorRef.current) observer?.observe(anchorRef.current)
    if (popoverRef.current) observer?.observe(popoverRef.current)
    return () => {
      window.removeEventListener('resize', updatePosition)
      window.removeEventListener('scroll', updatePosition, true)
      observer?.disconnect()
    }
  }, [align, anchorRef])

  return createPortal(
    <div
      ref={popoverRef}
      role="menu"
      aria-label={ariaLabel}
      data-composer-popover="true"
      className={`composer-popover composer-floating-popover ${className}`}
      style={{ top: position?.top ?? 0, left: position?.left ?? 0, visibility: position ? 'visible' : 'hidden' }}
    >
      {children}
    </div>,
    document.body,
  )
}
