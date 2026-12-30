import { parsePlan } from './quality.ts'
import { validSessionState } from './session.ts'
import { recoverConversation } from './engine.ts'
import { MobileAgentError } from './client.ts'
import type { AgentAttachment, MobileConversation, MobileProject } from './types.ts'
import { validProject } from './projects.ts'
import { workspacePath } from './tools.ts'

export interface HistoryFiles { read(name: string): Promise<string | null>; write(name: string, content: string): Promise<void> }

interface Journal { version: 1; revision: number; conversations: MobileConversation[]; projects?: MobileProject[] }

export function validAttachment(value: unknown): value is AgentAttachment {
  if (!value || typeof value !== 'object') return false
  const a = value as AgentAttachment
  if (typeof a.id !== 'string' || typeof a.name !== 'string' || !['image', 'document'].includes(a.kind) || typeof a.mimeType !== 'string' || !Number.isFinite(a.size) || a.size < 0 || a.size > 20 * 1024 * 1024) return false
  try { workspacePath(a.path); if (a.originalPath !== undefined) workspacePath(a.originalPath) } catch { return false }
  return a.kind !== 'image' || ['image/jpeg', 'image/png', 'image/webp'].includes(a.mimeType)
}

export function validConversation(value: unknown): value is MobileConversation {
  if (!value || typeof value !== 'object') return false
  const c = value as MobileConversation
  return typeof c.id === 'string' && /^[a-z0-9-]{1,80}$/.test(c.id) && typeof c.title === 'string'
    && (c.projectId === undefined || (typeof c.projectId === 'string' && /^[a-z0-9-]{1,80}$/.test(c.projectId)))
    && typeof c.createdAt === 'string' && typeof c.updatedAt === 'string' && ['agent', 'ask', 'plan'].includes(c.mode)
    && ['idle', 'running', 'completed', 'interrupted', 'failed'].includes(c.state)
    && (c.interruptionReason === undefined || ['background','restart','network','user'].includes(c.interruptionReason))
    && (c.streamDraft === undefined || (!!c.streamDraft && typeof c.streamDraft.content === 'string' && c.streamDraft.content.length <= 240000 && Number.isInteger(c.streamDraft.messageIndex) && c.streamDraft.messageIndex >= 0 && c.streamDraft.messageIndex < c.messages.length))
    && !!c.usage && Number.isFinite(c.usage.promptTokens) && Number.isFinite(c.usage.completionTokens)
    && (c.pinned === undefined || typeof c.pinned === 'boolean') && (c.archived === undefined || typeof c.archived === 'boolean')
    && Array.isArray(c.messages)
    && (c.activity === undefined || (Array.isArray(c.activity) && c.activity.every(event => event && typeof event.id === 'string' && typeof event.eventType === 'string'
      && (event.createdAt === undefined || (typeof event.createdAt === 'string' && Number.isFinite(Date.parse(event.createdAt))))
      && (event.messageIndex === undefined || (Number.isInteger(event.messageIndex) && event.messageIndex >= 0 && event.messageIndex < c.messages.length))
      && ['toolName', 'title', 'content', 'callId', 'taskId'].every(key => event[key as keyof typeof event] === undefined || typeof event[key as keyof typeof event] === 'string'))))
    && (c.contextSummary === undefined || typeof c.contextSummary === 'string')
    && (c.contextFrom === undefined || (Number.isInteger(c.contextFrom) && c.contextFrom >= 0 && c.contextFrom <= c.messages.length))
    && (c.extensionCatalog === undefined || (!!c.extensionCatalog && typeof c.extensionCatalog === 'object' && !Array.isArray(c.extensionCatalog) && Object.entries(c.extensionCatalog).length <= 64 && Object.entries(c.extensionCatalog).every(([k, v]) => k.length <= 100 && typeof v === 'string' && v.length <= 20000)))
    && (c.executionPlan === undefined || (!!parsePlan(c.executionPlan.steps) && Number.isSafeInteger(c.executionPlan.revision) && c.executionPlan.revision >= 1 && Number.isInteger(c.executionPlan.messageIndex) && c.executionPlan.messageIndex >= 0 && c.executionPlan.messageIndex < c.messages.length && (c.executionPlan.explanation === undefined || (typeof c.executionPlan.explanation === 'string' && c.executionPlan.explanation.length <= 1000))))
    && (c.result === undefined || (['completed', 'planned', 'partial', 'blocked', 'failed', 'interrupted'].includes(c.result.status) && [c.result.pendingSteps, c.result.issues, c.result.files].every(a => Array.isArray(a) && a.length <= 100 && a.every(s => typeof s === 'string')) && Number.isInteger(c.result.messageIndex) && c.result.messageIndex >= 0 && c.result.messageIndex < c.messages.length))
    && validSessionState(c)
    && c.messages.every(message => message && ['system', 'user', 'assistant', 'tool'].includes(message.role)
      && (typeof message.content === 'string' || message.content === null)
      && (message.tool_call_id === undefined || typeof message.tool_call_id === 'string')
      && (message.userText === undefined || typeof message.userText === 'string')
      && (message.attachments === undefined || (Array.isArray(message.attachments) && message.attachments.length <= 4 && message.attachments.every(validAttachment)))
      && (message.tool_calls === undefined || (Array.isArray(message.tool_calls) && message.tool_calls.every(call => call && typeof call.id === 'string' && call.type === 'function' && call.function && typeof call.function.name === 'string' && typeof call.function.arguments === 'string'))))
}

/** Two alternating snapshots retain the previous revision if a write is interrupted. */
export class MobileHistory {
  private revision = 0
  private projects: MobileProject[] = []
  private queue: Promise<unknown> = Promise.resolve()
  private files: HistoryFiles
  constructor(files: HistoryFiles) { this.files = files }

  async load(): Promise<MobileConversation[]> {
    await this.queue
    const raw = await Promise.all([this.files.read('history-0.json'), this.files.read('history-1.json')])
    const journals: Journal[] = []
    for (const text of raw) {
      if (text === null) continue
      try {
        const value: unknown = JSON.parse(text)
        const j = value as Journal
        if (j?.version === 1 && Number.isSafeInteger(j.revision) && j.revision >= 0 && Array.isArray(j.conversations) && j.conversations.every(validConversation)
          && (j.projects === undefined || (Array.isArray(j.projects) && j.projects.every(validProject) && new Set(j.projects.map(p => p.id)).size === j.projects.length))) journals.push(j)
      } catch { /* The other slot may contain the last complete write. */ }
    }
    if (!journals.length && raw.some(value => value !== null)) throw new MobileAgentError('storage')
    const newest = journals.sort((a, b) => b.revision - a.revision)[0]
    this.revision = newest?.revision ?? 0
    this.projects = newest?.projects ?? []
    return (newest?.conversations ?? []).map(recoverConversation)
  }

  getProjects(): MobileProject[] { return this.projects.map(project => ({ ...project })) }

  save(conversations: MobileConversation[], projects?: MobileProject[]): Promise<void> {
    if (!conversations.every(validConversation)) return Promise.reject(new MobileAgentError('storage'))
    if (projects && (!projects.every(validProject) || new Set(projects.map(p => p.id)).size !== projects.length)) return Promise.reject(new MobileAgentError('storage'))
    const nextProjects = projects?.map(project => ({ ...project }))
    // Capture at call time, then serialize writes so an older save cannot win.
    const content = JSON.stringify(conversations)
    const task = this.queue.then(async () => {
      const revision = this.revision + 1
      const savedProjects = nextProjects ?? this.projects
      await this.files.write(`history-${revision % 2}.json`, `{"version":1,"revision":${revision},"conversations":${content},"projects":${JSON.stringify(savedProjects)}}`)
      this.revision = revision
      this.projects = savedProjects
    })
    this.queue = task.catch(() => {})
    return task
  }
}
