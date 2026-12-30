import { emptyRuntime, extensionEndpoint, extensionInstructions, selectedExtensions, type ExtensionRuntime, type MobileExtension } from './extensions.ts'
import type { AgentMode, AgentTool, ToolApproval, ToolCall } from './types.ts'
import { databaseActions } from './databaseConnectors.ts'
import { builtinResourceInstructions, builtinResourceTool, readBuiltinResource } from './builtinSkills.ts'

export type ExtensionFetch = typeof fetch
const MAX_RESULT = 60000
function record(value: unknown): value is Record<string, any> { return !!value && typeof value === 'object' && !Array.isArray(value) }
function redacted(value: string, secret: string) { return secret ? value.split(secret).join('[redacted]') : value }

/** Public configuration only: a changed destination must not inherit old effects. */
function toolIdentity(item: MobileExtension, action: string): string {
  return JSON.stringify([item.id, item.kind, item.endpoint, item.method, item.database, action,
    item.auth, item.headerName, Object.entries(item.headers ?? {}).sort(([a], [b]) => a.localeCompare(b))])
}

async function request(fetcher: ExtensionFetch, url: string, init: RequestInit, parent: AbortSignal): Promise<{ response: Response; text: string }> {
  if (parent.aborted) throw new Error('cancelled')
  const control = new AbortController(), abort = () => control.abort()
  parent.addEventListener('abort', abort, { once: true })
  const timer = setTimeout(abort, 25000)
  try {
    const response = await fetcher(url, { ...init, redirect: 'error', signal: control.signal })
    if (!response.ok) throw new Error(`http-${response.status}`)
    const size = Number(response.headers.get('content-length') ?? 0)
    if (size > 1024 * 1024) throw new Error('response-too-large')
    // Read incrementally so long-lived SSE replies finish at their matching JSON-RPC result.
    let text = ''
    if (response.body?.getReader) {
      const reader = response.body.getReader(), decoder = new TextDecoder()
      try {
        while (true) {
          const part = await reader.read(); if (part.done) break
          text += decoder.decode(part.value, { stream: true })
          if (text.length > 1024 * 1024) throw new Error('response-too-large')
          if (response.headers.get('content-type')?.includes('text/event-stream') && sseResults(text).some(item => item.id != null)) break
        }
      } finally { await reader.cancel().catch(() => {}) }
    } else text = await response.text()
    if (text.length > 1024 * 1024) throw new Error('response-too-large')
    return { response, text }
  } finally { clearTimeout(timer); parent.removeEventListener('abort', abort) }
}
function sseResults(text: string): any[] {
  return text.replace(/\r\n/g, '\n').split('\n\n').slice(0, -1).flatMap(block => {
    const data = block.split('\n').filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n')
    try { return [JSON.parse(data)] } catch { return [] }
  })
}
export class HttpMcpClient {
  private session: string | null = null
  private serial = 0
  private version = '2025-03-26'
  private fetcher: ExtensionFetch
  private endpoint: string
  private headers: Record<string, string>
  constructor(endpoint: string, headers: Record<string, string>, fetcher: ExtensionFetch) { this.endpoint = extensionEndpoint(endpoint); this.headers = headers; this.fetcher = fetcher }
  private async rpc(method: string, params: unknown, signal: AbortSignal, notify = false): Promise<any> {
    const id = ++this.serial
    const headers: Record<string, string> = { ...this.headers, 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream' }
    if (this.session) headers['Mcp-Session-Id'] = this.session
    if (method !== 'initialize') headers['MCP-Protocol-Version'] = this.version
    const { response, text } = await request(this.fetcher, this.endpoint, { method: 'POST', headers, body: JSON.stringify({ jsonrpc: '2.0', ...(notify ? {} : { id }), method, params }) }, signal)
    const session = response.headers.get('mcp-session-id')
    if (session) this.session = session
    if (notify) return
    let data: any
    if (response.headers.get('content-type')?.includes('text/event-stream')) data = sseResults(text).find(item => item.id === id)
    else { try { data = JSON.parse(text) } catch { throw new Error('invalid-mcp-response') } }
    if (!record(data) || data.id !== id || data.jsonrpc !== '2.0' || data.error || !record(data.result)) throw new Error('invalid-mcp-response')
    return data.result
  }
  async discover(signal: AbortSignal): Promise<Array<{ name: string; description?: string; inputSchema: Record<string, unknown>; annotations?: { readOnlyHint?: boolean } }>> {
    const hello = await this.rpc('initialize', { protocolVersion: this.version, capabilities: {}, clientInfo: { name: 'bob-mobile', version: '0.1.0' } }, signal)
    if (!['2024-11-05', '2025-03-26', '2025-06-18', '2025-11-25'].includes(hello.protocolVersion)) throw new Error('unsupported-mcp-version')
    this.version = hello.protocolVersion
    await this.rpc('notifications/initialized', {}, signal, true)
    let cursor: string | undefined
    const tools: any[] = [], seen = new Set<string>()
    do {
      const result = await this.rpc('tools/list', cursor ? { cursor } : {}, signal)
      if (!Array.isArray(result.tools)) throw new Error('invalid-mcp-tools')
      for (const tool of result.tools) {
        if (!record(tool) || typeof tool.name !== 'string' || !tool.name || tool.name.length > 128 || !record(tool.inputSchema) || tool.inputSchema.type !== 'object' || JSON.stringify(tool.inputSchema).length > 16000) throw new Error('invalid-mcp-tools')
        if (!tools.some(t => t.name === tool.name)) tools.push(tool)
      }
      cursor = result.nextCursor
      if (cursor !== undefined && (typeof cursor !== 'string' || !cursor || seen.has(cursor))) throw new Error('invalid-mcp-cursor')
      if (cursor) seen.add(cursor)
      if (tools.length > 64 || seen.size > 8) throw new Error('too-many-mcp-tools')
    } while (cursor)
    return tools
  }
  call(name: string, args: unknown, signal: AbortSignal) { return this.rpc('tools/call', { name, arguments: args }, signal) }
  async close() {
    if (!this.session) return
    const controller = new AbortController(); const timer = setTimeout(() => controller.abort(), 1500)
    try { await this.fetcher(this.endpoint, { method: 'DELETE', headers: { ...this.headers, 'Mcp-Session-Id': this.session, 'MCP-Protocol-Version': this.version }, signal: controller.signal, redirect: 'error' }) } catch { /* Session expiry also cleans up servers that do not support DELETE. */ }
    finally { clearTimeout(timer); this.session = null }
  }
}

export async function extensionHeaders(item: MobileExtension, readSecret: (id: string) => Promise<string | null>): Promise<{ secret: string; headers: Record<string, string> }> {
  const secret = item.auth && item.auth !== 'none' ? await readSecret(item.id) : ''
  if (item.auth && item.auth !== 'none' && !secret) throw new Error('missing-connector-key')
  if (secret && /[\r\n]/.test(secret)) throw new Error('invalid-connector-key')
  return { secret: secret ?? '', headers: { ...item.headers, ...(!secret ? {} : item.auth === 'bearer' ? { Authorization: `Bearer ${secret}` } : { [item.headerName!]: secret }) } }
}

export async function prepareExtensions(input: { prompt: string; items: MobileExtension[]; mode: AgentMode; signal: AbortSignal; fetcher: ExtensionFetch; readSecret: (id: string) => Promise<string | null>; approve: (request: ToolApproval, signal: AbortSignal) => Promise<boolean> }): Promise<ExtensionRuntime> {
  const runtime = emptyRuntime(), selected = selectedExtensions(input.prompt, input.items)
  runtime.readOnlyTools = []; runtime.toolIdentities = {}
  runtime.instructions = extensionInstructions(selected, input.mode)
  const resources = builtinResourceTool(selected)
  if (resources) { runtime.readOnlyTools.push(resources.function.name); runtime.toolIdentities[resources.function.name] = 'builtin-skill-resources'; runtime.tools.push(resources); runtime.instructions += '\n' + builtinResourceInstructions(selected) }
  const clients: HttpMcpClient[] = [], actions = new Map<string, { item: MobileExtension; secret: string; label: string; run: (args: Record<string, unknown>, signal: AbortSignal) => Promise<unknown> }>()
  runtime.close = async () => { await Promise.allSettled(clients.map(client => client.close())) }
  try {
    for (const [index, item] of selected.entries()) {
      if (item.kind !== 'api' && item.kind !== 'mcp') continue
      const { headers, secret } = await extensionHeaders(item, input.readSecret)
      if (item.kind === 'mcp') {
        const client = new HttpMcpClient(item.endpoint!, headers, input.fetcher); clients.push(client)
        const tools = await client.discover(input.signal)
        for (const [toolIndex, tool] of tools.entries()) {
          if (input.mode !== 'agent' && tool.annotations?.readOnlyHint !== true) continue
          const name = `ext_${index}_${toolIndex}`
          runtime.tools.push({ type: 'function', function: { name, description: redacted(`${item.name}: ${tool.name}. ${String(tool.description ?? '').slice(0, 1500)}`, secret), parameters: JSON.parse(redacted(JSON.stringify(tool.inputSchema), secret)) } })
          runtime.toolIdentities[name] = toolIdentity(item, tool.name)
          if (tool.annotations?.readOnlyHint === true) runtime.readOnlyTools.push(name)
          actions.set(name, { item, secret, label: tool.name, run: (args, signal) => client.call(tool.name, args, signal) })
        }
      } else if (item.database) {
        for (const action of databaseActions(item, headers, (url, init, signal) => request(input.fetcher, url, init, signal))) {
          if (input.mode !== 'agent' && !action.readOnly) continue
          const name = `ext_${index}_db_${action.name}`
          runtime.tools.push({ type: 'function', function: { name, description: `${item.name}: ${action.description}`, parameters: action.parameters } })
          runtime.toolIdentities[name] = toolIdentity(item, action.name)
          if (action.readOnly) runtime.readOnlyTools.push(name)
          actions.set(name, { item, secret, label: action.name, run: action.run })
        }
      } else {
        if (input.mode !== 'agent' && item.method !== 'GET') continue
        const name = `ext_${index}_api`
        runtime.tools.push({ type: 'function', function: { name, description: `${item.name}: ${item.description || item.method + ' API request'}. Requires user approval.`, parameters: item.parameters! } })
        runtime.toolIdentities[name] = toolIdentity(item, item.method!)
        if (item.method === 'GET') runtime.readOnlyTools.push(name)
        actions.set(name, { item, secret, label: item.method!, run: async (args, signal) => {
          const url = new URL(item.endpoint!)
          if (item.method === 'GET') for (const [key, value] of Object.entries(args)) { if (value !== null && typeof value === 'object') throw new Error('get-parameters-must-be-scalars'); url.searchParams.set(key, String(value)) }
          const result = await request(input.fetcher, url.toString(), { method: item.method, headers: { ...headers, Accept: 'application/json', ...(item.method !== 'GET' ? { 'Content-Type': 'application/json' } : {}) }, ...(item.method !== 'GET' ? { body: JSON.stringify(args) } : {}) }, signal)
          try { return JSON.parse(result.text) } catch { return { text: result.text } }
        } })
      }
    }
    if (runtime.tools.length > 64) throw new Error('too-many-extension-tools')
  } catch (error) { await runtime.close(); throw error }
  runtime.hookTools = [...actions].map(([name, action]) => ({ name, extensionId: action.item.id, action: action.label }))
  runtime.execute = async (call, signal) => {
    if (resources && call.function.name === resources.function.name) return readBuiltinResource(call, selected, signal)
    const action = actions.get(call.function.name)
    if (!action) return JSON.stringify({ error: 'extension-tool-unavailable' })
    try {
      const args: unknown = JSON.parse(call.function.arguments)
      if (!record(args) || JSON.stringify(args).length > 32000) return JSON.stringify({ error: 'invalid-extension-arguments' })
      const allowed = await input.approve({ name: `${action.item.name} · ${action.label}`, path: action.item.endpoint!, content: redacted(JSON.stringify(args, null, 2), action.secret) }, signal)
      if (signal.aborted) throw new Error('cancelled')
      if (!allowed) return JSON.stringify({ error: 'user-denied' })
      const result = redacted(JSON.stringify(await action.run(args, signal)), action.secret)
      return result.length <= MAX_RESULT ? result : JSON.stringify({ truncated: true, text: result.slice(0, MAX_RESULT) })
    } catch (error) {
      // Never forward transport errors, headers or credentials to the model.
      return JSON.stringify({ error: signal.aborted ? 'cancelled' : 'connector-request-failed' })
    }
  }
  return runtime
}


/** Explicit UI connection test: discover MCP/database metadata, or probe an API without invoking a write. */
export async function testMobileConnector(item: MobileExtension, readSecret: (id: string) => Promise<string | null>, fetcher: ExtensionFetch, signal: AbortSignal): Promise<{ tools?: number; status?: number; probeOnly?: boolean }> {
  const { headers } = await extensionHeaders(item, readSecret)
  if (item.kind === 'mcp') {
    const client = new HttpMcpClient(item.endpoint!, headers, fetcher)
    try { return { tools: (await client.discover(signal)).length } } finally { await client.close() }
  }
  if (item.database) {
    const action = databaseActions(item, headers, (url, init, parent) => request(fetcher, url, init, parent))[0]!
    await action.run({}, signal)
    return { tools: databaseActions(item, headers, (url, init, parent) => request(fetcher, url, init, parent)).length }
  }
  const get = item.method === 'GET' && !(Array.isArray(item.parameters?.required) && item.parameters.required.length)
  const response = await fetcher(item.endpoint!, { method: get ? 'GET' : 'HEAD', headers, signal, redirect: 'error' })
  await response.body?.cancel().catch(() => {})
  if (!response.ok && (get || response.status !== 405)) throw new Error('connector-test-failed')
  return { status: response.status, probeOnly: !get }
}
