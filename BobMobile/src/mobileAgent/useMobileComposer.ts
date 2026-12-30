import { useCallback, useEffect, useRef, useState, type SetStateAction } from 'react'
import { AppState } from 'react-native'
import { attachCompose, compactCompose, composeDraft, discardCompose, emptyComposeState, newCompose, updateCompose, updateComposeFor, type ComposeState } from './composer'
import { mobileComposer } from './device'
import { MobileAgentError } from './client'
import { detachProject } from './projects'
import type { AgentAttachment, AgentMode, MobileConversation } from './types'

const resolve = <T,>(action: SetStateAction<T>, value: T): T => typeof action === 'function' ? (action as (value: T) => T)(value) : action

export function useMobileComposer() {
  const [state, setState] = useState<ComposeState>(emptyComposeState)
  const current = useRef(state)
  const [ready, setReady] = useState(false)
  const [status, setStatus] = useState<'saving' | 'saved' | 'error'>('saved')
  const alive = useRef(true)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const loaded = useRef(false)
  const version = useRef(0)
  const savedVersion = useRef(0)
  const owner = state.activeId
  const draft = state.activeId ? state.drafts[state.activeId] : undefined

  const flush = useCallback(async () => {
    if (timer.current) { clearTimeout(timer.current); timer.current = null }
    if (!loaded.current || savedVersion.current === version.current) return
    const revision = version.current
    try {
      await mobileComposer.save(current.current)
      savedVersion.current = Math.max(savedVersion.current, revision)
      if (alive.current && revision === version.current) setStatus('saved')
    } catch {
      if (alive.current && revision === version.current) setStatus('error')
      throw new MobileAgentError('storage')
    }
  }, [])
  const commit = useCallback((work: (value: ComposeState) => ComposeState) => {
    if (!loaded.current) return
    const next = work(current.current)
    if (next === current.current) return
    current.current = compactCompose(next); version.current++
    setState(current.current); setStatus('saving')
    if (timer.current) clearTimeout(timer.current)
    timer.current = setTimeout(() => { void flush().catch(() => {}) }, 200)
  }, [flush])
  const load = useCallback(async () => {
    try {
      const value = await mobileComposer.load()
      if (!alive.current) return
      const restored = value.activeId ? value : newCompose(value)
      current.current = restored; loaded.current = true; setState(restored); setReady(true); setStatus('saved')
    } catch { if (alive.current) { setReady(false); setStatus('error') } }
  }, [])
  useEffect(() => {
    alive.current = true; void load()
    const subscription = AppState.addEventListener('change', value => { if (value !== 'active') void flush().catch(() => {}) })
    return () => { alive.current = false; subscription.remove(); void flush().catch(() => {}) }
  }, [flush, load])

  return {
    ready, status, state, retry: () => loaded.current ? flush() : load(), flush,
    activeId: state.activeId, draftConversation: draft?.conversation ?? null, draftMode: draft?.conversation.mode ?? state.mode,
    prompt: draft?.prompt ?? '', attachments: draft?.attachments ?? [],
    setPrompt: (value: SetStateAction<string>) => commit(state => {
      if (state.activeId !== owner) return state
      const previous = state.activeId ? state.drafts[state.activeId]?.prompt ?? '' : ''
      const prompt = resolve(value, previous)
      return prompt === previous ? state : updateComposeFor(state, owner, { prompt })
    }),
    setAttachments: (value: SetStateAction<AgentAttachment[]>) => commit(state => updateComposeFor(state, owner, { attachments: resolve(value, state.activeId ? state.drafts[state.activeId]?.attachments ?? [] : []) })),
    setDraftConversation: (conversation: MobileConversation) => commit(state => updateCompose(state, { conversation })),
    setDraftMode: (mode: AgentMode) => commit(state => {
      const next = updateCompose(state, {})
      const draft = next.drafts[next.activeId!]!
      return { ...next, mode, drafts: { ...next.drafts, [next.activeId!]: { ...draft, conversation: { ...draft.conversation, mode } } } }
    }),
    select: (id: string) => commit(state => state.activeId === id ? state : ({ ...state, activeId: id })),
    create: (projectId?: string, mode?: AgentMode) => commit(state => newCompose(state, projectId, mode)),
    detachProject: (id: string) => commit(state => ({ ...state, drafts: Object.fromEntries(Object.entries(state.drafts).map(([key, draft]) => [key, { ...draft, conversation: detachProject(draft.conversation, id) }])) })),
    remove: (id: string) => commit(state => state.activeId === id ? newCompose(discardCompose(state, id)) : discardCompose(state, id)),
    async consume(conversation: MobileConversation) {
      const previous = current.current
      commit(state => discardCompose(state, conversation.id))
      try { await flush() }
      catch {
        const restore = previous.drafts[conversation.id]
        if (restore && !current.current.drafts[conversation.id]) commit(state => ({ ...state, drafts: { ...state.drafts, [conversation.id]: restore } }))
        throw new MobileAgentError('storage')
      }
    },
    mutate: (id: string, patch: Partial<Pick<MobileConversation, 'title' | 'pinned' | 'archived'>>) => commit(state => {
      const draft = state.drafts[id]
      return draft ? { ...state, drafts: { ...state.drafts, [id]: { ...draft, conversation: { ...draft.conversation, ...patch } } } } : state
    }),
    attach: (conversation: MobileConversation, attachment: AgentAttachment) => commit(state => attachCompose(state, conversation, attachment)),
    fork: (conversation: MobileConversation, prompt: string, attachments: AgentAttachment[]) => commit(state => ({ ...state, activeId: conversation.id, drafts: { ...state.drafts, [conversation.id]: composeDraft(conversation, prompt, attachments) } })),
  }
}
