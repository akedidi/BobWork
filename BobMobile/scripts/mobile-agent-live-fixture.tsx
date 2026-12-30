/** Opt-in native IBM validation. No credential is bundled with this entry. */
import { registerRootComponent } from 'expo'
import * as FileSystem from 'expo-file-system/legacy'
import * as SecureStore from 'expo-secure-store'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, View } from 'react-native'
import App from '../App'
import { MOBILE_MODE_KEY, MOBILE_LANGUAGE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { Annotation, StateGraph, START, END } from '@langchain/langgraph/web'

async function bootstrap() {
  // No credentials, model calls or user content enter this runtime preflight.
  let diagnostic: Record<string, unknown>
  try {
    const state = Annotation.Root({ ok: Annotation<boolean>() })
    const graph = new StateGraph(state).addNode('check', () => ({ ok: true })).addEdge(START, 'check').addEdge('check', END).compile()
    diagnostic = { result: await graph.invoke({ ok: false }, { callbacks: [] }) }
  } catch (error) {
    diagnostic = { name: error instanceof Error ? error.name : 'unknown', message: error instanceof Error ? error.message : 'unknown', stack: error instanceof Error ? error.stack?.slice(0, 3000) : undefined }
  }
  await FileSystem.writeAsStringAsync(`${FileSystem.documentDirectory}framework-preflight.json`, JSON.stringify(diagnostic))
  const pending = `${FileSystem.documentDirectory}pending-ui-config.json`
  if ((await FileSystem.getInfoAsync(pending)).exists) {
    try { await saveMobileConfig(JSON.parse(await FileSystem.readAsStringAsync(pending))) }
    finally { await FileSystem.deleteAsync(pending, { idempotent: true }) }
  }
  const remote = await SecureStore.getItemAsync('bob_mobile_connection_v1')
  if (remote) {
    try { if (JSON.parse(remote).accessToken === 'bob-mobile-simulator') await SecureStore.deleteItemAsync('bob_mobile_connection_v1') } catch { /* Leave unknown data untouched. */ }
  }
  await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
  await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
}
function LiveFixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <App /> : <View style={{ flex: 1, backgroundColor: '#181818', justifyContent: 'center' }}><ActivityIndicator /></View>
}
registerRootComponent(LiveFixture)
