import { qualityCopy } from './mobileAgent/qualityCopy.ts'
import { publicBobPayload } from './bob/metrics.ts'
import { bobFeatureCopy } from './bob/copy.ts'
import type { BobActivityPayload, TaskEvent } from './types.ts'
import type { Language } from './i18n'

export interface ActivityEvent {
  id: string
  eventType: string
  createdAt?: string
  toolName?: string
  title?: string
  content?: string
  taskId?: string
  callId?: string
  messageIndex?: number
  payload?: Record<string, unknown>
}

const fr = {
  title: 'Détail de l’activité', live: 'En cours', empty: 'Bob prépare la demande…',
  earlier: 'Voir les étapes précédentes', details: 'Détails', unavailable: 'Heure non disponible',
  loadFailed: 'Historique momentanément indisponible', retry: 'Réessayer',
  started: 'Demande démarrée', completed: 'Demande terminée', interrupted: 'Demande interrompue', failed: 'Demande en échec',
  toolStarted: 'Outil démarré', toolDone: 'Outil terminé', toolFailed: 'Outil en échec', toolProgress: 'Outil en cours',
  read: 'Fichier lu', reading: 'Lecture du fichier', write: 'Fichier modifié', writing: 'Écriture du fichier',
  search: 'Recherche terminée', searching: 'Recherche en cours', command: 'Commande terminée', commandFailed: 'Commande en échec',
  plan: 'Plan mis à jour', planning: 'Mise à jour du plan', skill: 'Référence du skill lue',
}
type Copy = { [K in keyof typeof fr]: string }
const en: Copy = {
  title: 'Activity details', live: 'In progress', empty: 'Bob is preparing the request…',
  earlier: 'Show earlier steps', details: 'Details', unavailable: 'Time unavailable',
  loadFailed: 'Activity history is temporarily unavailable', retry: 'Retry',
  started: 'Request started', completed: 'Request completed', interrupted: 'Request interrupted', failed: 'Request failed',
  toolStarted: 'Tool started', toolDone: 'Tool completed', toolFailed: 'Tool failed', toolProgress: 'Tool in progress',
  read: 'File read', reading: 'Reading file', write: 'File modified', writing: 'Writing file',
  search: 'Search completed', searching: 'Searching', command: 'Command completed', commandFailed: 'Command failed',
  plan: 'Plan updated', planning: 'Updating plan', skill: 'Skill reference read',
}
const es: Copy = {
  title: 'Detalle de la actividad', live: 'En curso', empty: 'Bob está preparando la solicitud…',
  earlier: 'Ver pasos anteriores', details: 'Detalles', unavailable: 'Hora no disponible',
  loadFailed: 'El historial no está disponible temporalmente', retry: 'Reintentar',
  started: 'Solicitud iniciada', completed: 'Solicitud terminada', interrupted: 'Solicitud interrumpida', failed: 'Solicitud fallida',
  toolStarted: 'Herramienta iniciada', toolDone: 'Herramienta terminada', toolFailed: 'Herramienta fallida', toolProgress: 'Herramienta en curso',
  read: 'Archivo leído', reading: 'Leyendo archivo', write: 'Archivo modificado', writing: 'Escribiendo archivo',
  search: 'Búsqueda terminada', searching: 'Buscando', command: 'Comando terminado', commandFailed: 'Comando fallido',
  plan: 'Plan actualizado', planning: 'Actualizando plan', skill: 'Referencia del skill leída',
}
export const activityCopy = (language: Language): Copy => ({ fr, en, es })[language]

// The activity journal contains observable operations, never model reasoning tokens.
export function isVisibleActivity(event: Pick<ActivityEvent, 'eventType'>): boolean {
  return !['analysis', 'reasoning', 'thinking', 'text', 'content', 'usage', 'message_started', 'message_finished', 'connected'].includes(event.eventType)
}

export function safeActivityDetail(value: unknown): string {
  const text = typeof value === 'string' ? value : JSON.stringify(value, (key, entry) => /^(?:authorization|api[-_]?key|access[-_]?token|refresh[-_]?token|password|client[-_]?secret)$/i.test(key) ? '[redacted]' : entry, 2) ?? ''
  return text
    .replace(/\bbob_prod_[A-Za-z0-9_-]+/g, '[redacted]')
    .replace(/\b(?:Bearer|apikey)\s+[A-Za-z0-9_.~+\/-]{12,}/gi, '[redacted]')
    .replace(/((?:["']?(?:api[-_]?key|access[-_]?token|refresh[-_]?token|password|client[-_]?secret|authorization)["']?)\s*[:=]\s*)(?:"[^"\n]*"|'[^'\n]*'|[^\s,}\n]+)/gi, '$1"[redacted]"')
    .slice(0, 16_000)
}

export function activityFailed(event: ActivityEvent): boolean {
  return /(?:error|failed|cancelled|interrupted)/.test(event.eventType)
}

export function activityTitle(event: ActivityEvent, language: Language): string {
  const c = activityCopy(language), failed = activityFailed(event), started = event.eventType === 'tool_started'
  const q = qualityCopy(language)
  const qualityTitles: Record<string, string> = { result_evaluated: q.evaluated, model_retry: q.retry, tool_reused: q.reused, tool_recovered: q.recovered, recovery_started: q.recovery }
  if (qualityTitles[event.eventType]) return qualityTitles[event.eventType]!
  const b = bobFeatureCopy(language)
  const sessionTitles: Record<string, string> = { session_started: `${b.transport} · ${c.started}`, session_resumed: `${b.transport} · ${b.mobileReference}`, session_closed: event.payload?.status && event.payload.status !== 'acknowledged' ? b.closureUnconfirmed : b.closure, session_closing: `${b.transport}…`, session_metrics: b.observedDuration, compaction_policy: b.compaction, compaction_started: `${b.compaction}…`, compaction_completed: `${b.compaction} · ${c.completed}`, compaction_failed: `${b.compaction} · ${c.failed}`, hook_started: `${b.hook}…`, hook_finished: `${b.hook} · ${c.completed}`, hook_error: `${b.hook} · ${c.failed}`, protection_error: `${b.status} · ${c.failed}`, protection_finished: b.status }
  if (sessionTitles[event.eventType]) return sessionTitles[event.eventType]!
  if (event.title?.trim() && event.title !== event.toolName) return safeActivityDetail(event.title)
  let args: Record<string, unknown> = {}
  try { args = JSON.parse(event.content ?? '{}') } catch { /* Non-JSON tool output. */ }
  const path = typeof args?.path === 'string' ? ` : ${args.path}` : ''
  if (event.toolName) {
    if (failed) return `${event.toolName === 'run_command' ? c.commandFailed : c.toolFailed} : ${event.toolName}${path}`
    if (['update_plan', 'update_todo_list', 'todo_write'].includes(event.toolName)) return started ? c.planning : c.plan
    if (event.toolName === 'read_file') return `${started ? c.reading : c.read}${path}`
    if (event.toolName === 'read_skill_resource') return `${started ? c.toolStarted : c.skill}${path}`
    if (['write_file', 'edit_file'].includes(event.toolName)) return `${started ? c.writing : c.write}${path}`
    if (['list_files', 'list_dir', 'glob', 'grep', 'web_search'].includes(event.toolName)) return `${started ? c.searching : c.search}${path}`
    if (event.toolName === 'run_command') return started ? `${c.toolStarted} : run_command` : c.command
    return `${started ? c.toolStarted : event.eventType === 'tool_progress' ? c.toolProgress : c.toolDone} : ${event.toolName}`
  }
  return ({ run_started: c.started, run_finished: c.completed, run_interrupted: c.interrupted, task_completed: c.completed, task_started: c.started, error: c.failed, task_failed: c.failed } as Record<string, string>)[event.eventType] ?? event.eventType.replace(/_/g, ' ')
}

export function activityTime(event: ActivityEvent, language: Language): string {
  if (!event.createdAt || !Number.isFinite(Date.parse(event.createdAt))) return '—'
  return new Date(event.createdAt).toLocaleTimeString(({ fr: 'fr-FR', en: 'en-GB', es: 'es-ES' })[language], { hour: '2-digit', minute: '2-digit' })
}

export function taskActivity(event: TaskEvent): ActivityEvent {
  return { payload: publicBobPayload(event.type, event.payload), id: event.id, eventType: event.type, createdAt: event.createdAt, taskId: event.taskId, title: event.title ?? undefined, content: event.content ? safeActivityDetail(event.content) : undefined, toolName: event.toolName ?? undefined }
}

export function liveActivity(event: BobActivityPayload, id: string, sentAt: string): ActivityEvent {
  return { payload: publicBobPayload(event.eventType || event.type || 'step', event.payload), id, eventType: event.eventType || event.type || 'step', createdAt: sentAt, taskId: event.taskId ?? event.sessionId, title: event.title ?? undefined, toolName: event.toolName ?? undefined, content: event.content ? safeActivityDetail(event.content) : undefined }
}

/** Reconcile live events with durable task history by occurrence, preserving repeated reads. */
export function mergeActivity(history: ActivityEvent[], live: ActivityEvent[]): ActivityEvent[] {
  const signature = (event: ActivityEvent) => JSON.stringify([event.taskId, event.eventType, event.toolName ?? '', event.title ?? '', event.content ?? ''])
  const matches = new Map<string, ActivityEvent[]>()
  for (const event of history) { const key = signature(event); matches.set(key, [...(matches.get(key) ?? []), event]) }
  const pending = live.filter(event => {
    const candidates = matches.get(signature(event)) ?? []
    const time = Date.parse(event.createdAt ?? '')
    // Durable and live timestamps are captured by the Mac around the same emit.
    // A later identical operation must stay visible while its history catches up.
    const index = candidates.findIndex(saved => Math.abs(Date.parse(saved.createdAt ?? '') - time) < 1500)
    if (index < 0) return true
    candidates.splice(index, 1); return false
  })
  return [...history, ...pending].filter(isVisibleActivity).sort((a, b) => (Date.parse(a.createdAt ?? '') || 0) - (Date.parse(b.createdAt ?? '') || 0))
}
