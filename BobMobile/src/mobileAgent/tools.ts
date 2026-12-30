import { parsePlan } from './quality.ts'
import { MobileAgentError } from './client.ts'
import type { AgentEnvironment, AgentMode, AgentTool, ToolCall } from './types.ts'

export const MAX_FILE_BYTES = 256 * 1024
export const byteLength = (text: string) => new TextEncoder().encode(text).length

export function reversibleText(text: string): boolean {
  if (text.includes('\0') || text.includes('\ufffd')) return false
  for (const character of text) { const code = character.codePointAt(0)!; if (code >= 0xd800 && code <= 0xdfff) return false }
  return true
}

export function workspacePath(value: unknown, allowRoot = false): string {
  if (typeof value !== 'string' || value.length > 500 || /[\\%\x00-\x1f:]/.test(value) || value.startsWith('/')) throw new Error('invalid-workspace-path')
  if (allowRoot && (value === '' || value === '.')) return ''
  const parts = value.split('/')
  if (!parts.length || parts.some(part => !part || part === '.' || part === '..' || part.trim() !== part)) throw new Error('invalid-workspace-path')
  return parts.join('/')
}

const pathSchema = { type: 'string', description: 'Relative path inside this conversation workspace. No absolute paths or parent traversal.' }
const tool = (name: string, description: string, properties: Record<string, unknown>, required: string[] = []): AgentTool => ({ type: 'function', function: { name, description, parameters: { type: 'object', properties, required, additionalProperties: false } } })

export function mobileTools(mode: AgentMode): AgentTool[] {
  const tools = [
    tool('update_plan', 'Show or update a concise action plan in the conversation activity journal. Use for multi-step tasks; mark completed steps as you work.', { explanation: { type: 'string', maxLength: 1000 }, plan: { type: 'array', minItems: 1, maxItems: 20, items: { type: 'object', properties: { step: { type: 'string', maxLength: 500 }, status: { type: 'string', enum: ['pending', 'in_progress', 'completed', 'blocked'] } }, required: ['step', 'status'], additionalProperties: false } } }, ['plan']),
    tool('get_current_time', 'Read the current date and time on this phone.', {}),
    tool('list_files', 'List files and directories in this conversation workspace on the phone.', { path: pathSchema }),
    tool('read_file', 'Read a UTF-8 text file from this conversation workspace. Returns up to 30000 characters. Use next_offset to read the next part when truncated is true.', { path: pathSchema, offset: { type: 'integer', minimum: 0, description: 'Zero-based character offset; default 0.' }, limit: { type: 'integer', minimum: 1, maximum: 30000, description: 'Maximum characters; default 30000.' } }, ['path']),
  ]
  if (mode === 'agent') tools.push(tool('write_file', 'Create or replace a UTF-8 text file in this conversation workspace. Requires the user to approve the exact path and content. Maximum 256 KiB.', { path: pathSchema, content: { type: 'string' } }, ['path', 'content']))
  return tools
}

export async function executeMobileTool(call: ToolCall, mode: AgentMode, env: AgentEnvironment, signal: AbortSignal): Promise<string> {
  if (signal.aborted) throw new MobileAgentError('cancelled')
  if (!mobileTools(mode).some(tool => tool.function.name === call.function.name)) return JSON.stringify({ error: 'tool-unavailable-on-phone' })
  let args: Record<string, unknown>
  try {
    const value: unknown = JSON.parse(call.function.arguments)
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error()
    args = value as Record<string, unknown>
  } catch { return JSON.stringify({ error: 'invalid-tool-arguments' }) }
  try {
    if (call.function.name === 'update_plan') {
      const plan = args.plan
      const normalized = parsePlan(plan)
      if (!normalized || (args.explanation !== undefined && (typeof args.explanation !== 'string' || args.explanation.length > 1000))) return JSON.stringify({ error: 'invalid-plan' })
      return JSON.stringify({ plan: normalized, ...(args.explanation ? { explanation: args.explanation } : {}) })
    }
    if (call.function.name === 'get_current_time') return JSON.stringify({ iso: (env.now?.() ?? new Date()).toISOString(), timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone })
    const path = workspacePath(args.path ?? (call.function.name === 'list_files' ? '' : undefined), call.function.name === 'list_files')
    if (call.function.name === 'list_files') {
      const files = await env.workspace.list(path)
      return JSON.stringify({ path, files: files.slice(0, 200), truncated: files.length > 200 })
    }
    if (call.function.name === 'read_file') {
      const content = await env.workspace.read(path)
      if (byteLength(content) > MAX_FILE_BYTES) return JSON.stringify({ error: 'file-too-large' })
      const offset = args.offset ?? 0, limit = args.limit ?? 30000
      if (typeof offset !== 'number' || !Number.isInteger(offset) || offset < 0 || typeof limit !== 'number' || !Number.isInteger(limit) || limit < 1 || limit > 30000) return JSON.stringify({ error: 'invalid-read-range' })
      const end = Math.min(offset + limit, content.length)
      return JSON.stringify({ path, content: content.slice(offset, end), offset, total_characters: content.length, truncated: end < content.length, ...(end < content.length ? { next_offset: end } : {}) })
    }
    if (typeof args.content !== 'string' || byteLength(args.content) > MAX_FILE_BYTES || !reversibleText(args.content)) return JSON.stringify({ error: 'invalid-file-content-or-size' })
    const content = args.content
    const allowed = await env.approve({ name: 'write_file', path, content }, signal)
    if (signal.aborted) throw new MobileAgentError('cancelled')
    if (!allowed) return JSON.stringify({ error: 'user-denied', path })
    await env.workspace.write(path, content)
    return JSON.stringify({ path, written: true, bytes: byteLength(content) })
  } catch (error) {
    if (signal.aborted) throw new MobileAgentError('cancelled')
    if (error instanceof MobileAgentError) throw error
    // Do not send native error messages (which can contain private device paths).
    return JSON.stringify({ error: error instanceof Error && error.message === 'invalid-workspace-path' ? 'invalid-workspace-path' : 'file-operation-failed' })
  }
}
