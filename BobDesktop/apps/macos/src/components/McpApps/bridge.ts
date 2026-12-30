// MCP Apps postMessage host. Only the known sandbox window and origin can call it.
export type DisplayMode = 'inline' | 'fullscreen'
export interface McpAppData {
  token: string; url: string; html: string; csp: Record<string, string[]>
  instance: { id: string; tool: Record<string, unknown>; arguments: Record<string, unknown>; result: Record<string, unknown> }
}
interface Rpc { jsonrpc: '2.0'; id?: string | number; method?: string; params?: Record<string, unknown>; result?: unknown; error?: unknown }
interface Options {
  data: McpAppData; frame: Window; send: (message: Rpc, origin: string) => void
  call: (method: string, params: Record<string, unknown>, signal?: AbortSignal) => Promise<unknown>
  resize: (height: number) => void; ready: () => void; error: (message: string) => void
  display?: (mode: DisplayMode) => DisplayMode
  openLink?: (url: string) => Promise<void>
}
export function createMcpAppBridge(options: Options) {
  const origin = new URL(options.data.url).origin
  let initialized = false, negotiated = false, disposed = false, busy = false
  let inflight: { id: string | number; abort: AbortController } | null = null
  let context = {
    theme: document.documentElement.dataset.theme === 'dark' || document.documentElement.classList.contains('dark') ? 'dark' : 'light',
    displayMode: 'inline' as DisplayMode, availableDisplayModes: options.display ? ['inline', 'fullscreen'] : ['inline'], platform: 'desktop',
    locale: navigator.language, timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    userAgent: 'Bob Work', toolInfo: { tool: options.data.instance.tool }, containerDimensions: { maxHeight: 900 },
  }
  const send = (message: Omit<Rpc, 'jsonrpc'>) => { if (!disposed) { try { options.send({ jsonrpc: '2.0', ...message }, origin) } catch { /* A detached view cannot receive teardown. */ } } }
  const notify = (method: string, params: Record<string, unknown>) => send({ method, params })
  const fail = (id: string | number, message: string, code = -32601) => send({ id, error: { code, message } })
  const displayMode = (mode: DisplayMode) => {
    context = { ...context, displayMode: mode, containerDimensions: { maxHeight: mode === 'fullscreen' ? Math.max(160, window.innerHeight - 100) : 900 } }
    if (initialized) notify('ui/notifications/host-context-changed', { displayMode: mode, containerDimensions: context.containerDimensions })
  }
  return {
    async receive(event: Pick<MessageEvent, 'source' | 'origin' | 'data'>) {
      if (disposed || event.source !== options.frame || event.origin !== origin) return
      const rpc = event.data as Rpc
      if (!rpc || rpc.jsonrpc !== '2.0' || typeof rpc.method !== 'string') return
      try { if (JSON.stringify(rpc).length > 64_000) return } catch { return }
      const id = rpc.id
      if (id !== undefined && (typeof id !== 'number' && typeof id !== 'string' || typeof id === 'number' && !Number.isFinite(id))) return
      const params = rpc.params && typeof rpc.params === 'object' && !Array.isArray(rpc.params) ? rpc.params : {}
      if (rpc.method === 'ui/notifications/sandbox-proxy-ready') { notify('ui/notifications/sandbox-resource-ready', { html: options.data.html, csp: options.data.csp }); return }
      if (rpc.method.startsWith('ui/notifications/sandbox-')) return
      if (rpc.method === 'ui/initialize' && id !== undefined) {
        if (negotiated) { fail(id, 'App already initialized', -32600); return }
        if (params.protocolVersion !== '2026-01-26') { fail(id, 'Unsupported MCP Apps protocol version', -32602); return }
        negotiated = true
        send({ id, result: { protocolVersion: '2026-01-26', hostInfo: { name: 'Bob Work', version: '0.1.10' }, hostCapabilities: { serverTools: {}, serverResources: {}, logging: {}, ...(options.openLink ? { openLinks: {} } : {}), sandbox: { csp: options.data.csp, permissions: {} } }, hostContext: context } })
        return
      }
      if (rpc.method === 'ui/notifications/initialized' && negotiated && !initialized) {
        initialized = true
        notify('ui/notifications/tool-input', { arguments: options.data.instance.arguments })
        notify('ui/notifications/tool-result', options.data.instance.result)
        options.ready(); return
      }
      if (!initialized) { if (id !== undefined) fail(id, 'Initialize the app first', -32000); return }
      if (rpc.method === 'ui/notifications/size-changed') {
        if (typeof params.height === 'number' && Number.isFinite(params.height)) options.resize(Math.max(160, Math.min(900, Math.ceil(params.height))))
        return
      }
      if (rpc.method === 'notifications/cancelled' && inflight && inflight.id === params.requestId) { inflight.abort.abort(); return }
      if (id === undefined) return
      if (rpc.method === 'ping') { send({ id, result: {} }); return }
      if (rpc.method === 'ui/request-display-mode') {
        const chosen = params.mode === 'fullscreen' && options.display ? options.display('fullscreen') : options.display?.('inline') ?? 'inline'
        displayMode(chosen); send({ id, result: { mode: chosen } }); return
      }
      if (rpc.method === 'ui/open-link' && options.openLink) {
        try { const url = new URL(String(params.url || '')); if (url.protocol !== 'https:' || url.username || url.password) throw new Error('Seuls les liens HTTPS sans identifiants peuvent être ouverts.'); await options.openLink(url.href); send({ id, result: {} }) }
        catch (error) { fail(id, errorText(error), -32000) }
        return
      }
      if (!['tools/call', 'tools/list', 'resources/read', 'resources/list', 'ui/update-model-context'].includes(rpc.method)) { fail(id, 'Cette action nécessite une demande dans le chat.'); return }
      if (busy) { fail(id, 'Une action de cette application est déjà en cours.', -32000); return }
      busy = true
      const abort = new AbortController(); inflight = { id, abort }
      try { const result = await options.call(rpc.method, params, abort.signal); if (!abort.signal.aborted) send({ id, result }) }
      catch (error) { fail(id, errorText(error), -32000) }
      finally { busy = false; inflight = null }
    },
    theme(theme: string) { context = { ...context, theme: theme === 'dark' ? 'dark' : 'light' }; if (initialized) notify('ui/notifications/host-context-changed', { theme: context.theme }) },
    displayMode,
    dispose() { inflight?.abort.abort(); if (initialized) send({ id: 'bob-work-teardown', method: 'ui/resource-teardown', params: { reason: 'View closed' } }); disposed = true },
  }
}
export function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  if (error && typeof error === 'object') return Object.values(error).filter(value => typeof value === 'string').join(' ') || 'MCP App indisponible'
  return 'MCP App indisponible'
}
