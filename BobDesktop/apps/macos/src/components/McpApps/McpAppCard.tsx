import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { invoke } from '@tauri-apps/api/core'
import { openUrl } from '@tauri-apps/plugin-opener'
import { useT } from '../../i18n'
import { createMcpAppBridge, errorText, type DisplayMode, type McpAppData } from './bridge'
import './McpAppCard.css'

export interface McpAppReference { id: string; title: string; server: string }

interface ActivityLike { eventType: string; payload: Record<string, unknown> }

export function mcpAppsFromActivities(activities?: ActivityLike[]): McpAppReference[] {
  const refs = new Map<string, McpAppReference>()
  for (const activity of activities ?? []) {
    if (activity.eventType !== 'tool_finished') continue
    const ref = activity.payload.mcpApp as Partial<McpAppReference> | undefined
    if (ref && typeof ref.id === 'string' && typeof ref.title === 'string' && typeof ref.server === 'string') {
      refs.set(ref.id, ref as McpAppReference)
    }
  }
  return [...refs.values()]
}

// A conversation opened mid-run may miss its tool notification. The durable
// task event remains authoritative when finalizing that assistant message.
export function withPersistedMcpApps<T extends ActivityLike>(live: T[], persisted: T[]): T[] {
  const known = new Set(mcpAppsFromActivities(live).map(app => app.id))
  return [...live, ...persisted.filter(activity => {
    const app = mcpAppsFromActivities([activity])[0]
    if (!app || known.has(app.id)) return false
    known.add(app.id)
    return true
  })]
}

interface Approval {
  requiresApproval: boolean
  approvalId?: string
  title: string
  description?: string
  server?: string
  effect?: string
  arguments?: unknown
}

interface Review extends Approval { accept: () => void; reject: () => void }

export function McpAppCard({ app }: { app: McpAppReference }) {
  const t = useT()
  const anchor = useRef<HTMLDivElement>(null)
  const frame = useRef<HTMLIFrameElement>(null)
  const [container] = useState(() => document.createElement('dialog'))
  const [data, setData] = useState<McpAppData | null>(null)
  const [error, setError] = useState('')
  const [ready, setReady] = useState(false)
  const [height, setHeight] = useState(350)
  const [attempt, retry] = useState(0)
  const [hidden, setHidden] = useState(false)
  const [expanded, expand] = useState(false)
  const [review, setReview] = useState<Review | null>(null)
  const reviewRef = useRef<Review | null>(null)
  const modal = useRef(false)
  const bridgeRef = useRef<ReturnType<typeof createMcpAppBridge> | null>(null)

  const requestReview = (details: Approval, signal?: AbortSignal) => new Promise<void>((resolve, reject) => {
    if (signal?.aborted || reviewRef.current) {
      reject(new Error(t('mcpApps.cancelled')))
      return
    }
    const abort = () => value.reject()
    const clear = () => {
      signal?.removeEventListener('abort', abort)
      reviewRef.current = null
      setReview(null)
    }
    const value: Review = {
      ...details,
      accept: () => { clear(); resolve() },
      reject: () => { clear(); reject(new Error(t('mcpApps.denied'))) },
    }
    reviewRef.current = value
    setReview(value)
    signal?.addEventListener('abort', abort, { once: true })
  })

  // The dialog enters the browser top layer without moving the iframe DOM;
  // expanding therefore preserves its browsing context and SDK/local state.
  useLayoutEffect(() => {
    anchor.current?.appendChild(container)
    const cancel = (event: Event) => { event.preventDefault(); expand(false) }
    container.addEventListener('cancel', cancel)
    return () => { container.removeEventListener('cancel', cancel); container.remove() }
  }, [container])

  useLayoutEffect(() => {
    container.className = `mcp-app-card${expanded ? ' mcp-app-expanded' : ''}`
    container.setAttribute('aria-label', `MCP App · ${app.title}`)
    if (expanded) {
      if (!modal.current) {
        if (container.open) container.close()
        container.showModal()
        modal.current = true
      }
      container.setAttribute('aria-modal', 'true')
      container.setAttribute('role', 'dialog')
    } else {
      if (modal.current) container.close()
      modal.current = false
      container.open = true
      container.removeAttribute('aria-modal')
      container.setAttribute('role', 'region')
    }
    bridgeRef.current?.displayMode(expanded ? 'fullscreen' : 'inline')
  }, [container, expanded, app.title])

  useEffect(() => () => { reviewRef.current?.reject() }, [])

  useEffect(() => {
    if (hidden) return
    let active = true
    let token: string | undefined
    setData(null)
    setError('')
    setReady(false)
    void invoke<McpAppData>('open_mcp_app', { id: app.id }).then(result => {
      token = result.token
      if (active) setData(result)
      else void invoke('close_mcp_app', { token }).catch(() => {})
    }).catch(error => { if (active) setError(errorText(error)) })
    return () => {
      active = false
      reviewRef.current?.reject()
      if (token) void invoke('close_mcp_app', { token }).catch(() => {})
    }
  }, [app.id, attempt, hidden])

  useLayoutEffect(() => {
    if (!data || !frame.current?.contentWindow || hidden) return
    const target = frame.current.contentWindow
    const timeout = window.setTimeout(() => setError(t('mcpApps.notResponding')), 15_000)
    const bridge = createMcpAppBridge({
      data,
      frame: target,
      send: (message, origin) => target.postMessage(message, origin),
      call: async (method, params, signal) => {
        const approval = await invoke<Approval>('prepare_mcp_app_call', { id: app.id, token: data.token, method, params })
        if (approval.requiresApproval) {
          try {
            await requestReview(approval, signal)
          } catch (error) {
            if (approval.approvalId) void invoke('cancel_mcp_app_call', { approvalId: approval.approvalId })
            throw error
          }
        }
        if (signal?.aborted) throw new Error(t('mcpApps.cancelled'))
        return invoke('call_mcp_app', { id: app.id, token: data.token, method, params, approvalId: approval.approvalId ?? null })
      },
      display: (mode: DisplayMode) => { expand(mode === 'fullscreen'); return mode },
      openLink: async url => {
        await requestReview({ requiresApproval: true, title: t('mcpApps.openLink'), arguments: url })
        await openUrl(url)
      },
      resize: setHeight,
      ready: () => { window.clearTimeout(timeout); setReady(true); setError('') },
      error: setError,
    })
    bridgeRef.current = bridge
    const receive = (event: MessageEvent) => { void bridge.receive(event) }
    window.addEventListener('message', receive)
    const root = document.documentElement
    const theme = new MutationObserver(() => bridge.theme(root.dataset.theme || (root.classList.contains('dark') ? 'dark' : 'light')))
    theme.observe(root, { attributes: true, attributeFilter: ['class', 'data-theme'] })
    return () => {
      bridge.dispose()
      bridgeRef.current = null
      theme.disconnect()
      window.clearTimeout(timeout)
      window.removeEventListener('message', receive)
    }
  }, [data, app.id, hidden])

  const effectLabel = review?.effect === 'destructive'
    ? t('mcpApps.effectDestructive')
    : review?.effect === 'external_write' ? t('mcpApps.effectWrite') : t('mcpApps.effectRead')

  return <>
    <div ref={anchor} />
    {createPortal(<>
      <div className="mcp-app-header">
        <strong>{app.title}</strong>
        <span>{t('mcpApps.badge')}</span>
        {!hidden && (
          <button type="button" onClick={() => expand(!expanded)}>
            {expanded ? t('mcpApps.collapse') : t('mcpApps.expand')}
          </button>
        )}
        <button type="button" onClick={() => { expand(false); setHidden(!hidden); setData(null) }}>
          {hidden ? t('mcpApps.show') : t('mcpApps.hide')}
        </button>
      </div>
      {review && (
        <div className="mcp-app-review" role="alertdialog" aria-label={t('mcpApps.reviewLabel')}>
          <strong>{review.title}</strong>
          {review.effect && <p>{effectLabel}</p>}
          {review.server && <p>{t('mcpApps.server', { server: review.server })}</p>}
          {review.description && <p>{review.description}</p>}
          {review.arguments != null && (
            <pre>{typeof review.arguments === 'string' ? review.arguments : JSON.stringify(review.arguments, null, 2)}</pre>
          )}
          <p>{t('mcpApps.onceOnly')}</p>
          <button type="button" onClick={review.reject}>{t('mcpApps.deny')}</button>
          <button type="button" onClick={review.accept}>{t('mcpApps.allowOnce')}</button>
        </div>
      )}
      {!hidden && <>
        {error
          ? (
            <div className="mcp-app-status" role="alert">
              {error} <button type="button" onClick={() => retry(value => value + 1)}>{t('mcpApps.retry')}</button>
            </div>
          )
          : !ready && <div className="mcp-app-status" role="status">{t('mcpApps.opening')}</div>}
        {data && !error && (
          <iframe
            ref={frame}
            src={data.url}
            title={app.title}
            sandbox="allow-scripts allow-same-origin"
            allow="camera 'none'; microphone 'none'; geolocation 'none'; clipboard-write 'none'; display-capture 'none'"
            referrerPolicy="no-referrer"
            style={{ height: expanded ? '100%' : height }}
          />
        )}
      </>}
    </>, container)}
  </>
}
