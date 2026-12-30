import { describe, expect, it, vi } from 'vitest'
import { createMcpAppBridge, type McpAppData } from './bridge'
import { mcpAppsFromActivities, withPersistedMcpApps } from './McpAppCard'

const data: McpAppData = { token: 'secret', url: 'http://127.0.0.1:4321/secret/sandbox', html: '<p>app</p>', csp: {}, instance: { id: 'host-generated', tool: { name: 'list_tabs' }, arguments: {}, result: { content: [], structuredContent: { tabs: [] } } } }
function fixture() {
  const frame = {} as Window
  const send = vi.fn(), call = vi.fn().mockResolvedValue({ content: [] }), resize = vi.fn(), ready = vi.fn()
  const bridge = createMcpAppBridge({ data, frame, send, call, resize, ready, error: vi.fn() })
  const receive = (method: string, params: Record<string, unknown> = {}, id?: number) => bridge.receive({ source: frame, origin: 'http://127.0.0.1:4321', data: { jsonrpc: '2.0', method, params, ...(id === undefined ? {} : { id }) } })
  const init = async () => { await receive('ui/initialize', { protocolVersion: '2026-01-26', appInfo: { name: 'test', version: '1' }, appCapabilities: {} }, 1); await receive('ui/notifications/initialized') }
  return { bridge, frame, send, call, resize, ready, receive, init }
}

describe('MCP Apps bridge', () => {
  it('rejects unrelated windows and origins', async () => {
    const f = fixture()
    for (const [source, origin] of [[{} as Window, 'http://127.0.0.1:4321'], [f.frame, 'https://evil.test']] as const) await f.bridge.receive({ source, origin, data: { jsonrpc: '2.0', method: 'tools/call', id: 1 } })
    expect(f.send).not.toHaveBeenCalled(); expect(f.call).not.toHaveBeenCalled()
  })
  it('waits for the handshake before delivering tool input and result in order', async () => {
    const f = fixture()
    await f.receive('ui/notifications/sandbox-proxy-ready')
    expect(f.send.mock.calls[0][0]).toMatchObject({ method: 'ui/notifications/sandbox-resource-ready', params: { html: data.html } })
    await f.receive('ui/initialize', { protocolVersion: '2026-01-26' }, 1)
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ id: 1, result: { protocolVersion: '2026-01-26', hostCapabilities: { serverTools: {} } } })
    expect(f.ready).not.toHaveBeenCalled()
    await f.receive('ui/notifications/initialized')
    expect(f.send.mock.calls.slice(-2).map(call => call[0].method)).toEqual(['ui/notifications/tool-input', 'ui/notifications/tool-result'])
    expect(f.ready).toHaveBeenCalledOnce()
  })
  it('refuses early calls, unsupported protocol versions and unadvertised capabilities', async () => {
    const f = fixture()
    await f.receive('tools/call', { name: 'list_tabs' }, 0)
    expect(f.call).not.toHaveBeenCalled()
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ id: 0, error: { code: -32000 } })
    await f.receive('ui/initialize', { protocolVersion: 'future' }, 1)
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ error: { code: -32602 } })
    await f.init()
    for (const method of ['ui/message', 'ui/open-link', 'sampling/createMessage']) { await f.receive(method, {}, 4); expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ error: { code: -32601 } }) }
  })
  it('proxies a refresh, bounds resize and reports tool errors to the view', async () => {
    const f = fixture(); await f.init()
    await f.receive('tools/call', { name: 'list_tabs', arguments: {} }, 2)
    expect(f.call).toHaveBeenCalledWith('tools/call', { name: 'list_tabs', arguments: {} }, expect.any(AbortSignal))
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ id: 2, result: { content: [] } })
    for (const height of [10000, -2, NaN]) await f.receive('ui/notifications/size-changed', { height })
    expect(f.resize.mock.calls.map(call => call[0])).toEqual([900, 160])
    f.call.mockRejectedValueOnce({ PermissionDenied: 'Action refusée' })
    await f.receive('tools/call', {}, 3)
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ id: 3, error: { message: 'Action refusée' } })
  })
  it('sends teardown and ignores late requests and in-flight results', async () => {
    const f = fixture(); await f.init()
    let resolve!: (value: unknown) => void
    f.call.mockImplementationOnce(() => new Promise(done => { resolve = done }))
    const inflight = f.receive('tools/call', {}, 2)
    f.bridge.dispose()
    const count = f.send.mock.calls.length
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ method: 'ui/resource-teardown' })
    resolve({ content: [] }); await inflight; await f.receive('tools/call', {}, 3)
    expect(f.send).toHaveBeenCalledTimes(count)
  })
  it('only discovers host references in completed tool activities and deduplicates them', () => {
    const payload = { mcpApp: { id: 'a', title: 'App', server: 'test' } }
    expect(mcpAppsFromActivities([{ eventType: 'tool_finished', payload }, { eventType: 'tool_finished', payload }, { eventType: 'tool_started', payload: { mcpApp: { id: 'b' } } }])).toEqual([payload.mcpApp])
    expect(mcpAppsFromActivities([{ eventType: 'tool_finished', payload: { result: { mcpApp: payload.mcpApp } } }])).toEqual([])
  })
})

describe('interactive host capabilities', () => {
  it('proxies resources and context without starting a model turn', async () => {
    const f = fixture(); await f.init()
    for (const [method, params] of [['resources/list', {}], ['resources/read', { uri: 'ui://test/data' }], ['tools/list', {}], ['ui/update-model-context', { structuredContent: { filter: 'Paris' } }]] as const) {
      await f.receive(method, params, 8)
      expect(f.call).toHaveBeenLastCalledWith(method, params, expect.any(AbortSignal))
    }
  })
  it('aborts matching calls, blocks overlapping calls and permits a later retry', async () => {
    const f = fixture(); await f.init()
    let finish!: (value: unknown) => void
    f.call.mockImplementationOnce(() => new Promise(done => { finish = done }))
    const pending = f.receive('tools/call', { name: 'search' }, 9)
    const signal = f.call.mock.calls[0][2] as AbortSignal
    await f.receive('tools/call', {}, 10)
    expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ id: 10, error: { code: -32000 } })
    await f.receive('notifications/cancelled', { requestId: 10 }); expect(signal.aborted).toBe(false)
    await f.receive('notifications/cancelled', { requestId: 9 }); expect(signal.aborted).toBe(true)
    const count = f.send.mock.calls.length; finish({}); await pending
    expect(f.send).toHaveBeenCalledTimes(count)
    await f.receive('tools/call', {}, 11); expect(f.call).toHaveBeenCalledTimes(2)
  })
  it('negotiates fullscreen and only opens approved HTTPS destinations', async () => {
    const f = fixture(), display = vi.fn(mode => mode), openLink = vi.fn().mockResolvedValue(undefined)
    const bridge = createMcpAppBridge({ data, frame: f.frame, send: f.send, call: f.call, resize: f.resize, ready: f.ready, error: vi.fn(), display, openLink })
    const send = (method: string, params = {}, id = 1) => bridge.receive({ source: f.frame, origin: 'http://127.0.0.1:4321', data: { jsonrpc: '2.0', method, params, id } })
    await send('ui/initialize', { protocolVersion: '2026-01-26' }); await send('ui/notifications/initialized')
    await send('ui/request-display-mode', { mode: 'fullscreen' }, 3)
    expect(display).toHaveBeenCalledWith('fullscreen'); expect(f.send.mock.calls[f.send.mock.calls.length - 1]?.[0]).toMatchObject({ result: { mode: 'fullscreen' } })
    for (const url of ['file:///etc/passwd', 'http://127.0.0.1', 'https://user:secret@example.com']) await send('ui/open-link', { url })
    expect(openLink).not.toHaveBeenCalled()
    await send('ui/open-link', { url: 'https://example.com/map' }); expect(openLink).toHaveBeenCalledWith('https://example.com/map')
  })
})

it('restores a durable app reference missed when entering an active conversation', () => {
  const app = { eventType: 'tool_finished', payload: { mcpApp: { id: 'durable', title: 'Chart', server: 'SDK' } } }
  const done = { eventType: 'session_completed', payload: {} }
  expect(mcpAppsFromActivities(withPersistedMcpApps([done], [app, app]))).toEqual([app.payload.mcpApp])
  expect(withPersistedMcpApps([app, done], [app])).toEqual([app, done])
})
