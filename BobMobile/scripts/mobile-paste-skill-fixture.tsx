/** Isolated clipboard/skill UI validation. No external request or real credential. */
import { registerRootComponent } from 'expo'
import * as Clipboard from 'expo-clipboard'
import * as SecureStore from 'expo-secure-store'
import * as FileSystem from 'expo-file-system/legacy'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, View } from 'react-native'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import type { AgentMessage, AgentTool, Completion } from '../src/mobileAgent/types'

const copiedText = '---\nname: original-web-name\n---\n# Assistant de synthèse\n\nRéponds en français.\n- Garde les liens utiles.\n- Termine par une action.\nSKILL_PASTE_CONTEXT_281'
class FixtureClient extends MobileBobClient {
  constructor() { super({ ...DEFAULT_CONFIG, apiKey: 'paste-skill-fixture-not-a-secret' }) }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], _tools: AgentTool[], _signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    const selected = messages.some(m => m.role === 'system' && m.content?.includes('Selected skill: Synthese maison') && m.content.includes(copiedText))
    return { message: { role: 'assistant', content: selected ? 'SKILL_PASTE_ACTIVE_281' : 'SKILL_PASTE_ABSENT_281' }, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: 'stop' }
  }
}
const services = { createClient: () => new FixtureClient() }
async function bootstrap() {
  await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'paste-skill-fixture-not-a-secret' })
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
  await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
  const sentinel = FileSystem.documentDirectory! + 'paste-skill-fixture-initialized'
  if (!(await FileSystem.getInfoAsync(sentinel)).exists) {
    await Clipboard.setStringAsync(copiedText)
    await FileSystem.writeAsStringAsync(sentinel, 'isolated-paste-skill-fixture')
  }
}
function Fixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
