import { MobileAgentError } from './client.ts'
import { validAttachment, validConversation } from './history.ts'
import { newConversation, type AgentAttachment, type AgentMode, type MobileConversation } from './types.ts'
import type { HistoryFiles } from './history.ts'

export interface ComposeDraft { conversation: MobileConversation; prompt: string; attachments: AgentAttachment[] }
export interface ComposeState { activeId: string | null; mode: AgentMode; drafts: Record<string, ComposeDraft> }
export const emptyComposeState = (): ComposeState => ({ activeId: null, mode: 'agent', drafts: {} })
export const hasDraft = (draft?: ComposeDraft): boolean => !!draft && (!!draft.prompt.trim() || draft.attachments.length > 0)
const validId = (id: unknown): id is string => typeof id === 'string' && /^[a-z0-9-]{1,80}$/.test(id)
const validMode = (mode: unknown): mode is AgentMode => typeof mode === 'string' && ['agent', 'ask', 'plan'].includes(mode)

export function validComposeState(value: unknown): value is ComposeState {
  if (!value || typeof value !== 'object') return false
  const state = value as ComposeState
  if ((state.activeId !== null && !validId(state.activeId)) || !validMode(state.mode) || !state.drafts || typeof state.drafts !== 'object' || Array.isArray(state.drafts)) return false
  return Object.entries(state.drafts).every(([id, draft]) => validId(id) && draft && validConversation(draft.conversation) && draft.conversation.id === id
    && draft.conversation.state === 'idle' && Array.isArray(draft.conversation.messages) && draft.conversation.messages.length === 0
    && typeof draft.prompt === 'string' && draft.prompt.length <= 32_000
    && Array.isArray(draft.attachments) && draft.attachments.length <= 4 && draft.attachments.every(validAttachment))
}

/** Persist only the workspace identity of a draft, never a duplicate chat history. */
export function composeDraft(conversation: MobileConversation, prompt = '', attachments: AgentAttachment[] = []): ComposeDraft {
  return { conversation: { ...newConversation(conversation.mode, conversation.projectId), id: conversation.id, title: conversation.title, ...(conversation.pinned !== undefined ? { pinned: conversation.pinned } : {}), ...(conversation.archived !== undefined ? { archived: conversation.archived } : {}), createdAt: conversation.createdAt, updatedAt: conversation.updatedAt }, prompt, attachments: attachments.map(a => ({ ...a })) }
}

export function updateCompose(state: ComposeState, patch: Partial<ComposeDraft>): ComposeState {
  const previous = state.activeId ? state.drafts[state.activeId] : undefined
  const conversation = patch.conversation ?? previous?.conversation ?? { ...newConversation(state.mode), ...(state.activeId ? { id: state.activeId } : {}) }
  const draft = { ...(previous ?? composeDraft(conversation)), ...patch, conversation: { ...conversation, updatedAt: new Date().toISOString() } }
  return { ...state, activeId: conversation.id, drafts: { ...state.drafts, [conversation.id]: draft } }
}

/** Ignore delayed editor events from a conversation that is no longer selected. */
export function updateComposeFor(state: ComposeState, owner: string | null, patch: Partial<ComposeDraft>): ComposeState {
  return state.activeId === owner ? updateCompose(state, patch) : state
}

/** An import may finish after the user has navigated to another conversation. */
export function attachCompose(state: ComposeState, conversation: MobileConversation, attachment: AgentAttachment): ComposeState {
  const draft = state.drafts[conversation.id] ?? composeDraft(conversation)
  return { ...state, drafts: { ...state.drafts, [conversation.id]: { ...draft, attachments: [...draft.attachments, { ...attachment }], conversation: { ...draft.conversation, updatedAt: new Date().toISOString() } } } }
}

export function newCompose(state: ComposeState, projectId?: string, mode = state.mode): ComposeState {
  const conversation = newConversation(mode, projectId)
  return { ...state, activeId: conversation.id, drafts: { ...state.drafts, [conversation.id]: composeDraft(conversation) } }
}

export function discardCompose(state: ComposeState, id: string, activeId = state.activeId): ComposeState {
  const drafts = { ...state.drafts }; delete drafts[id]
  return { ...state, activeId, drafts }
}

export function compactCompose(state: ComposeState): ComposeState {
  return { ...state, drafts: Object.fromEntries(Object.entries(state.drafts).filter(([id, draft]) => id === state.activeId || hasDraft(draft))) }
}

/** Alternating, serialized snapshots preserve the last complete write after an interruption. */
export class MobileComposer {
  private revision = 0
  private queue: Promise<unknown> = Promise.resolve()
  private files: HistoryFiles
  constructor(files: HistoryFiles) { this.files = files }

  async load(): Promise<ComposeState> {
    await this.queue
    const slots = await Promise.allSettled([this.files.read('composer-0.json'), this.files.read('composer-1.json')])
    const journals: Array<{ revision: number; state: ComposeState }> = []
    for (const slot of slots) {
      if (slot.status !== 'fulfilled' || slot.value === null) continue
      try {
        const value = JSON.parse(slot.value)
        if (value?.version === 1 && Number.isSafeInteger(value.revision) && value.revision >= 0 && validComposeState(value.state)) journals.push(value)
      } catch { /* Recover the other snapshot. */ }
    }
    const newest = journals.sort((a, b) => b.revision - a.revision)[0]
    if (!newest && slots.some(slot => slot.status === 'rejected' || slot.value !== null)) throw new MobileAgentError('storage')
    this.revision = newest?.revision ?? 0
    return newest?.state ?? emptyComposeState()
  }

  save(state: ComposeState): Promise<void> {
    if (!validComposeState(state)) return Promise.reject(new MobileAgentError('storage'))
    const content = JSON.stringify(compactCompose(state))
    const task = this.queue.then(async () => {
      const revision = this.revision + 1
      await this.files.write(`composer-${revision % 2}.json`, `{"version":1,"revision":${revision},"state":${content}}`)
      this.revision = revision
    })
    this.queue = task.catch(() => {})
    return task
  }
}
