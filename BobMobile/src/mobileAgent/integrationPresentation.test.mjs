import test from 'node:test'
import assert from 'node:assert/strict'
import { databaseDraft, canUseSavedConnectionAccess, connectionTab, connectionTemplate, connectionState, connectionTest, parameterFields, parameterSchema, publicHeaders, persistConnection, removeConnection, validatedConnection } from './integrationPresentation.ts'
import { integrationPreset } from './integrationCatalog.ts'
import { integrationUxCopy } from './integrationUxCopy.ts'
import { validateExtension } from './extensions.ts'
import { parseExtensionSnapshot } from './extensionSnapshot.ts'

const preset = name => ({ ...integrationPreset(name, 'connection', 'fr'), endpoint: 'https://service.example' })
const personal = { id: 'personal', kind: 'skill', name: 'Personnel', description: '', instructions: 'Personal notes', enabled: true }

test('legacy connections retain their category and configurable service identity without migration or rewriting', () => {
  for (const name of ['supabase', 'postgrest', 'turso', 'neon']) { assert.equal(connectionTab(preset(name)), 'db'); assert.equal(connectionTemplate(preset(name)), name) }
  assert.equal(connectionTab(preset('mcp')), 'mcp')
  assert.equal(connectionTab(preset('rest')), 'apis')
  assert.equal(connectionTemplate(integrationPreset('github', 'old-github', 'fr')), 'github')
  assert.equal(connectionTemplate(integrationPreset('notion', 'old-notion', 'fr')), 'notion')
  assert.equal(connectionTemplate(preset('graphql')), 'graphql'); assert.equal(connectionTemplate(preset('webhook')), 'webhook')
  assert.equal(connectionState(preset('supabase')), 'configured')
})

test('connection verification is persisted distinctly from reachability, failures and activation', () => {
  const verified = connectionTest({ tools: 5 }, new Date('2026-12-21T20:00:00Z'))
  const item = validateExtension({ ...preset('supabase'), lastTest: verified })
  assert.equal(connectionState(item), 'verified')
  const snapshot = parseExtensionSnapshot(JSON.stringify({ version: 1, revision: 1, items: [item] }))
  assert.deepEqual(snapshot.items[0].lastTest, verified)
  assert.equal(connectionState({ ...item, enabled: false }), 'disabled')
  assert.equal(connectionState({ ...item, lastTest: connectionTest({ status: 405, probeOnly: true }) }), 'reachable')
  assert.equal(connectionState({ ...item, lastTest: { state: 'failed', checkedAt: verified.checkedAt } }), 'failed')
  assert.throws(() => validateExtension({ ...item, lastTest: { state: 'verified', checkedAt: 'not-a-date' } }))
  assert.throws(() => validateExtension({ ...item, lastTest: { ...verified, httpStatus: 999 } }))
  assert.equal(JSON.stringify(validateExtension({ ...item, lastTest: { ...verified, secret: 'must-not-persist' } })).includes('must-not-persist'), false)
})

test('structured parameter editing preserves nested schemas, enums and existing validation constraints', () => {
  const schema = { type: 'object', properties: { query: { type: 'string', minLength: 5 }, variables: { type: 'object', properties: { city: { type: 'string', enum: ['Paris', 'Lyon'] } }, additionalProperties: false } }, required: ['query'], additionalProperties: false, title: 'Existing GraphQL action' }
  const fields = parameterFields(schema)
  assert.deepEqual(parameterSchema(fields, schema), schema)
  fields[0].name = 'document'
  const renamed = parameterSchema(fields, schema)
  assert.equal(renamed.properties.document.minLength, 5); assert.deepEqual(renamed.required, ['document'])
  assert.deepEqual(renamed.properties.variables, schema.properties.variables)
  assert.throws(() => parameterSchema([{ ...fields[0], name: '' }]))
  assert.throws(() => parameterSchema([fields[0], fields[0]]))
  assert.throws(() => publicHeaders([{ name: 'X-Version', value: '1' }, { name: 'x-version', value: '2' }]))
  assert.throws(() => validatedConnection(preset('rest'), [], [{ name: 'Authorization', value: 'not-public' }]))
})

test('saving or deleting a connection preserves all other skills and connectors and rolls back credentials after storage errors', async () => {
  const secrets = new Map([['connection', 'old-secret']]); let saved
  const storage = { readSecret: async id => secrets.get(id) ?? null, writeSecret: async (id, value) => { value ? secrets.set(id, value) : secrets.delete(id) }, save: async items => { saved = items } }
  const other = { ...preset('mcp'), id: 'other-connection' }, item = preset('supabase'), original = [personal, other]
  const next = await persistConnection(item, 'new-secret', original, storage)
  assert.deepEqual(next.slice(0, 2), original); assert.equal(secrets.get('connection'), 'new-secret')
  assert.deepEqual(saved, next)
  storage.save = async () => { throw Error('disk full') }
  await assert.rejects(persistConnection({ ...item, name: 'Renamed' }, 'replacement', next, storage))
  assert.equal(secrets.get('connection'), 'new-secret')
  await assert.rejects(removeConnection('connection', next, storage))
  assert.equal(secrets.get('connection'), 'new-secret')
  storage.save = async items => { saved = items }
  assert.deepEqual(await removeConnection('connection', next, storage), original)
  assert.equal(secrets.has('connection'), false); assert.deepEqual(saved, original)
})

test('all integration journey labels are localized in French, English and Spanish', () => {
  for (const language of ['fr', 'en', 'es']) {
    assert.deepEqual(Object.keys(integrationUxCopy(language)), Object.keys(integrationUxCopy('fr')))
    assert.ok(Object.values(integrationUxCopy(language)).every(value => typeof value === 'string' && value.trim()))
  }
})

test('database type changes preserve identity and custom names without reusing another provider configuration or saved credential', () => {
  const original = { ...preset('supabase'), name: 'Clients', endpoint: 'https://old.example/rest/v1', headers: { 'X-Project': 'old' }, lastTest: connectionTest({ tools: 3 }) }
  const next = databaseDraft(original, 'turso', 'fr')
  assert.equal(next.id, original.id); assert.equal(next.name, 'Clients'); assert.equal(next.database, 'turso')
  assert.equal(next.endpoint, ''); assert.equal(next.headers, undefined); assert.equal(next.lastTest, undefined)
  assert.equal(next.auth, 'bearer'); assert.equal(next.headerName, undefined)
  assert.equal(canUseSavedConnectionAccess(next, original), false)
  assert.equal(canUseSavedConnectionAccess(original, original), true)
  assert.equal(canUseSavedConnectionAccess(original), false)
  assert.equal(databaseDraft(integrationPreset('supabase', 'new', 'fr'), 'neon', 'fr').name, 'Neon / PostgreSQL HTTP')
  assert.strictEqual(databaseDraft(original, 'supabase', 'fr'), original)
})
