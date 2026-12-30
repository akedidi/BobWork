import type { ExecutionPlan, AgentResult } from './quality'
import type { MobileTurn, SessionPolicy, SessionMetrics } from './session'
import type { ExtensionRuntime } from './extensions'
import type { ActivityEvent } from '../activity'

export type AgentMode = 'agent' | 'ask' | 'plan'

export interface MobileProject {
  id: string
  name: string
  description: string
  instructions: string
  color: string
  defaultMode: AgentMode
  sessionPolicy?: SessionPolicy
  memory?: { enabled: boolean; text: string }
  createdAt: string
  updatedAt: string
}

export interface MobileAgentConfig {
  provider?: 'bob' | 'ica'
  gatewayUrl: string
  apiKey: string
  model: string
  teamId: string
  instanceId: string
}

export interface ToolCall {
  id: string
  type: 'function'
  function: { name: string; arguments: string }
}

export interface AgentMessage {
  role: 'system' | 'user' | 'assistant' | 'tool'
  content: string | null
  tool_calls?: ToolCall[]
  tool_call_id?: string
  attachments?: AgentAttachment[]
  interrupted?: boolean
  userText?: string
}

export interface AgentAttachment {
  id: string
  name: string
  path: string
  kind: 'image' | 'document'
  mimeType: string
  size: number
  originalPath?: string
  truncated?: boolean
}

export interface AgentUsage {
  promptTokens: number
  completionTokens: number
  reported?: boolean
  cost?: number
  currency?: string
  durationMs?: number
}

export type AgentErrorCode = 'invalid-config' | 'authentication' | 'gateway-blocked' | 'forbidden' | 'quota' | 'rate-limit' | 'network' | 'timeout' | 'invalid-response' | 'invalid-request' | 'profile-unavailable' | 'cancelled' | 'turn-limit' | 'context-limit' | 'output-limit' | 'storage' | 'extension-unavailable' | 'tool-loop'

export interface MobileConversation {
  id: string
  projectId?: string
  title: string
  createdAt: string
  updatedAt: string
  mode: AgentMode
  messages: AgentMessage[]
  activity?: ActivityEvent[]
  state: 'idle' | 'running' | 'completed' | 'interrupted' | 'failed'
  error?: AgentErrorCode
  interruptionReason?: 'background' | 'restart' | 'network' | 'user'
  streamDraft?: { content: string; messageIndex: number }
  usage: AgentUsage
  pinned?: boolean
  archived?: boolean
  turns?: MobileTurn[]
  lifecycleRuns?: Record<string, string>
  metrics?: SessionMetrics[]
  sessionPolicy?: SessionPolicy
  extensionCatalog?: Record<string, string>
  executionPlan?: ExecutionPlan
  result?: AgentResult
  contextSummary?: string
  contextFrom?: number
}

export interface AgentTool {
  type: 'function'
  function: { name: string; description: string; parameters: Record<string, unknown> }
}

export interface Completion {
  message: AgentMessage
  usage: AgentUsage
  finishReason: string | null
}

export interface AgentClient {
  complete(messages: AgentMessage[], tools: AgentTool[], signal: AbortSignal, onText: (text: string) => void): Promise<Completion>
}

export interface WorkspaceFile { name: string; directory: boolean; size?: number }

export interface Workspace {
  list(path: string): Promise<WorkspaceFile[]>
  read(path: string): Promise<string>
  write(path: string, content: string): Promise<void>
  remove?(path: string): Promise<void>
}

export interface ToolApproval { name: string; path: string; content: string }

export interface AgentEnvironment {
  workspace: Workspace
  approve: (request: ToolApproval, signal: AbortSignal) => Promise<boolean>
  now?: () => Date
  policy?: SessionPolicy
  registerActivityReporter?: (report: (eventType: string, content: string) => void) => void
  prepareExtensions?: (prompt: string, mode: AgentMode, signal: AbortSignal) => Promise<ExtensionRuntime>
}

export function newId(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`
}

export function newConversation(mode: AgentMode = 'agent', projectId?: string): MobileConversation {
  const now = new Date().toISOString()
  return { id: newId(), ...(projectId ? { projectId } : {}), title: '', createdAt: now, updatedAt: now, mode, messages: [], state: 'idle', usage: { promptTokens: 0, completionTokens: 0 } }
}
