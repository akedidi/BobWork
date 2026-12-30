import type { HistoryFiles } from './history.ts'
import { defaultSessionPolicy, sessionPolicy, type SessionPolicy } from './session.ts'
/** Two slots keep the last complete preference/transaction after an interrupted write. */
export class SessionStore<T> {
  private queue: Promise<unknown> = Promise.resolve()
  private files: HistoryFiles
  private key: string
  private validate: (raw: unknown) => T
  constructor(files: HistoryFiles, key: string, validate: (raw: unknown) => T) { if (!/^[a-z0-9-]{1,120}$/.test(key)) throw new Error('invalid-store-key'); this.files = files; this.key = key; this.validate = validate }
  private async latest(): Promise<{ revision: number; value: T } | null> {
    const slots = await Promise.all([0, 1].map(i => this.files.read(`${this.key}-${i}.json`)))
    const valid: { revision: number; value: T }[] = []
    for (const slot of slots) if (slot !== null) try { const data = JSON.parse(slot); if (data.version === 1 && Number.isSafeInteger(data.revision) && data.revision > 0) valid.push({ revision: data.revision, value: this.validate(data.value) }) } catch { /* Recover the other slot. */ }
    if (!valid.length && slots.some(s => s !== null)) throw new Error('session-storage-unavailable')
    return valid.sort((a, b) => b.revision - a.revision)[0] ?? null
  }
  async read(): Promise<T | null> { await this.queue; return (await this.latest())?.value ?? null }
  write(value: T): Promise<void> {
    const captured = JSON.parse(JSON.stringify(this.validate(value))) as T
    const task = this.queue.then(async () => { const revision = ((await this.latest())?.revision ?? 0) + 1; await this.files.write(`${this.key}-${revision % 2}.json`, JSON.stringify({ version: 1, revision, value: captured })) })
    this.queue = task.catch(() => {}); return task
  }
}
export class SessionPolicyStore extends SessionStore<SessionPolicy> {
  constructor(files: HistoryFiles) { super(files, 'session-policy', sessionPolicy) }
  async load() { return await this.read() ?? defaultSessionPolicy() }
}
