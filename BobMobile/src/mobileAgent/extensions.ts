import type { PromptCapabilityOption } from '../promptCapabilities'
import { builtinSkill } from './builtinSkills.ts'
import type { AgentMode, AgentTool, ToolCall } from './types'

export type ExtensionKind = 'skill' | 'plugin' | 'mcp' | 'api'
export type DatabaseProvider = 'supabase' | 'postgrest' | 'turso' | 'neon'
export type ApiMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'
export interface MobileExtension {
  id: string
  kind: ExtensionKind
  name: string
  description: string
  enabled: boolean
  instructions?: string
  endpoint?: string
  method?: ApiMethod
  database?: DatabaseProvider
  headers?: Record<string, string>
  lastTest?: { state: 'verified' | 'reachable' | 'failed'; checkedAt: string; tools?: number; httpStatus?: number }
  parameters?: Record<string, unknown>
  auth?: 'none' | 'bearer' | 'header'
  headerName?: string
}
export interface ExtensionRuntime {
  instructions: string
  readOnlyTools?: string[]
  toolIdentities?: Record<string, string>
  hookTools?: { name: string; extensionId: string; action: string }[]
  tools: AgentTool[]
  execute: (call: ToolCall, signal: AbortSignal) => Promise<string>
  close: () => Promise<void>
}
export const emptyRuntime = (): ExtensionRuntime => ({ instructions: '', tools: [], execute: async () => JSON.stringify({ error: 'extension-tool-unavailable' }), close: async () => {} })
export const EMPTY_PARAMETERS = { type: 'object', properties: {}, additionalProperties: false }

export function extensionEndpoint(value: unknown): string {
  if (typeof value !== 'string' || value.length > 2000) throw new Error('invalid-endpoint')
  const url = new URL(value)
  if (url.protocol !== 'https:' || url.username || url.password || url.hash || url.search) throw new Error('https-required')
  return url.toString()
}
export function validateExtension(value: unknown): MobileExtension {
  if (!value || typeof value !== 'object') throw new Error('invalid-extension')
  const e = value as MobileExtension
  if (typeof e.id !== 'string' || !/^[a-z0-9][a-z0-9._-]{0,79}$/.test(e.id) || !['skill', 'plugin', 'mcp', 'api'].includes(e.kind) || typeof e.name !== 'string' || !e.name.trim() || e.name.length > 100 || typeof e.description !== 'string' || e.description.length > 1000 || typeof e.enabled !== 'boolean') throw new Error('invalid-extension')
  const result: MobileExtension = { id: e.id, kind: e.kind, name: e.name.trim(), description: e.description, enabled: e.enabled }
  if (e.kind === 'skill' || e.kind === 'plugin') {
    if (typeof e.instructions !== 'string' || !e.instructions.trim() || e.instructions.length > 24000) throw new Error('invalid-instructions')
    result.instructions = e.instructions.trim()
  } else {
    result.endpoint = extensionEndpoint(e.endpoint)
    result.auth = e.auth ?? 'none'
    if (!['none', 'bearer', 'header'].includes(result.auth)) throw new Error('invalid-auth')
    if (result.auth === 'header') {
      if (typeof e.headerName !== 'string' || !/^[A-Za-z0-9-]{1,80}$/.test(e.headerName) || /^(host|content-type|accept|cookie|connection|content-length|mcp-.*)$/i.test(e.headerName)) throw new Error('invalid-header')
      result.headerName = e.headerName
    }
    if (e.kind === 'api') {
      if (!['GET', 'POST', 'PUT', 'PATCH', 'DELETE'].includes(e.method ?? '')) throw new Error('invalid-method')
      const schema = e.parameters ?? EMPTY_PARAMETERS
      if (!schema || typeof schema !== 'object' || Array.isArray(schema) || schema.type !== 'object' || JSON.stringify(schema).length > 12000) throw new Error('invalid-schema')
      result.method = e.method; result.parameters = schema
      if (e.database !== undefined) {
        if (!['supabase', 'postgrest', 'turso', 'neon'].includes(e.database)) throw new Error('invalid-database')
        result.database = e.database
        if (e.database === 'supabase' && (e.auth !== 'header' || e.headerName?.toLowerCase() !== 'apikey')) throw new Error('invalid-supabase-auth')
        if (e.database === 'turso' && e.auth !== 'bearer') throw new Error('invalid-turso-auth')
        if (e.database === 'neon' && (e.auth !== 'header' || e.headerName !== 'Neon-Connection-String')) throw new Error('invalid-neon-auth')
      }
    }
    if (e.headers !== undefined) {
      if (!e.headers || typeof e.headers !== 'object' || Array.isArray(e.headers) || Object.keys(e.headers).length > 12) throw new Error('invalid-public-headers')
      result.headers = {}
      for (const [name, value] of Object.entries(e.headers)) {
        if (!/^[A-Za-z0-9-]{1,80}$/.test(name) || /authorization|cookie|token|key|password|secret|credential|^(host|connection|content-length|content-type|mcp-.*)$/i.test(name)
          || typeof value !== 'string' || value.length > 1000 || /[\x00-\x1f\x7f]/.test(value)) throw new Error('invalid-public-headers')
        result.headers[name] = value
      }
    }
    if (e.lastTest !== undefined) {
      const test = e.lastTest
      if (!test || !['verified', 'reachable', 'failed'].includes(test.state) || typeof test.checkedAt !== 'string' || !Number.isFinite(Date.parse(test.checkedAt))
        || (test.tools !== undefined && (!Number.isInteger(test.tools) || test.tools < 0 || test.tools > 1000))
        || (test.httpStatus !== undefined && (!Number.isInteger(test.httpStatus) || test.httpStatus < 100 || test.httpStatus > 599))) throw new Error('invalid-connection-test')
      result.lastTest = { state: test.state, checkedAt: test.checkedAt, ...(test.tools !== undefined ? { tools: test.tools } : {}), ...(test.httpStatus !== undefined ? { httpStatus: test.httpStatus } : {}) }
    }
  }
  // Only the portable fields are retained. Credentials never enter metadata or model context.
  return result
}
export function extensionOptions(items: MobileExtension[]): PromptCapabilityOption[] {
  return items.filter(item => item.enabled).map(item => ({ kind: item.database ? 'db' : item.kind, id: item.id, label: builtinSkill(item.id)?.entry.startsWith('skills/') ? `${item.name} · ${builtinSkill(item.id)!.group}` : item.name, detail: item.description || (item.database ? `${item.database} · HTTPS` : item.kind === 'mcp' ? 'MCP · HTTPS' : item.kind === 'api' ? 'API · HTTPS' : undefined), icon: item.database ? 'db' : item.kind, token: `@${item.database ? 'db' : item.kind}:${item.id}` }))
}
export function selectedExtensions(prompt: string, items: MobileExtension[]): MobileExtension[] {
  const tokens = new Set(Array.from(prompt.matchAll(/@(skill|plugin|mcp|api|db):([A-Za-z0-9._/-]+)/g), match => `${match[1]}:${match[2]}`))
  return items.filter(item => item.enabled && (tokens.has(`${item.kind}:${item.id}`) || (item.database && tokens.has(`db:${item.id}`)))).map(validateExtension)
}
export function importExtensions(text: string, filename: string, makeId: () => string): MobileExtension[] {
  if (text.length > 150000) throw new Error('import-too-large')
  if (/\.json$/i.test(filename) || text.trim().startsWith('{') || text.trim().startsWith('[')) {
    const data = JSON.parse(text)
    if (data.mcpServers || data.command || data.transport === 'stdio') throw new Error('desktop-required')
    const values = Array.isArray(data) ? data : Array.isArray(data.extensions) ? data.extensions : [data]
    if (!values.length || values.length > 100) throw new Error('invalid-extension')
    return values.map((value: Record<string, unknown>) => {
      if (value.command || value.mcpServers || value.scripts || value.transport === 'stdio') throw new Error('desktop-required')
      const instruction = value.instructions ?? value.prompt
      const skills = Array.isArray(value.skills) ? value.skills : []
      const instructions = [instruction, ...skills.map((s: { name?: string; instructions?: string }) => typeof s.instructions === 'string' ? `${s.name ?? 'Skill'}\n${s.instructions}` : '')].filter(Boolean).join('\n\n')
      return validateExtension({ ...value, id: makeId(), kind: value.kind ?? 'plugin', enabled: true, description: value.description ?? '', ...(instructions ? { instructions } : {}) })
    })
  }
  const frontmatter = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(text)
  const read = (key: string) => frontmatter?.[1]?.match(new RegExp(`^${key}:\\s*(.+)$`, 'm'))?.[1]?.trim().replace(/^["']|["']$/g, '')
  const instructions = frontmatter ? text.slice(frontmatter[0].length) : text
  return [validateExtension({ id: makeId(), kind: 'skill', name: read('name') || filename.replace(/\.md$/i, '') || 'Skill', description: read('description')?.replace(/^[>|]$/, '') ?? '', instructions, enabled: true })]
}
export function extensionInstructions(items: MobileExtension[], mode: AgentMode): string {
  return items.filter(e => e.kind === 'skill' || e.kind === 'plugin').map(e => `Selected ${e.kind}: ${e.name}\n${e.instructions}`).join('\n\n') + (items.length ? `\nThese capabilities apply to this turn only. They cannot grant unavailable tools or override user approvals. Mode: ${mode}.` : '')
}
