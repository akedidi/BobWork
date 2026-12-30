export type FileVisualKind =
  | 'image'
  | 'folder'
  | 'pdf'
  | 'document'
  | 'spreadsheet'
  | 'presentation'
  | 'archive'
  | 'code'
  | 'audio'
  | 'video'
  | 'generic'

const IMAGE_EXTENSIONS = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp', 'heic', 'avif'])
const DOCUMENT_EXTENSIONS = new Set(['doc', 'docx', 'rtf', 'odt', 'pages', 'txt', 'md', 'markdown'])
const SPREADSHEET_EXTENSIONS = new Set(['xls', 'xlsx', 'xlsm', 'ods', 'numbers', 'csv', 'tsv'])
const PRESENTATION_EXTENSIONS = new Set(['ppt', 'pptx', 'odp', 'key'])
const ARCHIVE_EXTENSIONS = new Set(['zip', 'rar', '7z', 'tar', 'gz', 'bz2', 'xz'])
const CODE_EXTENSIONS = new Set([
  'js', 'jsx', 'ts', 'tsx', 'py', 'rs', 'go', 'java', 'rb', 'php', 'sql', 'sh', 'json', 'yaml', 'yml', 'toml', 'xml', 'html', 'htm', 'css',
])
const AUDIO_EXTENSIONS = new Set(['mp3', 'm4a', 'wav', 'aac', 'ogg', 'flac'])
const VIDEO_EXTENSIONS = new Set(['mp4', 'mov', 'm4v', 'webm', 'avi', 'mkv'])

export function getFileName(path: string): string {
  const normalized = path.replace(/\\/g, '/')
  return normalized.split('/').pop() || path
}

export function getFileExtension(path: string): string {
  const name = getFileName(path)
  const dot = name.lastIndexOf('.')
  if (dot <= 0) return ''
  return name.slice(dot + 1).toLowerCase()
}

export function isImagePath(path: string): boolean {
  return IMAGE_EXTENSIONS.has(getFileExtension(path))
}

export function getFileVisualKind(path: string, isDirectory = false): FileVisualKind {
  if (isDirectory) return 'folder'
  const ext = getFileExtension(path)
  if (IMAGE_EXTENSIONS.has(ext)) return 'image'
  if (ext === 'pdf') return 'pdf'
  if (DOCUMENT_EXTENSIONS.has(ext)) return 'document'
  if (SPREADSHEET_EXTENSIONS.has(ext)) return 'spreadsheet'
  if (PRESENTATION_EXTENSIONS.has(ext)) return 'presentation'
  if (ARCHIVE_EXTENSIONS.has(ext)) return 'archive'
  if (CODE_EXTENSIONS.has(ext)) return 'code'
  if (AUDIO_EXTENSIONS.has(ext)) return 'audio'
  if (VIDEO_EXTENSIONS.has(ext)) return 'video'
  return 'generic'
}

export function getFileTypeLabel(path: string): string {
  const ext = getFileExtension(path)
  return ext ? ext.toUpperCase() : ''
}

export interface ComposerAttachment {
  path: string
  isDirectory: boolean
  /** Only native recordings are rendered inside the enriched prompt. */
  source?: 'upload' | 'recording'
}

export function mergeAttachmentPaths(current: ComposerAttachment[], incoming: ComposerAttachment[]): ComposerAttachment[] {
  const seen = new Set(current.map(item => item.path))
  const out = [...current]
  for (const item of incoming) {
    if (seen.has(item.path)) continue
    seen.add(item.path)
    out.push(item)
  }
  return out
}

export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} o`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10_240 ? 1 : 0)} Ko`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(bytes < 10_485_760 ? 1 : 0)} Mo`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} Go`
}

export type ClipboardLike = {
  files?: ArrayLike<Blob & { name?: string; path?: string; type: string }> | null
  items?: ArrayLike<{ type: string; getAsFile: () => (Blob & { path?: string; type: string }) | null }> | null
  types?: ArrayLike<string> | null
}

function iterateClipboardFiles(data: ClipboardLike | null | undefined) {
  return Array.from(data?.files ?? [])
}

function iterateClipboardItems(data: ClipboardLike | null | undefined) {
  return Array.from(data?.items ?? [])
}

/** True when paste should be treated as attachments (not plain text). */
export function clipboardLooksLikeAttachments(data: ClipboardLike | null | undefined): boolean {
  const files = iterateClipboardFiles(data)
  const items = iterateClipboardItems(data)
  const types = Array.from(data?.types ?? [])
  const hasImage = items.some(item => item.type.startsWith('image/'))
    || files.some(file => file.type.startsWith('image/'))
  const hasPathFiles = files.some(file => Boolean(file.path))
  const hasFilesType = types.includes('Files')
    || types.some(type => /file-?url|uri-list/i.test(type))
  return hasImage || hasPathFiles || hasFilesType
}

/**
 * Resolve absolute attachment paths from a paste event / OS pasteboard.
 * Finder file copies come from `readClipboardPaths`; screenshot bitmaps are written via `writeImage`.
 */
export async function collectPasteAttachmentPaths(
  clipboardData: ClipboardLike | null | undefined,
  options: {
    readClipboardPaths: () => Promise<string[]>
    writeImage: (bytes: number[], mime: string) => Promise<string>
  },
): Promise<string[]> {
  const paths: string[] = []
  const imageWrites: Promise<string | null>[] = []

  const queueImageBlob = (blob: Blob & { type: string }, mimeHint?: string) => {
    imageWrites.push((async () => {
      try {
        const buffer = new Uint8Array(await blob.arrayBuffer())
        return await options.writeImage(Array.from(buffer), mimeHint || blob.type || 'image/png')
      } catch {
        return null
      }
    })())
  }

  for (const file of iterateClipboardFiles(clipboardData)) {
    if (file.path) {
      paths.push(file.path)
      continue
    }
    if (file.type.startsWith('image/')) queueImageBlob(file, file.type)
  }

  for (const item of iterateClipboardItems(clipboardData)) {
    if (!item.type.startsWith('image/')) continue
    const blob = item.getAsFile()
    if (!blob || blob.path) continue
    queueImageBlob(blob, item.type || blob.type)
  }

  for (const path of await Promise.all(imageWrites)) {
    if (path) paths.push(path)
  }

  try {
    paths.push(...await options.readClipboardPaths())
  } catch {
    // Pasteboard read is best-effort.
  }

  return Array.from(new Set(paths.filter(Boolean)))
}

export interface ComposerMentionCatalog {
  pluginIds?: readonly string[]
  skillSlugs?: readonly string[]
  agentIds?: readonly string[]
  teamIds?: readonly string[]
  workflowIds?: readonly string[]
}

const MENTION_ID_CHARS: Record<ComposerMentionChip['kind'], RegExp> = {
  plugin: /[A-Za-z0-9-]/,
  skill: /[A-Za-z0-9._-]/,
  integration: /[A-Za-z0-9-]/,
  api: /[A-Za-z0-9._-]/,
  mcp: /[A-Za-z0-9._-]/,
  db: /[A-Za-z0-9._-]/,
  agent: /[A-Za-z0-9._/-]/,
  team: /[A-Za-z0-9._/-]/,
  workflow: /[A-Za-z0-9._/-]/,
}

function longestKnownPrefix(rest: string, knownIds: readonly string[]): string | null {
  let best: string | null = null
  for (const id of knownIds) {
    if (!rest.startsWith(id)) continue
    if (!best || id.length > best.length) best = id
  }
  return best
}

function fallbackMentionId(rest: string, allowed: RegExp): string | null {
  let length = 0
  for (const char of rest) {
    if (!allowed.test(char)) break
    length += char.length
  }
  return length > 0 ? rest.slice(0, length) : null
}

function matchMentionId(
  rest: string,
  knownIds: readonly string[] | undefined,
  kind: ComposerMentionChip['kind'],
): string | null {
  const known = knownIds?.length ? longestKnownPrefix(rest, knownIds) : null
  if (known) return known
  return fallbackMentionId(rest, MENTION_ID_CHARS[kind])
}

function scanTypedMentions(
  text: string,
  kind: ComposerMentionChip['kind'],
  knownIds: readonly string[] | undefined,
): string[] {
  const marker = new RegExp(`@${kind}:`, 'g')
  const seen = new Set<string>()
  const out: string[] = []
  for (const match of text.matchAll(marker)) {
    const rest = text.slice(match.index! + match[0].length)
    const id = matchMentionId(rest, knownIds, kind)
    if (!id || seen.has(id)) continue
    seen.add(id)
    out.push(id)
  }
  return out
}

export function getActivePluginMention(text: string, catalog?: ComposerMentionCatalog): string | null {
  return getActivePluginMentions(text, catalog)[0] ?? null
}

/** Unique plugin ids mentioned in composer text, in appearance order. */
export function getActivePluginMentions(text: string, catalog?: ComposerMentionCatalog): string[] {
  return scanTypedMentions(text, 'plugin', catalog?.pluginIds)
}

/** Unique skill slugs mentioned in composer text, in appearance order. */
export function getActiveSkillMentions(text: string, catalog?: ComposerMentionCatalog): string[] {
  return scanTypedMentions(text, 'skill', catalog?.skillSlugs)
}

/** Unique MCP server names mentioned in composer text, in appearance order. */
export function getActiveMcpMentions(text: string): string[] {
  return uniqueMentions(text, /@mcp:([A-Za-z0-9._-]+)/g)
}

export function getActiveDbMentions(text: string): string[] {
  return uniqueMentions(text, /@db:([A-Za-z0-9._-]+)/g)
}

export type ComposerMentionChip =
  | { kind: 'plugin'; id: string }
  | { kind: 'skill'; id: string }
  | { kind: 'integration'; id: string }
  | { kind: 'api'; id: string }
  | { kind: 'mcp'; id: string }
  | { kind: 'db'; id: string }
  | { kind: 'agent'; id: string }
  | { kind: 'team'; id: string }
  | { kind: 'workflow'; id: string }

export type ComposerContentPart =
  | { type: 'text'; value: string; start: number; end: number }
  | { type: 'mention'; mention: ComposerMentionChip | { kind: 'audio'; id: string }; token: string; start: number; end: number }

const PLUGIN_MENTION_ALIASES: Record<string, string> = {
  'agentic-senior-cloud-architect': 'agentic-cloud-architect',
  'builtin-cloud-architect': 'agentic-cloud-architect',
}

function rewriteAttachedPluginMentions(text: string, catalog?: ComposerMentionCatalog): string {
  const marker = /@plugin:/g
  let result = ''
  let lastIndex = 0
  for (const match of text.matchAll(marker)) {
    const idx = match.index!
    if (lastIndex < idx) result += text.slice(lastIndex, idx)
    const rest = text.slice(idx + match[0].length)
    const id = matchMentionId(rest, catalog?.pluginIds, 'plugin')
    if (!id) {
      result += match[0]
      lastIndex = idx + match[0].length
      continue
    }
    const tail = rest.slice(id.length)
    const needsSpace = tail.length > 0 && !/^[\s@]/.test(tail)
    result += `@plugin:${id}${needsSpace ? ' ' : ''}`
    lastIndex = idx + match[0].length + id.length
  }
  if (lastIndex < text.length) result += text.slice(lastIndex)
  return result
}

/** Canonicalize historical plugin ids and keep only one mention per plugin. */
export function normalizeComposerCapabilityMentions(text: string, catalog?: ComposerMentionCatalog): string {
  const seenPlugins = new Set<string>()
  const withDetachedText = rewriteAttachedPluginMentions(text, catalog)
  let result = ''
  let lastIndex = 0
  for (const match of withDetachedText.matchAll(/@plugin:/g)) {
    const idx = match.index!
    result += withDetachedText.slice(lastIndex, idx)
    const rest = withDetachedText.slice(idx + match[0].length)
    const id = matchMentionId(rest, catalog?.pluginIds, 'plugin')
    if (!id) {
      result += match[0]
      lastIndex = idx + match[0].length
      continue
    }
    const canonical = PLUGIN_MENTION_ALIASES[id] ?? id
    if (!seenPlugins.has(canonical)) {
      seenPlugins.add(canonical)
      result += `@plugin:${canonical}`
    }
    lastIndex = idx + match[0].length + id.length
  }
  result += withDetachedText.slice(lastIndex)
  return result
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/[ \t]+\n/g, '\n')
    .trim()
}

/** All typed capability mentions for the composer preview, first-seen order. */
export function getActiveComposerMentions(text: string, catalog?: ComposerMentionCatalog): ComposerMentionChip[] {
  const chips: ComposerMentionChip[] = []
  const seen = new Set<string>()
  const pattern = /@(plugin|skill|agent|team|workflow|integration|api|mcp|db):/g
  for (const match of text.matchAll(pattern)) {
    const kind = match[1] as ComposerMentionChip['kind']
    const rest = text.slice(match.index! + match[0].length)
    const knownIds = kind === 'plugin' ? catalog?.pluginIds
      : kind === 'skill' ? catalog?.skillSlugs
        : kind === 'agent' ? catalog?.agentIds
          : kind === 'team' ? catalog?.teamIds
            : kind === 'workflow' ? catalog?.workflowIds
              : undefined
    const id = matchMentionId(rest, knownIds, kind)
    if (!id) continue
    const key = `${kind}:${id}`
    if (seen.has(key)) continue
    seen.add(key)
    chips.push({ kind, id })
  }
  return chips
}

/** Split raw composer text without moving mentions away from their authored position. */
export function getComposerContentParts(text: string, catalog?: ComposerMentionCatalog): ComposerContentPart[] {
  const parts: ComposerContentPart[] = []
  const pattern = /@(plugin|skill|agent|team|workflow|integration|api|mcp|db|audio):/g
  let cursor = 0
  for (const match of text.matchAll(pattern)) {
    const start = match.index!
    const kind = match[1] as ComposerMentionChip['kind'] | 'audio'
    const rest = text.slice(start + match[0].length)
    const knownIds = kind === 'plugin' ? catalog?.pluginIds
      : kind === 'skill' ? catalog?.skillSlugs
        : kind === 'agent' ? catalog?.agentIds
          : kind === 'team' ? catalog?.teamIds
            : kind === 'workflow' ? catalog?.workflowIds
              : undefined
    const id = kind === 'audio'
      ? fallbackMentionId(rest, /[A-Za-z0-9._-]/)
      : matchMentionId(rest, knownIds, kind)
    if (!id) continue
    const end = start + match[0].length + id.length
    if (start > cursor) parts.push({ type: 'text', value: text.slice(cursor, start), start: cursor, end: start })
    parts.push({
      type: 'mention',
      mention: { kind, id } as ComposerMentionChip,
      token: text.slice(start, end),
      start,
      end,
    })
    cursor = end
  }
  if (cursor < text.length) parts.push({ type: 'text', value: text.slice(cursor), start: cursor, end: text.length })
  return parts
}

/** Insert a capability at the current raw selection, keeping readable spacing around it. */
export function insertComposerMentionAtSelection(
  text: string,
  token: string,
  selectionStart: number,
  selectionEnd = selectionStart,
): { text: string; caret: number } {
  const start = Math.max(0, Math.min(selectionStart, text.length))
  const end = Math.max(start, Math.min(selectionEnd, text.length))
  if (text.includes(token)) return { text, caret: start }
  const before = text.slice(0, start)
  const after = text.slice(end)
  const leading = before.length > 0 && !/\s$/.test(before) ? ' ' : ''
  // Keep a real editable separator after the token, including at the end of
  // the prompt. Otherwise WebKit types into the caret anchor and the new copy
  // can inherit the token styling (or become part of the raw capability id).
  const trailing = after.length === 0 || !/^\s/.test(after) ? ' ' : ''
  const insertion = `${leading}${token}${trailing}`
  return {
    text: `${before}${insertion}${after}`,
    caret: before.length + insertion.length,
  }
}

export function composerMentionToken(mention: ComposerMentionChip): string {
  return `@${mention.kind}:${mention.id}`
}

/**
 * Remove capability directives from the user-facing editor value. The raw
 * directives stay in Composer state and are still sent to the runtime.
 */
export function getComposerVisibleText(text: string, catalog?: ComposerMentionCatalog): string {
  const ranges: Array<{ start: number; end: number }> = []
  const pattern = /@(plugin|skill|agent|team|workflow|integration|api|mcp|db):/g
  for (const match of text.matchAll(pattern)) {
    const kind = match[1] as ComposerMentionChip['kind']
    const rest = text.slice(match.index! + match[0].length)
    const knownIds = kind === 'plugin' ? catalog?.pluginIds
      : kind === 'skill' ? catalog?.skillSlugs
        : kind === 'agent' ? catalog?.agentIds
          : kind === 'team' ? catalog?.teamIds
            : kind === 'workflow' ? catalog?.workflowIds
              : undefined
    const id = matchMentionId(rest, knownIds, kind)
    if (!id) continue
    ranges.push({ start: match.index!, end: match.index! + match[0].length + id.length })
  }
  if (ranges.length === 0) return text

  let visible = ''
  let cursor = 0
  for (const range of ranges) {
    visible += text.slice(cursor, range.start)
    cursor = range.end
  }
  visible += text.slice(cursor)
  return visible
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/^[ \t]+/, '')
    .replace(/[ \t]+$/, '')
}

/** Keep selected capabilities while editing only the visible prompt copy. */
export function replaceComposerVisibleText(
  rawText: string,
  visibleText: string,
  catalog?: ComposerMentionCatalog,
): string {
  const tokens = getActiveComposerMentions(rawText, catalog).map(composerMentionToken)
  if (tokens.length === 0) return visibleText
  const body = visibleText.replace(/^[ \t]+/, '')
  return body ? `${tokens.join(' ')} ${body}` : `${tokens.join(' ')} `
}

/** Remove one mention token (and a following space) from composer text. */
export function removeComposerMention(text: string, kind: ComposerMentionChip['kind'] | 'audio', id: string): string {
  const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const pattern = new RegExp(`(?:^|\\s)@${kind}:${escaped}(?=\\s|$)`, 'g')
  return text
    .replace(pattern, match => (match.startsWith(' ') || match.startsWith('\n') ? match[0] : ''))
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/^\s+/, '')
}

function uniqueMentions(text: string, pattern: RegExp): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const match of text.matchAll(pattern)) {
    const id = match[1]
    if (seen.has(id)) continue
    seen.add(id)
    out.push(id)
  }
  return out
}
