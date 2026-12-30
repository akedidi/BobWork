import type { MobileExtension } from './extensions.ts'

export type ConnectorSend = (url: string, init: RequestInit, signal: AbortSignal) => Promise<{ text: string }>
export interface DatabaseAction {
  name: string
  description: string
  parameters: Record<string, unknown>
  readOnly: boolean
  run: (args: Record<string, unknown>, signal: AbortSignal) => Promise<unknown>
}
const object = (properties: Record<string, unknown>, required: string[] = []) => ({ type: 'object', properties, required, additionalProperties: false })
const scalar = { type: ['string', 'number', 'boolean', 'null'] }
const identifier = { type: 'string', description: 'Table or column name; letters, numbers, underscore, dollar sign and hyphen.' }
const filters = { type: 'array', maxItems: 20, items: object({ column: identifier, op: { type: 'string', enum: ['eq', 'ne', 'gt', 'gte', 'lt', 'lte', 'like'] }, value: scalar }, ['column', 'value']) }
const readParameters = object({ table: identifier, schema: identifier, columns: { type: 'array', items: identifier, maxItems: 30 }, filters, limit: { type: 'integer', minimum: 1, maximum: 100 }, orderBy: identifier, descending: { type: 'boolean' } }, ['table'])
const operations: Record<string, string> = { eq: '=', ne: '<>', gt: '>', gte: '>=', lt: '<', lte: '<=', like: 'LIKE' }
function id(value: unknown): string { if (typeof value !== 'string' || !/^[A-Za-z_][A-Za-z0-9_$-]{0,127}$/.test(value)) throw new Error('invalid-identifier'); return value }
function quote(value: unknown) { return `"${id(value)}"` }
function isScalar(value: unknown): value is string | number | boolean | null { return value === null || typeof value === 'string' || typeof value === 'boolean' || (typeof value === 'number' && Number.isFinite(value)) }
function readFilters(value: unknown): { column: string; op: string; value: string | number | boolean | null }[] {
  if (value === undefined) return []
  if (!Array.isArray(value) || value.length > 20) throw new Error('invalid-filters')
  return value.map(f => {
    if (!f || typeof f !== 'object' || !isScalar(f.value) || !Object.hasOwn(operations, f.op ?? 'eq')) throw new Error('invalid-filter')
    const op = f.op ?? 'eq'
    if (f.value === null && op !== 'eq' && op !== 'ne') throw new Error('invalid-null-filter')
    return { column: id(f.column), op, value: f.value }
  })
}
function readOptions(args: Record<string, unknown>) {
  const table = id(args.table), schema = args.schema === undefined ? 'public' : id(args.schema)
  const columns = args.columns === undefined ? [] : args.columns
  if (!Array.isArray(columns) || columns.length > 30 || (args.descending !== undefined && typeof args.descending !== 'boolean')) throw new Error('invalid-read-options')
  const limit = args.limit ?? 25
  if (!Number.isInteger(limit) || Number(limit) < 1 || Number(limit) > 100) throw new Error('invalid-limit')
  return { table, schema, columns: columns.map(id), filters: readFilters(args.filters), limit: Number(limit), orderBy: args.orderBy === undefined ? undefined : id(args.orderBy), descending: args.descending === true }
}
function tursoValue(value: unknown) {
  if (!isScalar(value)) throw new Error('invalid-parameter')
  if (value === null) return { type: 'null' }
  if (typeof value === 'boolean') return { type: 'integer', value: value ? '1' : '0' }
  if (typeof value === 'number') return Number.isSafeInteger(value) ? { type: 'integer', value: String(value) } : { type: 'float', value }
  return { type: 'text', value }
}
const append = (base: string, path: string) => `${base.replace(/\/$/, '')}/${path}`
function payload(text: string): any { return JSON.parse(text) }

export function databaseActions(item: MobileExtension, headers: Record<string, string>, send: ConnectorSend): DatabaseAction[] {
  if (!item.database || !item.endpoint) return []
  const provider = item.database, base = item.endpoint
  const rest = provider === 'supabase' || provider === 'postgrest'
  const sql = async (query: string, params: unknown[], readOnly: boolean, signal: AbortSignal) => {
    if (!params.every(isScalar)) throw new Error('invalid-parameters')
    if (provider === 'neon') {
      const url = base.replace(/\/$/, '').endsWith('/sql') ? base : append(base, 'sql')
      const h = { ...headers, 'Content-Type': 'application/json', 'Neon-Raw-Text-Output': 'true', 'Neon-Array-Mode': 'true', ...(readOnly ? { 'Neon-Batch-Read-Only': 'true' } : {}) }
      const values = params.map(value => value === null ? null : String(value))
      const body = readOnly ? { queries: [{ query, params: values }] } : { query, params: values }
      const result = payload((await send(url, { method: 'POST', headers: h, body: JSON.stringify(body) }, signal)).text)
      if (result.error || result.message || (readOnly && !Array.isArray(result.results))) throw new Error('database-response-error')
      return readOnly ? result.results[0] : result
    }
    const url = base.replace(/\/$/, '').endsWith('/v2/pipeline') ? base : append(base, 'v2/pipeline')
    const result = payload((await send(url, { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify({ requests: [{ type: 'execute', stmt: { sql: query, args: params.map(tursoValue), want_rows: true } }, { type: 'close' }] }) }, signal)).text)
    const executed = result.results?.[0]
    if (executed?.type !== 'ok' || !executed.response?.result) throw new Error('database-response-error')
    return executed.response.result
  }
  const restHeaders = (schema: string) => ({ ...headers, Accept: 'application/json', 'Accept-Profile': schema })
  const restFilters = (url: URL, values: ReturnType<typeof readFilters>) => {
    for (const f of values) url.searchParams.append(f.column, f.value === null ? (f.op === 'eq' ? 'is.null' : 'not.is.null') : `${f.op === 'ne' ? 'neq' : f.op}.${String(f.value)}`)
  }
  const list: DatabaseAction[] = [
    { name: 'list_tables', description: 'List tables exposed by this database connection.', parameters: object({}), readOnly: true, run: async (_args, signal) => {
      if (rest) {
        const spec = payload((await send(base, { method: 'GET', headers: { ...headers, Accept: 'application/openapi+json' } }, signal)).text)
        if (!spec.paths || typeof spec.paths !== 'object') throw new Error('schema-unavailable')
        return { tables: Object.keys(spec.paths).filter(path => /^\/[A-Za-z_][A-Za-z0-9_$-]{0,127}$/.test(path)).map(path => path.slice(1)).slice(0, 200) }
      }
      return sql(provider === 'neon' ? "SELECT table_schema, table_name FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema') AND table_type = 'BASE TABLE' ORDER BY table_schema, table_name LIMIT 200" : "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 200", [], true, signal)
    } },
    { name: 'read_rows', description: 'Read at most 100 rows, with optional filters and ordering. Values are passed as parameters.', parameters: readParameters, readOnly: true, run: async (args, signal) => {
      const options = readOptions(args)
      if (rest) {
        const url = new URL(append(base, encodeURIComponent(options.table)))
        url.searchParams.set('select', options.columns.length ? options.columns.join(',') : '*'); url.searchParams.set('limit', String(options.limit))
        restFilters(url, options.filters)
        if (options.orderBy) url.searchParams.set('order', `${options.orderBy}.${options.descending ? 'desc' : 'asc'}`)
        return payload((await send(url.toString(), { method: 'GET', headers: restHeaders(options.schema) }, signal)).text)
      }
      const params: unknown[] = []
      const conditions = options.filters.map(f => {
        if (f.value === null) return `${quote(f.column)} IS ${f.op === 'ne' ? 'NOT ' : ''}NULL`
        params.push(f.value); return `${quote(f.column)} ${operations[f.op]} ${provider === 'neon' ? '$' + params.length : '?'}`
      })
      const table = (provider === 'neon' ? quote(options.schema) + '.' : '') + quote(options.table)
      const query = `SELECT ${options.columns.length ? options.columns.map(quote).join(', ') : '*'} FROM ${table}${conditions.length ? ' WHERE ' + conditions.join(' AND ') : ''}${options.orderBy ? ' ORDER BY ' + quote(options.orderBy) + (options.descending ? ' DESC' : ' ASC') : ''} LIMIT ${options.limit}`
      return sql(query, params, true, signal)
    } },
  ]
  if (!rest) {
    list.push({ name: 'execute_sql', description: 'Execute user-requested SQL with bound parameters. Agent mode only; the user must approve the SQL and parameters before execution. May modify data.', parameters: object({ sql: { type: 'string', maxLength: 16000 }, parameters: { type: 'array', items: scalar, maxItems: 100 } }, ['sql']), readOnly: false, run: async (args, signal) => {
      if (typeof args.sql !== 'string' || !args.sql.trim() || args.sql.length > 16000 || (args.parameters !== undefined && (!Array.isArray(args.parameters) || args.parameters.length > 100))) throw new Error('invalid-sql')
      return sql(args.sql, (args.parameters ?? []) as unknown[], false, signal)
    } })
  } else {
    for (const operation of ['insert_rows', 'update_rows', 'delete_rows'] as const) {
      list.push({ name: operation, description: `${operation.replaceAll('_', ' ')} in this database. Agent mode only. Update and delete require filters. Requires explicit approval.`, readOnly: false,
        parameters: object({ table: identifier, schema: identifier, ...(operation === 'insert_rows' ? { rows: { type: 'array', minItems: 1, maxItems: 100, items: { type: 'object' } } } : operation === 'update_rows' ? { values: { type: 'object' } } : {}), ...(operation !== 'insert_rows' ? { filters } : {}) }, ['table', ...(operation === 'insert_rows' ? ['rows'] : operation === 'update_rows' ? ['values', 'filters'] : ['filters'])]),
        run: async (args, signal) => {
          const table = id(args.table), schema = args.schema === undefined ? 'public' : id(args.schema), url = new URL(append(base, encodeURIComponent(table)))
          let body: unknown
          if (operation === 'insert_rows') {
            if (!Array.isArray(args.rows) || !args.rows.length || args.rows.length > 100 || args.rows.some(row => !row || typeof row !== 'object' || Array.isArray(row))) throw new Error('invalid-rows')
            body = args.rows
          } else {
            const values = readFilters(args.filters); if (!values.length) throw new Error('filters-required'); restFilters(url, values)
            if (operation === 'update_rows') { if (!args.values || typeof args.values !== 'object' || Array.isArray(args.values) || !Object.keys(args.values).length) throw new Error('invalid-values'); body = args.values }
          }
          const result = await send(url.toString(), { method: operation === 'insert_rows' ? 'POST' : operation === 'update_rows' ? 'PATCH' : 'DELETE', headers: { ...restHeaders(schema), 'Content-Profile': schema, 'Content-Type': 'application/json', Prefer: 'return=representation' }, ...(body !== undefined ? { body: JSON.stringify(body) } : {}) }, signal)
          return result.text.trim() ? payload(result.text) : { completed: true }
        } })
    }
  }
  return list
}
