import test from 'node:test'
import assert from 'node:assert/strict'
import http from 'node:http'
import { once } from 'node:events'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { integrationCopy, integrationPreset, integrationTemplates, neonEndpoint, normalizeIntegrationEndpoint } from './integrationCatalog.ts'
import { extensionOptions, selectedExtensions, importExtensions, validateExtension } from './extensions.ts'
import { parseExtensionSnapshot } from './extensionSnapshot.ts'
import { prepareExtensions, testMobileConnector } from './extensionTransport.ts'
import { parseMobileSlashCommand, mobileSlashCommands } from './slashCommands.ts'
import { visiblePromptText } from '../promptCapabilities.ts'

const signal = () => new AbortController().signal
const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
const preset = name => validateExtension({ ...integrationPreset(name, 'connection', 'fr'), endpoint: 'https://database.example' })
const call = (name, args) => ({ id: 'db-call', type: 'function', function: { name, arguments: JSON.stringify(args) } })
const setup = (item, extra = {}) => ({ prompt: item.database ? '@db:connection' : `@${item.kind}:connection`, items: [item], mode: 'ask', signal: signal(), readSecret: async () => 'private-connection-secret', approve: async () => true, fetcher: async () => json({}), ...extra })
const dbCall = (runtime, suffix, args = {}) => runtime.execute(call(runtime.tools.find(t => t.function.name.endsWith(suffix)).function.name, args), signal())
const tursoResult = rows => ({ results: [{ type: 'ok', response: { type: 'execute', result: { cols: [{ name: 'name' }], rows, affected_row_count: 0 } } }, { type: 'ok', response: { type: 'close' } }] })

test('ten templates are valid, localized, and preserve public configuration across imports and snapshots', () => {
  assert.equal(integrationTemplates.length, 10)
  for (const language of ['fr', 'en', 'es']) {
    assert.deepEqual(Object.keys(integrationCopy(language)), Object.keys(integrationCopy('fr')))
    for (const template of integrationTemplates) validateExtension({ ...integrationPreset(template, 'test', language), endpoint: 'https://service.example' })
  }
  const item = { ...preset('neon'), headers: { 'X-Client-Version': '1' } }
  const snapshot = parseExtensionSnapshot(JSON.stringify({ version: 1, revision: 1, items: [item] }))
  assert.deepEqual(snapshot.items[0], item)
  assert.equal(importExtensions(JSON.stringify(item), 'connection.json', () => 'imported')[0].database, 'neon')
  for (const headers of [{ Authorization: 'secret' }, { apikey: 'secret' }, { Cookie: 'secret' }, { Host: 'bad' }, { 'X-Version': 'a\r\nb' }]) assert.throws(() => validateExtension({ ...item, headers }))
  assert.throws(() => validateExtension({ ...item, database: 'unsupported' }))
  assert.equal(neonEndpoint('postgresql://user:password@ep-test.neon.tech/mydb?sslmode=require'), 'https://ep-test.neon.tech/sql')
  assert.equal(neonEndpoint('postgres://user:secret@other.example/db'), undefined)
  assert.equal(normalizeIntegrationEndpoint({ ...preset('turso'), endpoint: 'libsql://db-org.turso.io' }).endpoint, 'https://db-org.turso.io')
  assert.equal(normalizeIntegrationEndpoint({ ...preset('supabase'), endpoint: 'https://project.supabase.co' }).endpoint, 'https://project.supabase.co/rest/v1')
})

test('database mentions appear in the database category, select exact enabled connectors and keep legacy API mentions working', () => {
  const item = preset('supabase'), options = extensionOptions([item])
  assert.equal(options[0].kind, 'db'); assert.equal(options[0].token, '@db:connection')
  assert.deepEqual(selectedExtensions('@db:connection List rows', [item]), [item])
  assert.deepEqual(selectedExtensions('@api:connection Legacy mention', [item]), [item])
  assert.deepEqual(selectedExtensions('@db:connection-more', [item]), [])
  assert.deepEqual(selectedExtensions('@db:connection', [{ ...item, enabled: false }]), [])
  assert.equal(visiblePromptText('@db:connection List rows'), 'List rows')
  assert.equal(parseMobileSlashCommand('/integrations').name, 'mcp')
  assert.ok(mobileSlashCommands('fr').find(c => c.name === 'mcp').altNames.includes('integrations'))
})

test('Supabase reads are filtered GET requests, bounded to 100 rows, with credentials outside the model and approval payload', async () => {
  let sent, approved
  const runtime = await prepareExtensions(setup(preset('supabase'), { fetcher: async (url, init) => { sent = { url: new URL(url), init }; return json([{ name: 'private-connection-secret' }]) }, approve: async request => { approved = request; return true } }))
  assert.equal(runtime.tools.length, 2)
  const result = await dbCall(runtime, 'read_rows', { table: 'customers', columns: ['name'], filters: [{ column: 'city', value: 'Paris&limit=1000' }, { column: 'deleted_at', value: null }], limit: 5, orderBy: 'name' })
  assert.equal(sent.init.method, 'GET'); assert.equal(sent.init.headers.apikey, 'private-connection-secret')
  assert.equal(sent.url.pathname, '/customers'); assert.equal(sent.url.searchParams.get('city'), 'eq.Paris&limit=1000'); assert.equal(sent.url.searchParams.get('limit'), '5')
  assert.equal(sent.url.searchParams.get('deleted_at'), 'is.null'); assert.equal(sent.init.headers['Accept-Profile'], 'public')
  for (const value of [result, JSON.stringify(runtime.tools), JSON.stringify(approved)]) assert.equal(value.includes('private-connection-secret'), false)
  sent = undefined
  assert.match(await dbCall(runtime, 'read_rows', { table: 'customers', limit: 101 }), /connector-request-failed/)
  assert.equal(sent, undefined)
  assert.match(await dbCall(runtime, 'read_rows', { table: '../rpc/mutate' }), /connector-request-failed/)
})

test('PostgREST inserts, updates and deletes are Agent-only; update and delete require filters', async () => {
  const sent = []
  const runtime = await prepareExtensions(setup(preset('postgrest'), { mode: 'agent', fetcher: async (url, init) => { sent.push({ url, init }); return json([{ id: 1 }]) } }))
  assert.equal(runtime.tools.length, 5)
  assert.match(await dbCall(runtime, 'delete_rows', { table: 'customers', filters: [] }), /connector-request-failed/)
  assert.equal(sent.length, 0)
  await dbCall(runtime, 'insert_rows', { table: 'customers', rows: [{ name: 'Ada' }] })
  await dbCall(runtime, 'update_rows', { table: 'customers', filters: [{ column: 'id', value: 1 }], values: { name: 'Grace' } })
  await dbCall(runtime, 'delete_rows', { table: 'customers', filters: [{ column: 'id', value: 1 }] })
  assert.deepEqual(sent.map(s => s.init.method), ['POST', 'PATCH', 'DELETE'])
  assert.equal(JSON.parse(sent[1].init.body).name, 'Grace')
  const denied = await prepareExtensions(setup(preset('postgrest'), { mode: 'agent', approve: async () => false, fetcher: async () => { throw Error('must not send') } }))
  assert.match(await dbCall(denied, 'insert_rows', { table: 'customers', rows: [{}] }), /user-denied/)
})

test('Neon uses a server-enforced read-only batch, bound values and private connection headers', async () => {
  let request
  const runtime = await prepareExtensions(setup(preset('neon'), { fetcher: async (url, init) => { request = { url, init, body: JSON.parse(init.body) }; return json({ results: [{ fields: [{ name: 'name' }], rows: [['Ada']] }] }) } }))
  await dbCall(runtime, 'read_rows', { table: 'people', schema: 'app', filters: [{ column: 'name', value: "x'; DROP TABLE people;--" }] })
  assert.equal(request.url, 'https://database.example/sql')
  assert.equal(request.init.headers['Neon-Connection-String'], 'private-connection-secret')
  assert.equal(request.init.headers['Neon-Batch-Read-Only'], 'true')
  assert.match(request.body.queries[0].query, /FROM "app"\."people" WHERE "name" = \$1 LIMIT 25/)
  assert.equal(request.body.queries[0].params[0], "x'; DROP TABLE people;--")
  assert.equal(request.body.queries[0].query.includes('DROP TABLE'), false)
  assert.equal(runtime.tools.some(t => t.function.name.endsWith('execute_sql')), false)
  const agent = await prepareExtensions(setup(preset('neon'), { mode: 'agent', fetcher: async (_url, init) => { request = { init, body: JSON.parse(init.body) }; return json({ fields: [], rows: [] }) } }))
  await dbCall(agent, 'execute_sql', { sql: 'SELECT $1, $2, $3', parameters: [42, true, null] })
  assert.deepEqual(request.body.params, ['42', 'true', null])
  assert.equal(request.init.headers['Neon-Batch-Read-Only'], undefined)
})

test('SQL over HTTP interoperates with a real SQLite database using Turso pipeline-shaped requests', async t => {
  const folder = mkdtempSync(path.join(os.tmpdir(), 'bob-db-http-')), database = path.join(folder, 'test.sqlite')
  const execute = (sql, params = []) => JSON.parse(execFileSync('python3', ['-c', 'import sqlite3,json,sys\nc=sqlite3.connect(sys.argv[1]);q=c.execute(sys.argv[2],json.loads(sys.argv[3]));r={"cols":[{"name":x[0]} for x in (q.description or [])],"rows":q.fetchall(),"affected_row_count":max(0,q.rowcount)};c.commit();c.close();print(json.dumps(r))', database, sql, JSON.stringify(params)], { encoding: 'utf8' }))
  execute('CREATE TABLE people (name TEXT, city TEXT)'); execute('INSERT INTO people VALUES (?, ?)', ['Ada', 'Paris'])
  const server = http.createServer(async (req, res) => {
    try {
      assert.equal(req.headers.authorization, 'Bearer private-connection-secret')
      let raw = ''; for await (const chunk of req) raw += chunk
      const body = JSON.parse(raw), statement = body.requests[0].stmt
      assert.equal(req.url, '/v2/pipeline'); assert.equal(body.requests[1].type, 'close')
      const args = statement.args.map(a => a.type === 'null' ? null : a.type === 'integer' ? Number(a.value) : a.value)
      const value = execute(statement.sql, args)
      res.setHeader('Content-Type', 'application/json'); res.end(JSON.stringify({ results: [{ type: 'ok', response: { result: value } }, { type: 'ok', response: { type: 'close' } }] }))
    } catch (error) { res.statusCode = 500; res.end('{}') }
  })
  server.listen(0, '127.0.0.1'); await once(server, 'listening')
  t.after(async () => { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); rmSync(folder, { recursive: true, force: true }) })
  const fetcher = (url, init) => fetch(`http://127.0.0.1:${server.address().port}${new URL(url).pathname}`, init)
  const readonly = await prepareExtensions(setup(preset('turso'), { fetcher }))
  const before = JSON.parse(await dbCall(readonly, 'read_rows', { table: 'people', filters: [{ column: 'city', value: 'Paris' }] }))
  assert.equal(before.rows[0][0], 'Ada')
  const agent = await prepareExtensions(setup(preset('turso'), { fetcher, mode: 'agent' }))
  await dbCall(agent, 'execute_sql', { sql: 'INSERT INTO people VALUES (?, ?)', parameters: ['Grace', 'London'] })
  const after = JSON.parse(await dbCall(readonly, 'read_rows', { table: 'people', orderBy: 'name' }))
  assert.equal(after.rows.length, 2); assert.equal(after.rows[1][0], 'Grace')
})

test('connection tests discover databases, reject SQL errors and never execute a write API', async () => {
  let method
  const fetcher = async (_url, init) => { method = init.method; return new Response(null, { status: 405 }) }
  const probe = await testMobileConnector(preset('webhook'), async () => null, fetcher, signal())
  assert.equal(method, 'HEAD'); assert.equal(probe.probeOnly, true)
  await assert.rejects(testMobileConnector(preset('turso'), async () => 'key', async () => json({ results: [{ type: 'error', error: { message: 'bad query' } }] }), signal()))
  assert.equal((await testMobileConnector(preset('turso'), async () => 'key', async () => json(tursoResult([['people']])), signal())).tools, 3)
})

test('REST mutation methods and preset public headers reach the transport but stay unavailable in Ask and Plan', async () => {
  for (const method of ['PUT', 'PATCH', 'DELETE']) {
    let request
    const item = { ...preset('rest'), method, headers: { 'X-API-Version': '2026' } }
    const runtime = await prepareExtensions(setup(item, { mode: 'agent', fetcher: async (_url, init) => { request = init; return json({ ok: true }) } }))
    await runtime.execute(call(runtime.tools[0].function.name, { value: 42 }), signal())
    assert.equal(request.method, method); assert.equal(JSON.parse(request.body).value, 42); assert.equal(request.headers['X-API-Version'], '2026')
    assert.equal((await prepareExtensions(setup(item))).tools.length, 0)
  }
})
