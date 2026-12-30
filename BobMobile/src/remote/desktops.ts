import { parseConnectionLink } from '../api.ts'
import type { Connection } from '../types'

export interface DesktopProfile { id: string; name: string; serverUrl: string; createdAt: string; lastUsedAt: string }
interface Index { version: 1; revision: number; activeId: string | null; items: Omit<DesktopProfile, 'serverUrl'>[] }
export interface DesktopLibrary { profiles: DesktopProfile[]; activeId: string | null }
export interface DesktopStorage {
  readSlot(slot: number): Promise<string | null>
  writeSlot(slot: number, value: string): Promise<void>
  readSecret(key: string): Promise<string | null>
  writeSecret(key: string, value: string): Promise<void>
  deleteSecret(key: string): Promise<void>
}
export const LEGACY_CONNECTION_KEY = 'bob_mobile_connection_v1'
const key = (id: string) => `bob_mobile_desktop_${id}`
const validId = (value: unknown): value is string => typeof value === 'string' && /^[a-z0-9_-]{1,80}$/.test(value)
export function desktopName(value: string, connection?: Connection): string {
  const name = value.replace(/[\x00-\x1f\x7f]/g, '').trim().slice(0, 60)
  return name || (connection ? new URL(connection.serverUrl).host : 'Bob Desktop')
}
export function validateDesktopConnection(value: unknown): Connection {
  const v = value as Connection
  if (!v || typeof v.serverUrl !== 'string' || typeof v.accessToken !== 'string') throw new Error('desktop-storage')
  return parseConnectionLink(`${v.serverUrl}/#token=${encodeURIComponent(v.accessToken)}`)
}

/** Credentials live in separate encrypted records; journals contain only labels and IDs. */
export class DesktopStore {
  private index: Index = { version: 1, revision: 0, activeId: null, items: [] }
  private queue: Promise<unknown> = Promise.resolve()
  private loaded = false
  private readonly io: DesktopStorage
  private readonly newId: () => string
  constructor(io: DesktopStorage, newId: () => string = () => `d${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 12)}`) { this.io = io; this.newId = newId }
  private serial<T>(work: () => Promise<T>): Promise<T> {
    const result = this.queue.then(work); this.queue = result.catch(() => {}); return result
  }
  private async write(next: Index) {
    const saved = { ...next, revision: this.index.revision + 1 }
    await this.io.writeSlot(saved.revision % 2, JSON.stringify(saved)); this.index = saved
  }
  private async snapshot(): Promise<DesktopLibrary> {
    const profiles: DesktopProfile[] = []
    for (const item of this.index.items) {
      const raw = await this.io.readSecret(key(item.id))
      if (!raw) throw new Error('desktop-credential-unavailable')
      const connection = validateDesktopConnection(JSON.parse(raw))
      profiles.push({ ...item, serverUrl: connection.serverUrl })
    }
    return { profiles, activeId: this.index.activeId }
  }
  load(): Promise<DesktopLibrary> { return this.serial(async () => {
    if (this.loaded) return this.snapshot()
    const slots = await Promise.all([0, 1].map(slot => this.io.readSlot(slot)))
    const valid: Index[] = []
    for (const raw of slots) {
      if (raw === null) continue
      try {
        const v = JSON.parse(raw) as Index
        if (v.version !== 1 || !Number.isSafeInteger(v.revision) || v.revision < 0 || !Array.isArray(v.items) || v.items.length > 50 || new Set(v.items.map(p => p.id)).size !== v.items.length) throw new Error()
        if (v.items.some(p => !validId(p.id) || typeof p.name !== 'string' || p.name !== desktopName(p.name) || !p.name || !Number.isFinite(Date.parse(p.createdAt)) || !Number.isFinite(Date.parse(p.lastUsedAt)))) throw new Error()
        if (v.activeId !== null && !v.items.some(p => p.id === v.activeId)) throw new Error()
        valid.push(v)
      } catch { /* Recover from an interrupted journal write. */ }
    }
    if (!valid.length && slots.some(s => s !== null)) throw new Error('desktop-storage')
    this.index = valid.sort((a, b) => b.revision - a.revision)[0] ?? this.index
    if (!valid.length) {
      const legacy = await this.io.readSecret(LEGACY_CONNECTION_KEY)
      if (legacy) {
        const connection = validateDesktopConnection(JSON.parse(legacy)), id = this.newId(), now = new Date().toISOString()
        await this.io.writeSecret(key(id), JSON.stringify(connection))
        await this.write({ ...this.index, activeId: id, items: [{ id, name: desktopName('', connection), createdAt: now, lastUsedAt: now }] })
        // Only retire the legacy pointer after both recoverable revisions exist.
        await this.write(this.index)
        await this.io.deleteSecret(LEGACY_CONNECTION_KEY).catch(() => {})
      }
    }
    const library = await this.snapshot(); this.loaded = true; return library
  }) }
  get(id: string): Promise<Connection> { return this.serial(async () => {
    if (!this.loaded || !this.index.items.some(p => p.id === id)) throw new Error('desktop-not-found')
    const raw = await this.io.readSecret(key(id)); if (!raw) throw new Error('desktop-credential-unavailable')
    return validateDesktopConnection(JSON.parse(raw))
  }) }
  save(connection: Connection, name = '', existingId?: string): Promise<DesktopLibrary> { return this.serial(async () => {
    if (!this.loaded) throw new Error('desktop-storage')
    const next = validateDesktopConnection(connection)
    let id = existingId
    if (id && !this.index.items.some(p => p.id === id)) throw new Error('desktop-not-found')
    // A changed tunnel URL keeps the profile. A rotated token at the same URL also updates it.
    if (!id) for (const p of this.index.items) {
      const raw = await this.io.readSecret(key(p.id)); if (!raw) continue
      const saved = validateDesktopConnection(JSON.parse(raw))
      if (saved.serverUrl === next.serverUrl || saved.accessToken === next.accessToken) { id = p.id; break }
    }
    const old = this.index.items.find(p => p.id === id)
    if (!old && this.index.items.length >= 50) throw new Error('desktop-limit')
    id ??= this.newId(); if (!validId(id)) throw new Error('desktop-storage')
    const now = new Date().toISOString(), profile = { id, name: name.trim() ? desktopName(name) : old?.name ?? desktopName('', next), createdAt: old?.createdAt ?? now, lastUsedAt: now }
    await this.io.writeSecret(key(id), JSON.stringify(next))
    await this.write({ ...this.index, activeId: id, items: [...this.index.items.filter(p => p.id !== id), profile] })
    return this.snapshot()
  }) }
  select(id: string | null): Promise<DesktopLibrary> { return this.serial(async () => {
    if (!this.loaded || (id !== null && !this.index.items.some(p => p.id === id))) throw new Error('desktop-not-found')
    await this.write({ ...this.index, activeId: id, items: this.index.items.map(p => p.id === id ? { ...p, lastUsedAt: new Date().toISOString() } : p) }); return this.snapshot()
  }) }
  rename(id: string, name: string): Promise<DesktopLibrary> { return this.serial(async () => {
    if (!this.loaded || !this.index.items.some(p => p.id === id) || !name.trim()) throw new Error('desktop-not-found')
    await this.write({ ...this.index, items: this.index.items.map(p => p.id === id ? { ...p, name: desktopName(name) } : p) }); return this.snapshot()
  }) }
  remove(id: string): Promise<DesktopLibrary> { return this.serial(async () => {
    if (!this.loaded) throw new Error('desktop-storage')
    await this.write({ ...this.index, activeId: this.index.activeId === id ? null : this.index.activeId, items: this.index.items.filter(p => p.id !== id) })
    await this.write(this.index)
    await this.io.deleteSecret(key(id)).catch(() => {})
    return this.snapshot()
  }) }
  update(id: string, connection: Connection): Promise<DesktopLibrary> { return this.serial(async () => {
    if (!this.loaded || !this.index.items.some(p => p.id === id)) throw new Error('desktop-not-found')
    await this.io.writeSecret(key(id), JSON.stringify(validateDesktopConnection(connection)))
    return this.snapshot()
  }) }
}
