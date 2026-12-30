import type { BobSlashCommand } from '@bob-work/shared-types'

/** An empty advertised list is authoritative; never refill it with CLI commands. */
export function acpCommandsFromPayload(payload: Record<string, unknown> | undefined): BobSlashCommand[] | null {
  if (!Array.isArray(payload?.availableCommands)) return null
  const seen = new Set<string>()
  return payload.availableCommands.slice(0, 400).flatMap(raw => {
    if (!raw || typeof raw !== 'object') return []
    const value = raw as Record<string, unknown>
    if (typeof value.name !== 'string' || !value.name.trim()) return []
    const name = value.name.trim().replace(/^\//, '')
    if (/\s/.test(name) || seen.has(name)) return []
    seen.add(name)
    return [{ name, description: typeof value.description === 'string' ? value.description : '', source: 'acp' }]
  })
}
