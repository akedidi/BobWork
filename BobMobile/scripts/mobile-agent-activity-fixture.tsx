/** Isolated UI validation only. No IBM request or real credential is used. */
import { registerRootComponent } from 'expo'
import * as SecureStore from 'expo-secure-store'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, Pressable, Text, View } from 'react-native'
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, mobileWorkspace, saveMobileConfig } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import type { AgentMessage, AgentTool, Completion, ToolCall } from '../src/mobileAgent/types'
import { ActivityTimeline } from '../src/components/ActivityTimeline'
import { useConversationActivity } from '../src/useConversationActivity'
import type { BobApi } from '../src/api'
import type { BobActivityPayload, LiveEnvelope, TaskEvent } from '../src/types'

const remoteEvents: TaskEvent[] = [
  { id: 'plan', taskId: 'remote-task', sequence: 1, type: 'tool_finished', title: 'Plan mis à jour', toolName: 'update_plan', content: '{"plan":[{"step":"Lire les fichiers","status":"completed"}]}', createdAt: '2026-12-21T22:22:00.005Z' },
  ...[1, 2].map(index => ({ id: `read-${index}`, taskId: 'remote-task', sequence: index + 1, type: 'tool_finished', title: 'Fichier lu : /workspace/example.py', toolName: 'read_file', content: 'REMOTE-SAMPLE-421', createdAt: `2026-12-21T22:22:0${index}.005Z` })),
  { id: 'error', taskId: 'remote-task', sequence: 4, type: 'tool_error', title: 'Commande en échec', toolName: 'run_command', content: 'exit_code: 1', createdAt: '2026-12-21T22:22:03.005Z' },
  { id: 'done', taskId: 'remote-task', sequence: 5, type: 'run_finished', title: 'Tâche terminée', createdAt: '2026-12-21T22:22:04.005Z' },
]
function RemoteFixture() {
  const [envelopes, setEnvelopes] = useState<LiveEnvelope[]>([])
  const [api] = useState(() => {
    let requests = 0
    return { taskDetail: async () => ({ task: { conversationId: 'remote-conversation' }, events: requests++ ? remoteEvents : [] }) } as unknown as BobApi
  })
  const activity = useConversationActivity(api, 'remote-conversation', ['remote-task'], 'remote-task', false, envelopes)
  useEffect(() => {
    const batch = remoteEvents.map(event => ({ type: 'bob-activity', sentAt: event.createdAt.replace('.005', '.000'), payload: { ...event, sessionId: 'remote-session', conversationId: 'remote-conversation', eventType: event.type } satisfies BobActivityPayload }))
    setEnvelopes(batch.reverse())
  }, [])
  return <SafeAreaProvider><SafeAreaView style={{ flex: 1, backgroundColor: '#181818', padding: 18 }}>
    <Text style={{ color: '#fff', fontSize: 18, marginVertical: 20 }}>Validation du journal distant</Text>
    <ActivityTimeline testID="remote-activity" events={activity.events} language="fr" error={activity.error} onRetry={activity.retry} />
    <Pressable testID="fixture-remote-reload" accessibilityRole="button" onPress={activity.retry} style={{ padding: 20 }}><Text style={{ color: '#fff' }}>Recharger l’historique du Mac</Text></Pressable>
  </SafeAreaView></SafeAreaProvider>
}

const call = (name: string, args: Record<string, unknown>, id: string): ToolCall => ({ id, type: 'function', function: { name, arguments: JSON.stringify(args) } })
class FixtureClient extends MobileBobClient {
  conversationId?: string
  constructor(conversationId?: string) { super({ ...DEFAULT_CONFIG, apiKey: 'activity-fixture-not-a-secret' }); this.conversationId = conversationId }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], _tools: AgentTool[], signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    if (this.conversationId) await mobileWorkspace(this.conversationId).write('sample.txt', 'SAMPLE-421\nFichier de validation du journal.')
    await new Promise<void>((resolve, reject) => {
      const abort = () => { clearTimeout(timer); reject(new Error('cancelled')) }
      const timer = setTimeout(() => { signal.removeEventListener('abort', abort); resolve() }, 1100)
      signal.addEventListener('abort', abort, { once: true })
      if (signal.aborted) abort()
    })
    const start = messages.map((message, i) => message.role === 'user' ? i : -1).filter(i => i >= 0).pop() ?? 0
    const turn = messages.slice(start).filter(message => message.role === 'assistant').length
    const actions: ToolCall[][] = [
      [call('update_plan', { plan: [{ step: 'Lire deux fois le fichier de validation', status: 'in_progress' }, { step: 'Vérifier une erreur de lecture', status: 'pending' }] }, 'plan-start')],
      [call('read_file', { path: 'sample.txt' }, 'read-first'), call('read_file', { path: 'sample.txt' }, 'read-again')],
      [call('read_file', { path: 'missing.txt' }, 'read-missing')],
      [call('update_plan', { plan: [{ step: 'Lire deux fois le fichier de validation', status: 'completed' }, { step: 'Vérifier une erreur de lecture', status: 'completed' }] }, 'plan-end')],
    ]
    const calls = actions[turn]
    return { message: { role: 'assistant', content: calls ? null : 'Journal de validation terminé. SAMPLE-421. Deux lectures et une erreur contrôlée.', ...(calls ? { tool_calls: calls } : {}) }, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: calls ? 'tool_calls' : 'stop' }
  }
}
const services = { createClient: (_config: typeof DEFAULT_CONFIG, conversationId?: string) => new FixtureClient(conversationId) }

async function bootstrap() {
  await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'activity-fixture-not-a-secret' })
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
  await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
}

function Fixture() {
  const [ready, setReady] = useState(false)
  const [remote, setRemote] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  if (remote) return <RemoteFixture />
  return ready ? <View style={{ flex: 1 }}><MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider><Pressable testID="fixture-remote" accessibilityRole="button" onPress={() => setRemote(true)} style={{ position: 'absolute', top: 65, right: 68, padding: 8, backgroundColor: '#ddd' }}><Text>Test distant</Text></Pressable></View> : <View><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
