import { integrationPreset, normalizeIntegrationEndpoint, type IntegrationTemplate } from './integrationCatalog.ts'
import { validateExtension, type MobileExtension } from './extensions.ts'
import type { Language } from '../i18n.ts'

export type IntegrationTab = 'catalog' | 'apis' | 'mcp' | 'db'
export type ParameterType = 'string' | 'number' | 'integer' | 'boolean' | 'object' | 'array'
export interface ParameterField { name: string; definition: Record<string, unknown>; required: boolean }
export interface HeaderField { name: string; value: string }
export const categoryTemplates: Record<Exclude<IntegrationTab, 'catalog'>, IntegrationTemplate[]> = {
  apis: ['rest', 'graphql', 'webhook', 'github', 'notion'], mcp: ['mcp'], db: ['supabase', 'postgrest', 'turso', 'neon'],
}
export function connectionTab(item: MobileExtension): Exclude<IntegrationTab, 'catalog'> { return item.database ? 'db' : item.kind === 'mcp' ? 'mcp' : 'apis' }
export function connectionTemplate(item: MobileExtension): IntegrationTemplate {
  if (item.database) return item.database
  if (item.kind === 'mcp') return 'mcp'
  try {
    const host = new URL(item.endpoint ?? '').hostname
    if (host === 'api.github.com') return 'github'
    if (host === 'api.notion.com') return 'notion'
  } catch { /* An unfinished form has no endpoint yet. */ }
  const properties = item.parameters?.properties as Record<string, unknown> | undefined
  if (item.method === 'POST' && properties?.query) return 'graphql'
  if (item.method === 'POST' && properties?.event && properties?.data) return 'webhook'
  return 'rest'
}
export function connectionHost(item: MobileExtension): string {
  try { const url = new URL(item.endpoint ?? ''); return url.host } catch { return '' }
}
export function connectionState(item: MobileExtension): 'disabled' | 'configured' | 'verified' | 'reachable' | 'failed' {
  return !item.enabled ? 'disabled' : item.lastTest?.state ?? 'configured'
}
export function parameterFields(schema?: Record<string, unknown>): ParameterField[] {
  const properties = schema?.properties
  if (!properties || typeof properties !== 'object' || Array.isArray(properties)) return []
  const required = Array.isArray(schema?.required) ? schema.required : []
  return Object.entries(properties).map(([name, value]) => ({ name, definition: value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}, required: required.includes(name) }))
}
export function parameterSchema(fields: ParameterField[], previous?: Record<string, unknown>): Record<string, unknown> {
  const names = fields.map(field => field.name.trim())
  if (names.some(name => !name || name.length > 100) || new Set(names).size !== names.length) throw new Error('parameter-names')
  return { ...previous, type: 'object', properties: Object.fromEntries(fields.map((field, index) => [names[index]!, field.definition])), required: fields.filter(field => field.required).map(field => field.name.trim()), additionalProperties: previous?.additionalProperties ?? false }
}
export function publicHeaders(fields: HeaderField[]): Record<string, string> {
  const names = fields.map(field => field.name.trim())
  if (names.some(name => !name) || new Set(names.map(name => name.toLowerCase())).size !== names.length) throw new Error('header-names')
  return Object.fromEntries(fields.map((field, index) => [names[index]!, field.value]))
}
export function connectionDraft(template: IntegrationTemplate, id: string, language: Language, previous?: MobileExtension): MobileExtension {
  return previous ? { ...previous, headers: { ...previous.headers } } : integrationPreset(template, id, language)
}
export type DatabaseTemplate = NonNullable<MobileExtension['database']>

/** Changing database transport must not carry another provider's endpoint, headers or verification. */
export function databaseDraft(current: MobileExtension, template: DatabaseTemplate, language: Language): MobileExtension {
  if (!current.database) throw new Error('not-a-database')
  if (current.database === template) return current
  const next = integrationPreset(template, current.id, language)
  const defaultName = integrationPreset(current.database, current.id, language).name
  return { ...next, name: current.name === defaultName ? next.name : current.name, enabled: current.enabled }
}

export function canUseSavedConnectionAccess(draft: MobileExtension, previous?: MobileExtension): boolean {
  return !!previous && draft.id === previous.id && draft.database === previous.database
}

export function validatedConnection(draft: MobileExtension, fields: ParameterField[], headers: HeaderField[]): MobileExtension {
  return validateExtension(normalizeIntegrationEndpoint({ ...draft, headers: publicHeaders(headers), ...(draft.kind === 'api' && !draft.database ? { parameters: parameterSchema(fields, draft.parameters) } : {}) }))
}
export function connectionTest(result: { tools?: number; status?: number; probeOnly?: boolean }, now = new Date()): NonNullable<MobileExtension['lastTest']> {
  return { state: result.probeOnly ? 'reachable' : 'verified', checkedAt: now.toISOString(), ...(result.tools !== undefined ? { tools: result.tools } : {}), ...(result.status !== undefined ? { httpStatus: result.status } : {}) }
}

/** A metadata write failure must leave the previously saved credential usable. */
export async function persistConnection(item: MobileExtension, secret: string, items: MobileExtension[], storage: {
  readSecret: (id: string) => Promise<string | null>
  writeSecret: (id: string, value: string) => Promise<void>
  save: (items: MobileExtension[]) => Promise<void>
}): Promise<MobileExtension[]> {
  item = validateExtension(item)
  const previous = secret ? await storage.readSecret(item.id) : null
  if (secret) await storage.writeSecret(item.id, secret)
  const next = [...items.filter(existing => existing.id !== item.id), item]
  try { await storage.save(next) }
  catch (error) { if (secret) await storage.writeSecret(item.id, previous ?? ''); throw error }
  return next
}

export async function removeConnection(id: string, items: MobileExtension[], storage: {
  readSecret: (id: string) => Promise<string | null>
  writeSecret: (id: string, value: string) => Promise<void>
  save: (items: MobileExtension[]) => Promise<void>
}): Promise<MobileExtension[]> {
  const previous = await storage.readSecret(id)
  await storage.writeSecret(id, '')
  const next = items.filter(item => item.id !== id)
  try { await storage.save(next) }
  catch (error) { if (previous) await storage.writeSecret(id, previous); throw error }
  return next
}
