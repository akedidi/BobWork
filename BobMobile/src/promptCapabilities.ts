import type { Catalog, PromptAttachment } from './types'

export type PromptCapabilityKind =
  | 'plugin'
  | 'skill'
  | 'integration'
  | 'agent'
  | 'team'
  | 'workflow'
  | 'api'
  | 'mcp'
  | 'db'
  | 'audio'

export interface PromptCapabilityOption {
  kind: PromptCapabilityKind
  id: string
  label: string
  detail?: string | null
  icon: string
  token: string
}

export const PROMPT_CAPABILITY_COLORS: Record<PromptCapabilityKind, string> = {
  plugin: '#FFB184', skill: '#79DCB8', integration: '#7AD8E2',
  agent: '#CBB1FF', team: '#F5ACDC', workflow: '#FFA9A9',
  api: '#F3CC78', mcp: '#8AD1FF', db: '#DACD90', audio: '#FFB5CB',
}

const LIGHT_CAPABILITY_COLORS: Record<PromptCapabilityKind, string> = {
  plugin: '#953D14', skill: '#096448', integration: '#086171',
  agent: '#6941A5', team: '#983C79', workflow: '#A13636',
  api: '#855A06', mcp: '#145F91', db: '#6E5D18', audio: '#9A3B5A',
}

export function promptCapabilityAppearance(scheme: string) {
  return scheme === 'light'
    ? { colors: LIGHT_CAPABILITY_COLORS, background: '#E8E8EB' }
    : { colors: PROMPT_CAPABILITY_COLORS, background: '#393939' }
}

export const PROMPT_CAPABILITY_LABELS: Record<PromptCapabilityKind, string> = {
  plugin: 'Plugin',
  skill: 'Skill',
  integration: 'Intégration',
  agent: 'Agent',
  team: 'Équipe',
  workflow: 'Workflow',
  api: 'API',
  mcp: 'MCP',
  db: 'Base de données',
  audio: 'Enregistrement audio',
}

export const PROMPT_CAPABILITY_TOKEN_SOURCE = '@(plugin|skill|integration|agent|team|workflow|api|mcp|db|audio):([A-Za-z0-9._/-]+)'
const TOKEN_PATTERN = new RegExp(PROMPT_CAPABILITY_TOKEN_SOURCE, 'g')
const TRAILING_TOKEN_PATTERN = new RegExp(`${PROMPT_CAPABILITY_TOKEN_SOURCE}[ \\t]*$`)

export type PromptContentPart =
  | { type: 'text'; value: string }
  | { type: 'capability'; kind: PromptCapabilityKind; id: string; token: string }

export function parsePromptCapabilities(value: string): PromptContentPart[] {
  const parts: PromptContentPart[] = []
  let cursor = 0
  for (const match of value.matchAll(TOKEN_PATTERN)) {
    const start = match.index ?? 0
    if (start > cursor) parts.push({ type: 'text', value: value.slice(cursor, start) })
    parts.push({
      type: 'capability',
      kind: match[1] as PromptCapabilityKind,
      id: match[2]!,
      token: match[0],
    })
    cursor = start + match[0].length
  }
  if (cursor < value.length) parts.push({ type: 'text', value: value.slice(cursor) })
  return parts
}

export function previousPromptCapabilityRange(value: string, caret: number) {
  const offset = Math.max(0, Math.min(value.length, caret))
  const match = value.slice(0, offset).match(TRAILING_TOKEN_PATTERN)
  if (!match) return null
  let start = offset - match[0].length
  let end = offset
  if (!/[ \t]$/.test(match[0]) && /[ \t]/.test(value[end] ?? '')) end += 1
  if (start > 0 && /[ \t]/.test(value[start - 1] ?? '')) start -= 1
  return { start, end }
}

export function promptCapabilityKey(option: Pick<PromptCapabilityOption, 'kind' | 'id'>) {
  return `${option.kind}:${option.id}`
}

export function humanizePromptCapabilityId(id: string) {
  const branded: Record<string, string> = { api: 'API', db: 'DB', ibm: 'IBM', mcp: 'MCP', openai: 'OpenAI' }
  const leaf = id.split('/').filter(Boolean).pop() || id
  return leaf
    .replace(/^builtin-/, '')
    .replace(/^bob-work-/, '')
    .split(/[._-]+/)
    .filter(Boolean)
    .map(part => branded[part.toLocaleLowerCase()] || `${part.charAt(0).toUpperCase()}${part.slice(1)}`)
    .join(' ')
}

export function resolvePromptCapabilityIcon(source: string, kind: PromptCapabilityKind): string {
  const value = source.toLocaleLowerCase()
  const rules: Array<[string[], string]> = [
    [['analytics', 'data'], 'analytics'], [['github'], 'github'], [['slack'], 'slack'],
    [['teams'], 'teams'], [['outlook'], 'outlook'], [['calendar'], 'calendar'],
    [['powerpoint', 'presentation'], 'powerpoint'], [['excel', 'spreadsheet'], 'excel'],
    [['word', 'document', 'docling', 'pdf'], 'document'], [['computer'], 'computer'],
    [['chrome', 'browser'], 'browser'], [['cloud', 'aws', 'azure', 'gcp'], 'cloud'],
    [['database', 'db2', ' db '], 'database'], [['design'], 'design'],
    [['architecture'], 'architecture'], [['invest', 'financial'], 'analytics'],
    [['meeting', 'audio'], 'audio'],
  ]
  const match = rules.find(([terms]) => terms.some(term => value.includes(term)))
  return match ? match[1]! : kind
}

export function buildPromptCapabilityOptions(catalog: Catalog, attachments: PromptAttachment[] = []): PromptCapabilityOption[] {
  const options: PromptCapabilityOption[] = [
    ...catalog.plugins.map(item => ({
      kind: 'plugin' as const,
      id: item.id,
      label: item.name,
      detail: item.description,
      icon: resolvePromptCapabilityIcon(`${item.icon ?? ''} ${item.id} ${item.name} ${item.category ?? ''}`, 'plugin'),
      token: `@plugin:${item.id}`,
    })),
    ...catalog.skills.map(item => ({
      kind: 'skill' as const,
      id: item.slug,
      label: item.name,
      detail: item.description,
      icon: resolvePromptCapabilityIcon(`${item.icon ?? ''} ${item.slug} ${item.name}`, 'skill'),
      token: `@skill:${item.slug}`,
    })),
    ...catalog.integrations.filter(item => item.connected).map(item => ({
      kind: 'integration' as const,
      id: item.id,
      label: item.name,
      detail: item.accountLabel,
      icon: resolvePromptCapabilityIcon(`${item.id} ${item.name}`, 'integration'),
      token: `@integration:${item.id}`,
    })),
    ...(catalog.capabilities ?? []).map(item => ({
      kind: item.kind,
      id: item.id,
      label: item.name,
      detail: item.description,
      icon: item.kind,
      token: `@${item.kind}:${item.id}`,
    })),
    ...catalog.mcpServers.map(item => ({
      kind: 'mcp' as const,
      id: item.name,
      label: item.name,
      detail: item.transport.toUpperCase(),
      icon: 'mcp',
      token: `@mcp:${item.name}`,
    })),
    ...catalog.dbConnections.map(item => ({
      kind: 'db' as const,
      id: item.name,
      label: item.name,
      detail: item.engine.toUpperCase(),
      icon: 'database',
      token: `@db:${item.name}`,
    })),
    ...attachments.filter(item => item.mimeType?.startsWith('audio/')).map(item => ({
      kind: 'audio' as const,
      id: item.id,
      label: item.name,
      detail: PROMPT_CAPABILITY_LABELS.audio,
      icon: 'audio',
      token: `@audio:${item.id}`,
    })),
  ]
  return options
}

export function removePromptCapability(value: string, option: Pick<PromptCapabilityOption, 'token'>) {
  return value
    .replace(option.token, '')
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/[ \t]+\n/g, '\n')
    .trim()
}

export function promptHasCapability(value: string, option: Pick<PromptCapabilityOption, 'token'>) {
  return value.includes(option.token)
}

export function visiblePromptText(value: string) {
  return parsePromptCapabilities(value)
    .filter((part): part is Extract<PromptContentPart, { type: 'text' }> => part.type === 'text')
    .map(part => part.value)
    .join('')
    .replace(/[ \t]{2,}/g, ' ')
    .trim()
}
