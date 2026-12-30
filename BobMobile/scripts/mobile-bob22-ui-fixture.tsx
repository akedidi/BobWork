/** Dedicated simulator fixture only. No IBM request or real account is used. */
import { registerRootComponent } from 'expo'
import * as SecureStore from 'expo-secure-store'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, Text, View } from 'react-native'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, saveMobileConfig, mobileHistory, mobileComposer, mobileWorkspace } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import { runMobileAgent } from '../src/mobileAgent/engine'
import { newConversation, type AgentMessage, type AgentTool, type Completion } from '../src/mobileAgent/types'
const before = 'const answer = 1;\nconsole.log(answer);\n', after = 'const answer = 2;\nconsole.log(answer);\n'
class FixtureClient extends MobileBobClient {
  constructor() { super({ ...DEFAULT_CONFIG, apiKey: 'bob22-simulator-not-a-real-key' }) }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], _tools: AgentTool[], _signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    const usage = { promptTokens: 10, completionTokens: 3, reported: true }
    if (messages[0]?.content?.startsWith('Review code changes')) return { message: { role: 'assistant', content: JSON.stringify({ findings: [{ path: 'code.txt', line: 1, severity: 'warning', title: 'Observation de validation Bob 2.2', detail: 'La valeur a été modifiée de 1 à 2.' }] }) }, usage, finishReason: 'stop' }
    if (messages[0]?.content?.startsWith('Summarize')) return { message: { role: 'assistant', content: 'Mémoire de validation Bob 2.2.' }, usage, finishReason: 'stop' }
    if (messages.at(-1)?.role === 'tool') return { message: { role: 'assistant', content: 'Le fichier code.txt est prêt pour la revue.' }, usage, finishReason: 'stop' }
    return { message: { role: 'assistant', content: null, tool_calls: [{ id: 'fixture-write', type: 'function', function: { name: 'write_file', arguments: JSON.stringify({ path: 'code.txt', content: after }) } }] }, usage, finishReason: 'tool_calls' }
  }
}
const services = { createClient: () => new FixtureClient() }
async function bootstrap() {
  await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'bob22-simulator-not-a-real-key' })
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr'); await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
  const items = await mobileHistory.load()
  let current = items.find(c => c.title === 'Recette Bob 2.2')
  if (!current) {
    const conversation = { ...newConversation(), title: 'Recette Bob 2.2' }
    await mobileWorkspace(conversation.id).write('code.txt', before)
    current = await runMobileAgent({ conversation, prompt: 'Modifier code.txt pour préparer la revue.', client: new FixtureClient(), environment: { workspace: mobileWorkspace(conversation.id), approve: async () => true }, signal: new AbortController().signal, onUpdate() {}, checkpoint: async c => { await mobileHistory.save([c, ...items]) } })
  }
  const composer = await mobileComposer.load(); await mobileComposer.save({ ...composer, activeId: current.id })
}
function Fixture() {
  const [ready, setReady] = useState(false), [error, setError] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)).catch(() => setError(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View>{error ? <Text testID="fixture-error">Fixture initialization failed</Text> : <ActivityIndicator />}</View>
}
registerRootComponent(Fixture)
