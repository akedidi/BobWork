import test from 'node:test'
import assert from 'node:assert/strict'
import { DesktopStore, LEGACY_CONNECTION_KEY } from './desktops.ts'
const first = { serverUrl: 'https://personal.example', accessToken: 'private-personal' }
const second = { serverUrl: 'https://office.example', accessToken: 'private-office' }
function fixture() {
  const slots = new Map(), secrets = new Map(); let id = 0, failWrite = false
  const io = { readSlot: async s => slots.get(s) ?? null, writeSlot: async (s,v) => { if (failWrite) throw Error('disk'); slots.set(s,v) }, readSecret: async k => secrets.get(k) ?? null, writeSecret: async (k,v) => { secrets.set(k,v) }, deleteSecret: async k => { secrets.delete(k) } }
  return { slots, secrets, io, store: new DesktopStore(io, () => `d${++id}`), setFail: v => { failWrite = v } }
}
test('migrates a single legacy desktop without exposing credentials in either journal', async () => {
  const f = fixture(); f.secrets.set(LEGACY_CONNECTION_KEY, JSON.stringify(first))
  const library = await f.store.load()
  assert.equal(library.profiles.length, 1); assert.equal(library.activeId, 'd1')
  assert.deepEqual(await f.store.get('d1'), first)
  assert.equal(f.secrets.has(LEGACY_CONNECTION_KEY), false)
  for (const journal of f.slots.values()) { assert.ok(!journal.includes(first.accessToken)); assert.ok(!journal.includes(first.serverUrl)) }
  assert.deepEqual(await new DesktopStore(f.io).load(), library)
})
test('keeps two desktops, switches and restores the selected desktop after restart', async () => {
  const f = fixture(); await f.store.load(); await f.store.save(first, 'Mac personnel'); await f.store.save(second, 'Bureau')
  let saved = await f.store.select('d1'); assert.equal(saved.profiles.length, 2); assert.equal(saved.activeId, 'd1')
  const restarted = new DesktopStore(f.io); saved = await restarted.load()
  assert.equal(saved.activeId,'d1'); assert.deepEqual(await restarted.get('d2'), second)
  assert.equal((await restarted.select('d2')).activeId,'d2')
})
test('updates a refreshed tunnel or rotated token in the same named profile', async () => {
  const f = fixture(); await f.store.load(); await f.store.save(first,'Maison')
  let saved = await f.store.save({ ...first, serverUrl: 'https://new-tunnel.example' })
  assert.equal(saved.profiles.length,1); assert.equal(saved.profiles[0].name,'Maison'); assert.equal(saved.activeId,'d1')
  saved = await f.store.save({ serverUrl: 'https://new-tunnel.example', accessToken: 'rotated' })
  assert.equal(saved.profiles.length,1); assert.equal((await f.store.get('d1')).accessToken,'rotated')
})
test('a background endpoint update never selects another desktop', async () => {
  const f = fixture(); await f.store.load(); await f.store.save(first); await f.store.save(second)
  const saved = await f.store.update('d1',{ ...first, serverUrl:'https://updated.example' })
  assert.equal(saved.activeId,'d2'); assert.equal(saved.profiles[0].serverUrl,'https://updated.example')
})
test('rename persists, disconnect retains profiles and forgetting never touches other credentials', async () => {
  const f = fixture(); await f.store.load(); await f.store.save(first); await f.store.save(second)
  assert.equal((await f.store.rename('d1','  Mon Mac  ')).profiles[0].name,'Mon Mac')
  assert.equal((await f.store.select(null)).profiles.length,2)
  await f.store.select('d2'); const saved = await f.store.remove('d1')
  assert.equal(saved.activeId,'d2'); assert.equal(saved.profiles.length,1)
  assert.deepEqual(await f.store.get('d2'),second); assert.equal(f.secrets.has('bob_mobile_desktop_d1'),false)
  assert.deepEqual(await new DesktopStore(f.io).load(),saved)
})
test('interrupted writes recover the previous revision and failed migration retains the legacy connection', async () => {
  const f = fixture(); await f.store.load(); await f.store.save(first); await f.store.save(second)
  f.slots.set(0,'{interrupted'); const restored = await new DesktopStore(f.io).load()
  assert.equal(restored.activeId,'d1'); assert.equal(restored.profiles.length,1)
  const g = fixture(); g.secrets.set(LEGACY_CONNECTION_KEY,JSON.stringify(first)); g.setFail(true)
  await assert.rejects(g.store.load()); assert.ok(g.secrets.has(LEGACY_CONNECTION_KEY))
  g.setFail(false); assert.equal((await g.store.load()).profiles.length,1)
})
test('serial concurrent changes preserve all desktop entries and failed saves keep selection', async () => {
  const f = fixture(); await f.store.load(); await Promise.all([f.store.save(first,'Home'),f.store.save(second,'Work')])
  assert.equal((await f.store.load()).profiles.length,2)
  f.setFail(true); await assert.rejects(f.store.select('d1')); f.setFail(false)
  assert.equal((await f.store.load()).activeId,'d2')
})
test('invalid links, unknown IDs, inaccessible secrets and corrupt journals fail safely', async () => {
  const f = fixture(); await f.store.load()
  await assert.rejects(f.store.save({serverUrl:'https://user:password@evil.example',accessToken:'key'}))
  await assert.rejects(f.store.select('../x')); await f.store.save(first)
  f.secrets.delete('bob_mobile_desktop_d1'); await assert.rejects(new DesktopStore(f.io).load())
  const g = fixture(); g.slots.set(0,'{broken'); await assert.rejects(g.store.load())
})
