/** Isolated integration UI validation. No real credential or cloud request. */
import { registerRootComponent } from 'expo'
import * as SecureStore from 'expo-secure-store'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, View } from 'react-native'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import type { AgentMessage, AgentTool, Completion } from '../src/mobileAgent/types'

class FixtureClient extends MobileBobClient {
  constructor() { super({ ...DEFAULT_CONFIG, apiKey: 'integrations-fixture-not-a-secret' }) }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], tools: AgentTool[], _signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    const read = messages.findLast(m => m.role === 'tool' && m.tool_call_id === 'mobile-db-read')
    let message: AgentMessage
    if (!read) {
      const tool = tools.find(t => t.function.name.endsWith('_db_read_rows'))
      if (!tool || tools.some(t => t.function.name.endsWith('_db_delete_rows'))) throw new Error('database-readonly-tools-missing')
      message = { role: 'assistant', content: null, tool_calls: [{ id: 'mobile-db-read', type: 'function', function: { name: tool.function.name, arguments: JSON.stringify({ table: 'customers', filters: [{ column: 'city', value: 'Paris' }], limit: 2 }) } }] }
    } else {
      if (!read.content?.includes('MOBILE-DB-908')) throw new Error('database-result-missing')
      message = { role: 'assistant', content: 'Résultat de la base mobile : MOBILE-DB-908. Lecture filtrée réussie.' }
    }
    return { message, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: message.tool_calls ? 'tool_calls' : 'stop' }
  }
}
const connectorFetch: typeof fetch = async (input, init) => {
  const url = new URL(String(input)), headers = init?.headers as Record<string, string>
  if (url.hostname !== 'db.fixture.example' || headers.apikey !== 'fixture-db-key-908') throw new Error('invalid-database-auth')
  if (url.pathname === '/rest/v1') return new Response(JSON.stringify({ paths: { '/customers': { get: {} } } }), { headers: { 'Content-Type': 'application/json' } })
  if (url.pathname === '/rest/v1/customers' && url.searchParams.get('city') === 'eq.Paris' && url.searchParams.get('limit') === '2') return new Response(JSON.stringify([{ id: 1, name: 'MOBILE-DB-908', city: 'Paris' }]), { headers: { 'Content-Type': 'application/json' } })
  throw new Error('unexpected-database-query')
}
const services = { createClient: () => new FixtureClient(), connectorFetch }
async function bootstrap() {
  await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'integrations-fixture-not-a-secret' })
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
  await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
}
function Fixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
