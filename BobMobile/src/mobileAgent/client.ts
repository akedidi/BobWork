import type { AgentAttachment, AgentClient, AgentErrorCode, AgentMessage, AgentTool, AgentUsage, Completion, MobileAgentConfig, ToolCall } from './types.ts'

export const DEFAULT_GATEWAY = 'https://api.us-east.bob.ibm.com'
export const DEFAULT_ICA_GATEWAY = 'https://api.servicesessentials.ibm.com/v1'
export const MOBILE_USER_AGENT = 'bob-mobile/0.1.0'
export const DEFAULT_CONFIG: MobileAgentConfig = { gatewayUrl: DEFAULT_GATEWAY, apiKey: '', model: 'premium-ide', teamId: '', instanceId: '' }
export const DEFAULT_ICA_CONFIG: MobileAgentConfig = { provider: 'ica', gatewayUrl: DEFAULT_ICA_GATEWAY, apiKey: '', model: 'gemini-3.5-flash', teamId: '', instanceId: '' }

export const configProvider = (config: MobileAgentConfig): 'bob' | 'ica' => config.provider ?? (config.gatewayUrl.replace(/\/+$/, '') === DEFAULT_ICA_GATEWAY ? 'ica' : 'bob')

export function completionTokenParameter(model: string): 'max_tokens' | 'max_completion_tokens' {
  const id = model.split('/').at(-1) ?? model
  return /^(?:gpt-[5-9](?:\.|-|$)|o[134](?:\b|-))/.test(id) ? 'max_completion_tokens' : 'max_tokens'
}

export class MobileAgentError extends Error {
  readonly code: AgentErrorCode
  constructor(code: AgentErrorCode) { super(code); this.name = 'MobileAgentError'; this.code = code }
}

export function errorCode(error: unknown, signal?: AbortSignal): AgentErrorCode {
  if (signal?.aborted) return 'cancelled'
  return error instanceof MobileAgentError ? error.code : 'network'
}

export function validateConfig(config: MobileAgentConfig): MobileAgentConfig {
  let url: URL
  try { url = new URL(config.gatewayUrl.trim()) } catch { throw new MobileAgentError('invalid-config') }
  if (config.provider !== undefined && config.provider !== 'ica' && config.provider !== 'bob') throw new MobileAgentError('invalid-config')
  const provider = configProvider(config)
  if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash || (provider === 'bob' && !['', '/'].includes(url.pathname))) throw new MobileAgentError('invalid-config')
  if (![config.apiKey, config.model, config.teamId, config.instanceId].every(v => typeof v === 'string' && !/[\r\n\x00]/.test(v)) || !config.apiKey.trim() || !config.model.trim()) throw new MobileAgentError('invalid-config')
  return { ...(config.provider !== undefined || provider === 'ica' ? { provider } : {}), gatewayUrl: provider === 'ica' ? url.href.replace(/\/+$/, '') : url.origin, apiKey: config.apiKey.trim(), model: config.model.trim(), teamId: config.teamId.trim(), instanceId: config.instanceId.trim() }
}

type JsonObject = Record<string, unknown>
const object = (v: unknown): v is JsonObject => typeof v === 'object' && v !== null && !Array.isArray(v)
const string = (v: unknown) => typeof v === 'string' ? v : ''
const validTokenCount = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0
const tokenCount = (v: unknown) => validTokenCount(v) ? v : 0

export function selectProfile(raw: unknown, config: MobileAgentConfig): { instanceId: string; teamId: string; region: string } | null {
  if (!object(raw) || !Array.isArray(raw.instances)) return null
  for (const entry of raw.instances) {
    if (!object(entry) || (entry.instance_status && entry.instance_status !== 'active')) continue
    const instanceId = string(entry.instance_id)
    if (!instanceId || (config.instanceId && config.instanceId !== instanceId)) continue
    const teams = Array.isArray(entry.teams) ? entry.teams.filter(object) : []
    const team = teams.find(t => !config.teamId || t.id === config.teamId)
    if (config.teamId && !team) continue
    return { instanceId, teamId: string(team?.id), region: string(entry.region_domain) }
  }
  throw new MobileAgentError('profile-unavailable')
}

export class MobileBobClient implements AgentClient {
  private config: MobileAgentConfig
  private profileReady = false
  private fetcher: typeof fetch
  private resolveImage?: (attachment: AgentAttachment) => Promise<string>

  constructor(config: MobileAgentConfig, fetcher: typeof fetch = globalThis.fetch, options: { resolveImage?: (attachment: AgentAttachment) => Promise<string> } = {}) {
    this.config = validateConfig(config)
    this.fetcher = fetcher
    this.resolveImage = options.resolveImage
  }

  private headers() {
    if (configProvider(this.config) === 'ica') return {
      Accept: 'application/json', 'Content-Type': 'application/json', Authorization: `Bearer ${this.config.apiKey}`,
    }
    return {
      Accept: 'application/json', 'Content-Type': 'application/json', Authorization: `apikey ${this.config.apiKey}`,
      // The inference gateway rejects generic / mixed-case client identities
      // before the request reaches IBM. Identify this mobile client explicitly.
      'User-Agent': MOBILE_USER_AGENT,
      'X-Platform-Name': 'bob-mobile',
      'X-Platform-Version': '0.1.0',
      ...(this.config.instanceId ? { 'x-instance-id': this.config.instanceId } : {}),
      ...(this.config.teamId ? { 'x-team-id': this.config.teamId } : {}),
    }
  }

  private async request<T>(path: string, init: RequestInit, signal: AbortSignal, consume: (response: Response) => Promise<T>): Promise<T> {
    if (signal.aborted) throw new MobileAgentError('cancelled')
    const controller = new AbortController()
    let timedOut = false
    const abort = () => controller.abort()
    signal.addEventListener('abort', abort, { once: true })
    const timeout = setTimeout(() => { timedOut = true; controller.abort() }, 120_000)
    try {
      const response = await this.fetcher(`${this.config.gatewayUrl}${path}`, { ...init, headers: this.headers(), signal: controller.signal, redirect: 'error' })
      if (!response.ok) {
        const html = (response.headers.get('content-type') ?? '').includes('text/html')
        if (response.status === 401) throw new MobileAgentError('authentication')
        if (response.status === 403) throw new MobileAgentError(html ? 'gateway-blocked' : 'forbidden')
        if (response.status === 402) throw new MobileAgentError('quota')
        if (response.status === 429) throw new MobileAgentError('rate-limit')
        throw new MobileAgentError(response.status === 400 || response.status === 404 ? 'invalid-request' : 'network')
      }
      return await consume(response)
    } catch (error) {
      if (signal.aborted) throw new MobileAgentError('cancelled')
      if (timedOut) throw new MobileAgentError('timeout')
      throw error instanceof MobileAgentError ? error : new MobileAgentError('network')
    } finally {
      clearTimeout(timeout)
      signal.removeEventListener('abort', abort)
    }
  }

  private async profile(signal: AbortSignal) {
    if (configProvider(this.config) === 'ica') return
    if (this.profileReady) return
    let raw: unknown
    try { raw = await this.request('/admin/v1/profile', {}, signal, response => response.json()) }
    catch (error) {
      // Inference-scoped keys may not have access to the administration API.
      // The completion request still validates the key and any explicit IDs.
      if (error instanceof MobileAgentError && error.code === 'forbidden') { this.profileReady = true; return }
      throw error
    }
    const selected = selectProfile(raw, this.config)
    if (selected) {
      this.config = { ...this.config, teamId: selected.teamId, instanceId: selected.instanceId }
      // Only follow IBM region routing for an IBM gateway. Never route a key to
      // an arbitrary host supplied by a profile response.
      if (new URL(this.config.gatewayUrl).hostname.endsWith('.bob.ibm.com') && /^(?:api\.)?[a-z0-9-]+\.bob\.ibm\.com$/.test(selected.region)) {
        const host = selected.region.startsWith('api.') ? selected.region : `api.${selected.region}`
        this.config.gatewayUrl = `https://${host}`
      }
    }
    this.profileReady = true
  }

  async verify(signal: AbortSignal): Promise<void> {
    // A successful profile response does not prove that model access works.
    await this.complete([{ role: 'user', content: 'Reply with OK.' }], [], signal, () => {})
  }

  async listModels(signal: AbortSignal): Promise<string[]> {
    if (configProvider(this.config) !== 'ica') throw new MobileAgentError('invalid-config')
    return this.request('/models', {}, signal, async response => {
      const raw: unknown = await response.json()
      if (!object(raw) || !Array.isArray(raw.data)) throw new MobileAgentError('invalid-response')
      const ids = [...new Set(raw.data.filter(object).map(item => string(item.id)).filter(id => id.trim() && id.length <= 256 && !/[\r\n\x00]/.test(id)))].sort()
      if (!ids.length || ids.length > 2000) throw new MobileAgentError('invalid-response')
      return ids
    })
  }

  async complete(messages: AgentMessage[], tools: AgentTool[], signal: AbortSignal, onText: (text: string) => void): Promise<Completion> {
    await this.profile(signal)
    const selectedImages = new Set(messages.flatMap(message => message.attachments?.filter(a => a.kind === 'image').map(a => a.id) ?? []).slice(-6))
    let imageBytes = 0
    const wireMessages = await Promise.all(messages.map(async message => {
      const { attachments, interrupted: _interrupted, userText: _userText, ...wire } = message
      if (message.role !== 'user' || !attachments?.some(a => a.kind === 'image')) return wire
      const parts: Array<Record<string, unknown>> = [{ type: 'text', text: message.content || '' }]
      for (const attachment of attachments.filter(a => a.kind === 'image')) {
        if (!selectedImages.has(attachment.id)) { parts.push({ type: 'text', text: `[Earlier image not included in this request: ${attachment.name}. Ask the user to attach it again if needed.]` }); continue }
        if (!this.resolveImage) throw new MobileAgentError('invalid-request')
        const data = await this.resolveImage(attachment)
        imageBytes += data.length
        if (!/^data:image\/(jpeg|png|webp);base64,[A-Za-z0-9+/=]+$/.test(data) || imageBytes > 24_000_000) throw new MobileAgentError('invalid-request')
        parts.push({ type: 'image_url', image_url: { url: data } })
      }
      return { ...wire, content: parts }
    }))
    const ica = configProvider(this.config) === 'ica'
    return this.request(ica ? '/chat/completions' : '/inference/v1/chat/completions', {
      method: 'POST', body: JSON.stringify({ model: this.config.model, messages: wireMessages, [ica ? completionTokenParameter(this.config.model) : 'max_tokens']: 4096, stream: true, stream_options: { include_usage: true }, ...(tools.length ? { tools, tool_choice: 'auto', ...(!ica ? { parallel_tool_calls: false } : {}) } : {}) }),
    }, signal, async response => {
      if ((response.headers.get('content-type') ?? '').includes('text/event-stream')) return readCompletionStream(response, onText)
      let raw: unknown
      try { raw = await response.json() } catch { throw new MobileAgentError('invalid-response') }
      if (!object(raw) || !Array.isArray(raw.choices) || !object(raw.choices[0])) throw new MobileAgentError('invalid-response')
      const choice = raw.choices[0]
      const result = finishCompletion(choice.message, raw.usage, choice.finish_reason)
      if (result.message.content) onText(result.message.content)
      return result
    })
  }
}

function finishCompletion(raw: unknown, rawUsage: unknown, reason: unknown): Completion {
  if (!object(raw)) throw new MobileAgentError('invalid-response')
  const calls: ToolCall[] = []
  if (raw.tool_calls !== undefined) {
    if (!Array.isArray(raw.tool_calls) || raw.tool_calls.length > 16) throw new MobileAgentError('invalid-response')
    for (const call of raw.tool_calls) {
      if (!object(call) || !string(call.id) || !object(call.function) || !string(call.function.name) || typeof call.function.arguments !== 'string' || call.function.arguments.length > 300_000) throw new MobileAgentError('invalid-response')
      calls.push({ id: string(call.id), type: 'function', function: { name: string(call.function.name), arguments: call.function.arguments } })
    }
    if (new Set(calls.map(call => call.id)).size !== calls.length) throw new MobileAgentError('invalid-response')
  }
  const content = typeof raw.content === 'string' ? raw.content : null
  if (!calls.length && !content) throw new MobileAgentError('invalid-response')
  const usage = object(rawUsage) ? rawUsage : {}
  return { message: { role: 'assistant', content, ...(calls.length ? { tool_calls: calls } : {}) }, usage: { promptTokens: tokenCount(usage.prompt_tokens), completionTokens: tokenCount(usage.completion_tokens), reported: validTokenCount(usage.prompt_tokens) && validTokenCount(usage.completion_tokens), ...(typeof usage.cost === 'number' && Number.isFinite(usage.cost) && usage.cost >= 0 ? { cost: usage.cost } : {}), ...(typeof usage.currency === 'string' && /^[A-Z]{3}$/.test(usage.currency) ? { currency: usage.currency } : {}), ...(typeof usage.duration_ms === 'number' && Number.isFinite(usage.duration_ms) && usage.duration_ms >= 0 ? { durationMs: usage.duration_ms } : {}) }, finishReason: typeof reason === 'string' ? reason : null }
}

export async function readCompletionStream(response: Response, onText: (text: string) => void): Promise<Completion> {
  let content = '', pending = '', finishReason: string | null = null, done = false
  let usage: unknown
  const calls = new Map<number, { id: string; function: { name: string; arguments: string } }>()
  function consumeFrame(frame: string) {
    const data = frame.split('\n').filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n').trim()
    if (!data) return
    if (data === '[DONE]') { done = true; return }
    let raw: unknown
    try { raw = JSON.parse(data) } catch { throw new MobileAgentError('invalid-response') }
    if (!object(raw) || raw.error) throw new MobileAgentError('invalid-response')
    if (raw.usage) usage = raw.usage
    if (!Array.isArray(raw.choices) || !raw.choices.length) return
    const choice = raw.choices[0]
    if (!object(choice)) throw new MobileAgentError('invalid-response')
    if (typeof choice.finish_reason === 'string') finishReason = choice.finish_reason
    const delta = choice.delta
    if (!object(delta)) return
    if (typeof delta.content === 'string') { content += delta.content; onText(delta.content) }
    if (content.length > 300_000) throw new MobileAgentError('output-limit')
    if (Array.isArray(delta.tool_calls)) for (const item of delta.tool_calls) {
      if (!object(item) || typeof item.index !== 'number' || !Number.isInteger(item.index) || item.index < 0 || item.index >= 16) throw new MobileAgentError('invalid-response')
      const call = calls.get(item.index) ?? { id: '', function: { name: '', arguments: '' } }
      if (typeof item.id === 'string') call.id += item.id
      if (object(item.function)) {
        call.function.name += string(item.function.name)
        call.function.arguments += string(item.function.arguments)
      }
      if (call.function.arguments.length > 300_000) throw new MobileAgentError('output-limit')
      calls.set(item.index, call)
    }
  }
  function feed(text: string) {
    pending += text
    // Normalize complete CRLF pairs, retaining a trailing CR across chunks.
    pending = pending.replace(/\r\n/g, '\n')
    let separator: number
    while ((separator = pending.indexOf('\n\n')) >= 0) {
      const frame = pending.slice(0, separator)
      pending = pending.slice(separator + 2)
      consumeFrame(frame)
    }
    if (pending.length > 500_000) throw new MobileAgentError('invalid-response')
  }
  if (response.body?.getReader) {
    const reader = response.body.getReader(), decoder = new TextDecoder()
    try {
      while (!done) {
        const chunk = await reader.read()
        if (chunk.done) break
        feed(decoder.decode(chunk.value, { stream: true }))
      }
      feed(decoder.decode())
    } finally {
      await reader.cancel().catch(() => {})
      reader.releaseLock()
    }
  } else feed(await response.text())
  if (pending.trim()) consumeFrame(pending)
  // A dropped stream must not turn a partial tool call into a local write.
  if (!finishReason || (!done && finishReason !== 'stop' && finishReason !== 'tool_calls' && finishReason !== 'length')) throw new MobileAgentError('invalid-response')
  return finishCompletion({ content, tool_calls: [...calls.entries()].sort(([a], [b]) => a - b).map(([, call]) => ({ ...call, type: 'function' })) }, usage, finishReason)
}
