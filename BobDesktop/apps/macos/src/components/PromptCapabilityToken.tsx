import { Fragment } from 'react'
import { PluginIcon, resolveIconFromText, resolveIntegrationIcon } from './PluginIcon'

export type PromptCapabilityKind =
  | 'plugin'
  | 'skill'
  | 'agent'
  | 'team'
  | 'workflow'
  | 'integration'
  | 'api'
  | 'mcp'
  | 'db'
  | 'audio'

const KIND_LABELS: Record<PromptCapabilityKind, string> = {
  plugin: 'Plugin',
  skill: 'Skill',
  agent: 'Agent',
  team: 'Équipe',
  workflow: 'Workflow',
  integration: 'Intégration',
  api: 'API',
  mcp: 'MCP',
  db: 'Base de données',
  audio: 'Enregistrement audio',
}

export const PROMPT_CAPABILITY_COLORS: Record<PromptCapabilityKind, string> = {
  plugin: '#5B5BD6',
  skill: '#0B8F55',
  integration: '#008A8A',
  agent: '#8A3FFC',
  team: '#C026D3',
  workflow: '#D92D20',
  api: '#C55A11',
  mcp: '#0284C7',
  db: '#8A6500',
  audio: '#C11574',
}

export function humanizeCapabilityId(id: string): string {
  const brandedWords: Record<string, string> = {
    api: 'API',
    db: 'DB',
    ibm: 'IBM',
    mcp: 'MCP',
    openai: 'OpenAI',
  }
  const leaf = id.split('/').filter(Boolean).pop() || id
  return leaf
    .replace(/^builtin-/, '')
    .replace(/^bob-work-/, '')
    .split(/[._-]+/)
    .filter(Boolean)
    .map(part => brandedWords[part.toLowerCase()] || (part.length <= 3 ? part.toUpperCase() : `${part[0].toUpperCase()}${part.slice(1)}`))
    .join(' ')
}

export function capabilityIcon(kind: PromptCapabilityKind, id: string, label: string): string {
  if (kind === 'audio') return 'meeting'
  if (kind === 'integration') return resolveIntegrationIcon(id)
  return resolveIconFromText(`${kind} ${id} ${label}`)
}

export function capabilityKindLabel(kind: PromptCapabilityKind): string {
  return KIND_LABELS[kind]
}

export function PromptCapabilityToken({
  kind,
  id,
  label,
  icon,
  detail,
  onRemove,
  rawToken,
}: {
  kind: PromptCapabilityKind
  id: string
  label?: string
  icon?: string
  detail?: string
  onRemove?: () => void
  rawToken?: string
}) {
  const displayLabel = label || (kind === 'audio' ? KIND_LABELS.audio : humanizeCapabilityId(id))
  return (
    <span
      className={`prompt-capability-token prompt-capability-token--${kind}`}
      aria-label={`${KIND_LABELS[kind]} : ${displayLabel}`}
      title={detail || `${KIND_LABELS[kind]} · ${displayLabel}`}
      data-capability-kind={kind}
      data-capability-id={id}
      data-raw-token={rawToken}
      contentEditable={rawToken ? false : undefined}
      suppressContentEditableWarning
      style={{ color: PROMPT_CAPABILITY_COLORS[kind] }}
    >
      <PluginIcon icon={icon || capabilityIcon(kind, id, displayLabel)} size="sm" className="prompt-capability-token__icon" />
      <span className="prompt-capability-token__label" style={{ color: PROMPT_CAPABILITY_COLORS[kind] }}>{displayLabel}</span>
      {onRemove ? (
        <button
          type="button"
          className="prompt-capability-token__remove"
          onMouseDown={event => event.preventDefault()}
          onClick={onRemove}
          aria-label={`Retirer ${displayLabel}`}
        >
          ×
        </button>
      ) : null}
    </span>
  )
}

export interface PromptCapabilityDescriptor {
  kind: PromptCapabilityKind
  id: string
  label?: string
  icon?: string
  detail?: string
}

export type PromptRichContentPart =
  | { kind: 'text'; value: string }
  | { kind: PromptCapabilityKind; id: string }

/**
 * Split persisted prompt text while preferring exact ids from the installed
 * capability catalog. Older editors could save plain text directly after a
 * token without a separator; the generic regex then swallowed that text into
 * the capability id. A known catalog prefix lets us recover the intended
 * boundary for those existing messages.
 */
export function parsePromptRichContent(
  text: string,
  capabilities: PromptCapabilityDescriptor[] = [],
): PromptRichContentPart[] {
  const parts: PromptRichContentPart[] = []
  const knownByKind = new Map<PromptCapabilityKind, string[]>()
  for (const capability of capabilities) {
    const ids = knownByKind.get(capability.kind) ?? []
    ids.push(capability.id)
    knownByKind.set(capability.kind, ids)
  }

  const marker = /@(plugin|skill|agent|team|workflow|integration|api|mcp|db|audio):/g
  let cursor = 0
  for (const match of text.matchAll(marker)) {
    const index = match.index ?? 0
    const kind = match[1] as PromptCapabilityKind
    const idStart = index + match[0].length
    const rest = text.slice(idStart)
    const knownId = (knownByKind.get(kind) ?? [])
      .filter(id => rest.startsWith(id))
      .sort((a, b) => b.length - a.length)[0]
    const fallbackId = rest.match(/^[A-Za-z0-9._/-]+/)?.[0]
    const id = knownId ?? fallbackId
    if (!id) continue
    if (index > cursor) parts.push({ kind: 'text', value: text.slice(cursor, index) })
    parts.push({ kind, id })
    cursor = idStart + id.length
  }
  if (cursor < text.length) parts.push({ kind: 'text', value: text.slice(cursor) })
  return parts
}

export function PromptRichContent({
  text,
  recordings = [],
  capabilities = [],
}: {
  text: string
  recordings?: Array<{ id: string; label?: string; detail?: string }>
  capabilities?: PromptCapabilityDescriptor[]
}) {
  const parts = parsePromptRichContent(text, capabilities)
  const inlineRecordingIds = new Set<string>()
  for (const part of parts) if (part.kind === 'audio') inlineRecordingIds.add(part.id)

  const recordingById = new Map(recordings.map(recording => [recording.id, recording]))
  const capabilityByKey = new Map(capabilities.map(capability => [`${capability.kind}:${capability.id}`, capability]))
  const legacyRecordings = recordings.filter(recording => !inlineRecordingIds.has(recording.id))

  return (
    <span className="prompt-rich-content">
      {legacyRecordings.map(recording => (
        <Fragment key={`audio:${recording.id}`}>
          <PromptCapabilityToken kind="audio" id={recording.id} label={recording.label} detail={recording.detail} />{' '}
        </Fragment>
      ))}
      {parts.map((part, index) => part.kind === 'text'
        ? <Fragment key={`text:${index}`}>{index > 0 && /^[A-Za-z0-9À-ÿ]/.test(part.value) ? ` ${part.value}` : part.value}</Fragment>
        : (
          <Fragment key={`${part.kind}:${part.id}:${index}`}>
            <PromptCapabilityToken
              kind={part.kind}
              id={part.id}
              label={part.kind === 'audio' ? recordingById.get(part.id)?.label : capabilityByKey.get(`${part.kind}:${part.id}`)?.label}
              detail={part.kind === 'audio' ? recordingById.get(part.id)?.detail : capabilityByKey.get(`${part.kind}:${part.id}`)?.detail}
              icon={capabilityByKey.get(`${part.kind}:${part.id}`)?.icon}
            />
          </Fragment>
        ))}
    </span>
  )
}
