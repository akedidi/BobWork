import { useEffect, useMemo, useRef, useState } from 'react'
import type { BobApi } from './api'
import { liveActivity, mergeActivity, taskActivity, type ActivityEvent } from './activity'
import type { BobActivityPayload, LiveEnvelope } from './types'

export function useConversationActivity(api: BobApi | null, conversationId: string, taskIds: string[], currentTaskId: string | null, running: boolean, liveEvents: LiveEnvelope[]) {
  const [saved, setSaved] = useState<Record<string, ActivityEvent[]>>({})
  const [live, setLive] = useState<ActivityEvent[]>([])
  const [failed, setFailed] = useState<Set<string>>(new Set())
  const [retry, setRetry] = useState(0)
  const processed = useRef(new WeakSet<LiveEnvelope>())
  const sequence = useRef(0)
  const ids = JSON.stringify([...new Set([...taskIds, ...(currentTaskId ? [currentTaskId] : [])])].sort())

  useEffect(() => {
    setSaved({}); setLive([]); setFailed(new Set())
    processed.current = new WeakSet(); sequence.current = 0
  }, [api, conversationId])

  useEffect(() => {
    const batch: ActivityEvent[] = []
    // React can batch many SSE envelopes into one render. Consume the entire buffer.
    for (const envelope of [...liveEvents].reverse()) {
      if (processed.current.has(envelope)) continue
      processed.current.add(envelope)
      if (envelope.type !== 'bob-activity' || !envelope.payload || typeof envelope.payload !== 'object') continue
      const event = envelope.payload as BobActivityPayload
      if (event.conversationId !== conversationId) continue
      batch.push(liveActivity(event, `live-${++sequence.current}`, envelope.sentAt))
    }
    if (batch.length) setLive(current => [...current, ...batch])
  }, [api, conversationId, liveEvents])

  useEffect(() => {
    if (!api) return
    let disposed = false, loading = false
    const load = async (all: boolean) => {
      if (loading) return
      loading = true
      const requested = all ? JSON.parse(ids) as string[] : currentTaskId ? [currentTaskId] : []
      // Bound parallel requests when reopening a long conversation.
      for (let start = 0; start < requested.length && !disposed; start += 4) {
        await Promise.all(requested.slice(start, start + 4).map(async id => {
          try {
            const detail = await api.taskDetail(id)
            if (disposed || (detail.task.conversationId && detail.task.conversationId !== conversationId)) return
            setSaved(current => ({ ...current, [id]: detail.events.map(taskActivity) }))
            setFailed(current => { const next = new Set(current); next.delete(id); return next })
          } catch {
            if (!disposed) setFailed(current => new Set([...current, id]))
          }
        }))
      }
      loading = false
    }
    void load(true)
    const timer = running ? setInterval(() => void load(false), 2500) : undefined
    return () => { disposed = true; if (timer) clearInterval(timer) }
  }, [api, conversationId, ids, currentTaskId, running, retry])

  const events = useMemo(() => mergeActivity(Object.values(saved).flat(), live), [saved, live])
  return { events, error: failed.size > 0, retry: () => setRetry(value => value + 1) }
}
