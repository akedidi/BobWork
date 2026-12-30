
import { MutableRefObject } from 'react';
import { getMessages, getTaskDetail, registerExternalArtifact } from './ipc';
import type { FileChange, MessageAttachment, MessageSource, TaskDetail } from '@bob-work/shared-types';
import type { ChromeSnapshot } from './chromeSnapshot';
import { AUTO_PREVIEW_EXT, INLINE_IMAGE_EXT } from "../constants/fileTypes"
import { extractLocalFilePaths, fileNameFromPath, normalizeLocalFilePathKey, preferAbsoluteLocalPath } from './localFilePaths';
import { isActiveTaskState, latestActiveTaskForConversation } from './activeTasks';
import { getActiveLocale } from '../i18n';
import { translate } from '../i18n/translate';


export function sourcesFromLocalPaths(content: string): MessageSource[] {
  return extractLocalFilePaths(content).map(path => ({
    id: path,
    title: fileNameFromPath(path),
    path,
  }))
}

export function mergeMessageSources(...groups: (MessageSource[] | undefined)[]): MessageSource[] {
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

export async function registerMessageArtifacts(
  messages: any[], // simplified type for now
  conversationId: string,
): Promise<void> {
  const registrations: Promise<unknown>[] = []
  for (const message of messages) {
    if (message.author === 'user') continue
    const paths = new Set([
      ...extractLocalFilePaths(message.content),
      ...(message.sources ?? []).map((source: any) => source.path).filter((path: any): path is string => !!path),
    ])
    for (const path of paths) {
      registrations.push(registerExternalArtifact(path, conversationId))
    }
  }
  await Promise.allSettled(registrations)
}

export function applyActiveTaskForConversation(
  conversationId: string,
  allTasks: any[],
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

export interface Msg {
  id: string
  role: 'user' | 'assistant'
  content: string
  ts: string
  state: 'sent' | 'streaming' | 'done' | 'error'
  error?: string
  persisted?: boolean
  attachments?: MessageAttachment[]
  sources?: MessageSource[]
  snapshots?: ChromeSnapshot[]
  fileChanges?: FileChange[]
  activities?: BobActivityEvent[]
  conversationId?: string
}

export function isToday(date: Date, reference = new Date()) {
  return date.getFullYear() === reference.getFullYear()
    && date.getMonth() === reference.getMonth()
    && date.getDate() === reference.getDate()
}

export function mergeVisibleMessages(messages: Msg[], optimisticUserTurns: Msg[]): Msg[] {
  const visible = [...messages]
  for (const optimistic of optimisticUserTurns) {
    const optimisticTime = Date.parse(optimistic.ts)
    const alreadyVisible = visible.some(message => {
      if (message.id === optimistic.id) return true
      if (message.role !== 'user' || message.content !== optimistic.content) return false
      const messageTime = Date.parse(message.ts)
      return Number.isFinite(messageTime)
        && Number.isFinite(optimisticTime)
        && Math.abs(messageTime - optimisticTime) < 2_000
    })
    if (!alreadyVisible) visible.push(optimistic)
  }
  return visible.sort((left, right) => Date.parse(left.ts) - Date.parse(right.ts))
}

export function messagesAfterSendFailure(
  messages: Msg[],
  userTurn: Msg,
  errorContent: string,
  errorId: string,
  errorTimestamp: string,
): Msg[] {
  let userTurnUpdated = false
  const withoutDuplicateErrors = messages
    .filter(message => !(message.role === 'assistant' && message.state === 'error' && message.content === errorContent))
    .map(message => {
      if (message.id !== userTurn.id) return message
      userTurnUpdated = true
      return { ...message, persisted: true }
    })
  return [
    ...withoutDuplicateErrors,
    ...(userTurnUpdated ? [] : [{ ...userTurn, persisted: true }]),
    { id: errorId, role: 'assistant', content: errorContent, ts: errorTimestamp, state: 'error' },
  ]
}

export function retainTransientSendErrors(loaded: Msg[], current: Msg[]): Msg[] {
  const transientErrors = current.filter(message =>
    message.role === 'assistant'
    && message.state === 'error'
    && !loaded.some(persisted => persisted.id === message.id || persisted.content === message.content))
  return [...loaded, ...transientErrors]
    .sort((left, right) => Date.parse(left.ts) - Date.parse(right.ts))
}

/** Keep internal supervisor names and verdicts out of user-facing chat history. */
export function sanitizeAssistantContent(content: string): string {
  const value = content.trim()
  if (!value) return value

  // Providers can occasionally shorten the protocol tag to `<b-result>`.
  // Both forms are internal machine envelopes and must stay out of the UI.
  const withoutMachinePayload = value.replace(/\\?<(?:bob|b)-result>[\s\S]*$/i, '').trim()
  const withoutRuntimeWrapper = withoutMachinePayload.replace(/^Bob execution failed:\s*/i, '')
  if (/^GoalEvaluator a refusé la clôture\s*\([^)]+\)\s*:/i.test(withoutRuntimeWrapper)) {
    return 'La tâche n’a pas pu être finalisée correctement.'
  }
  return withoutRuntimeWrapper
}

/**
 * A resumed task can finish one attempt and immediately start another without
 * creating a second user turn. Render that lifecycle as one assistant answer:
 * the latest attempt replaces the preceding assistant bubble. While the retry
 * has not streamed text yet, hide the stale terminal bubble so the single live
 * working indicator occupies its place.
 */
export function collapseAssistantRetries(messages: Msg[], running: boolean, preserveIndependentReplies = false): Msg[] {
  // Proactive owner chats receive independent delegated results without an
  // intervening user turn. Neither adjacency nor a running foreground turn
  // makes those durable replies superseded retries.
  if (preserveIndependentReplies) return messages
  const collapsed: Msg[] = []
  for (const message of messages) {
    const previous = collapsed[collapsed.length - 1]
    if (message.role === 'assistant' && previous?.role === 'assistant') {
      collapsed[collapsed.length - 1] = message
    } else {
      collapsed.push(message)
    }
  }
  const latest = collapsed[collapsed.length - 1]
  if (running && latest?.role === 'assistant' && latest.state !== 'streaming') {
    collapsed.pop()
  }
  return collapsed
}

export interface BobTokenEvent {
  sessionId: string
  conversationId: string
  chunk: string
  isFinal: boolean
  eventType: 'text' | 'token' | 'tool_use' | 'step' | 'thought' | 'error'
  taskId?: string
}

export interface BobSessionDoneEvent {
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
  agentProvider?: 'bob' | 'ica' | string
}

export interface BobActivityEvent {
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

export interface QueuedPrompt {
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

export { normalizeAssistantMarkdown } from '@bob-work/chat-display'
