/** Isolated project UI validation. Uses no IBM request or real credential. */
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
  constructor() { super({ ...DEFAULT_CONFIG, apiKey: 'projects-fixture-not-a-secret' }) }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], _tools: AgentTool[], _signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    const context = messages.find(m => m.role === 'system' && m.content?.startsWith('User-selected project:'))?.content
    const marker = context?.includes('PROJECT-UPDATED-739') ? (context.includes('PROJECT-ALPHA-739') ? 'STALE-CONTEXT-739' : 'PROJECT-UPDATED-739') : context?.includes('PROJECT-ALPHA-739') ? 'PROJECT-ALPHA-739' : 'NO-PROJECT-739'
    return { message: { role: 'assistant', content: `Contexte reçu : ${marker}` }, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: 'stop' }
  }
}
const services = { createClient: () => new FixtureClient() }
async function bootstrap() {
  await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'projects-fixture-not-a-secret' })
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
  await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
}
function Fixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
