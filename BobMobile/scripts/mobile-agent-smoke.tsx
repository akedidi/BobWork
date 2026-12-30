/**
 * Native iOS smoke-test entry point. Bundle ONLY into a separate test app with
 * its own bundle identifier. The normal index.ts never imports this fixture.
 * No real credentials or network model are used here.
 */
import { registerRootComponent } from 'expo'
import { fetch as expoFetch } from 'expo/fetch'
import * as FileSystem from 'expo-file-system/legacy'
import * as SecureStore from 'expo-secure-store'
import { StatusBar } from 'expo-status-bar'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, Text, View } from 'react-native'
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context'
import { DEFAULT_CONFIG, MOBILE_USER_AGENT } from '../src/mobileAgent/client'
import { loadMobileConfig, mobileHistory, mobileWorkspace, MOBILE_LANGUAGE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { runMobileAgent } from '../src/mobileAgent/engine'
import { newConversation, type AgentClient, type Completion, type ToolCall } from '../src/mobileAgent/types'
import { MobileAgentScreen } from '../src/screens/MobileAgentScreen'
import { useTheme } from '../src/theme'

const toolCall = (name: string, args: Record<string, unknown>, id: string): ToolCall => ({ id, type: 'function', function: { name, arguments: JSON.stringify(args) } })
const completion = (content: string | null, calls?: ToolCall[]): Completion => ({ message: { role: 'assistant', content, ...(calls ? { tool_calls: calls } : {}) }, usage: { promptTokens: 0, completionTokens: 0 }, finishReason: calls ? 'tool_calls' : 'stop' })

async function smoke() {
  if (!FileSystem.documentDirectory) throw new Error('document-directory-missing')
  const reportUri = `${FileSystem.documentDirectory}mobile-agent-smoke.json`
  const report: Record<string, unknown> = { model: 'local-fixture', liveIBMValidated: false }
  try {
    await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'test-key-not-a-secret' })
    const config = await loadMobileConfig()
    if (config?.apiKey !== 'test-key-not-a-secret') throw new Error('secure-store-roundtrip')
    report.secureStore = true
    await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
    await mobileHistory.load()
    const conversation = newConversation()
    const workspace = mobileWorkspace(conversation.id)
    let turns = 0, approvals = 0
    const client: AgentClient = {
      async complete(messages) {
        switch (turns++) {
          case 0: return completion(null, [toolCall('get_current_time', {}, 'clock')])
          case 1: {
            const clock = JSON.parse(messages[messages.length - 1]?.content ?? '{}') as { iso?: string }
            if (!clock.iso || !Number.isFinite(Date.parse(clock.iso))) throw new Error('native-clock')
            report.clock = true
            return completion(null, [toolCall('write_file', { path: 'test/résumé.md', content: 'Bonjour depuis le téléphone 👋' }, 'write')])
          }
          case 2: {
            const result = JSON.parse(messages[messages.length - 1]?.content ?? '{}') as { written?: boolean }
            if (!result.written) throw new Error('native-write')
            report.write = true
            return completion(null, [toolCall('read_file', { path: 'test/résumé.md' }, 'read')])
          }
          default: {
            const result = JSON.parse(messages[messages.length - 1]?.content ?? '{}') as { content?: string }
            if (result.content !== 'Bonjour depuis le téléphone 👋') throw new Error('native-read')
            report.read = true
            return completion('Test local terminé : le fichier test/résumé.md a été écrit puis relu sur le téléphone. Ce test utilise un modèle simulé et ne valide pas l’accès à IBM.')
          }
        }
      },
    }
    const result = await runMobileAgent({
      client, conversation, prompt: 'Vérification locale des outils mobiles', signal: new AbortController().signal,
      environment: { workspace, approve: async () => { approvals++; return true } }, onUpdate() {},
      checkpoint: conversation => mobileHistory.save([conversation]),
    })
    if (result.state !== 'completed' || approvals !== 1) throw new Error(`agent-${result.error ?? result.state}`)
    const restored = await mobileHistory.load()
    if (restored[0]?.id !== conversation.id || restored[0]?.state !== 'completed') throw new Error('native-history')
    report.history = true
    report.approvals = approvals
    report.turns = turns
    report.ok = true
    // No real credential is embedded in this test. An HTTP 401 JSON response
    // proves that the native client passed the gateway and reached IBM auth.
    try {
      const response = await expoFetch(`${DEFAULT_CONFIG.gatewayUrl}/inference/v1/model/info`, {
        headers: { Authorization: 'apikey test-key-not-a-secret', 'User-Agent': MOBILE_USER_AGENT, Accept: 'application/json' },
        signal: AbortSignal.timeout(20_000),
      })
      report.nativeGatewayStatus = response.status
      report.nativeGatewayContentType = response.headers.get('content-type')
      report.nativeGatewayAccepted = response.status === 401 && (response.headers.get('content-type') ?? '').includes('application/json')
      await response.text()
    } catch { report.nativeGatewayAccepted = false }
  } catch (error) {
    report.ok = false
    report.error = error instanceof Error ? error.message : 'unknown'
  }
  await FileSystem.writeAsStringAsync(reportUri, JSON.stringify(report, null, 2))
  return report.ok === true
}

function SmokeApp() {
  const { colors, commonStyles } = useTheme()
  const [status, setStatus] = useState<'running' | 'ok' | 'failed'>('running')
  useEffect(() => { void smoke().then(ok => setStatus(ok ? 'ok' : 'failed')).catch(() => setStatus('failed')) }, [])
  return <SafeAreaProvider><StatusBar style="light" /><SafeAreaView style={{ flex: 1, backgroundColor: colors.background }}>
    {status === 'ok' ? <MobileAgentScreen onExit={() => {}} /> : <View style={commonStyles.empty}><ActivityIndicator color={colors.accent} /><Text style={commonStyles.emptyText}>{status === 'failed' ? 'Échec du test natif ; consultez mobile-agent-smoke.json.' : 'Vérification native des outils mobiles…'}</Text></View>}
  </SafeAreaView></SafeAreaProvider>
}

registerRootComponent(SmokeApp)
