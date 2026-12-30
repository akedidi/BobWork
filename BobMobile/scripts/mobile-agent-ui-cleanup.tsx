/** Simulator-only cleanup entry. Never imported by production index.ts. */
import { registerRootComponent } from 'expo'
import * as FileSystem from 'expo-file-system/legacy'
import React, { useEffect, useState } from 'react'
import { Text, View } from 'react-native'
import { forgetMobileConfig, loadMobileConfig } from '../src/mobileAgent/device'
import { loadExtensions, saveExtensions } from '../src/mobileAgent/extensionStore'

async function cleanup() {
  const root = FileSystem.documentDirectory!
  const sentinel = `${root}ui-fixture-initialized`
  const config = await loadMobileConfig()
  if (config?.apiKey !== 'native-ui-test-key' || !(await FileSystem.getInfoAsync(sentinel)).exists || await FileSystem.readAsStringAsync(sentinel) !== 'isolated-ui-fixture') throw new Error('Unrecognized fixture; preserving all data.')
  await forgetMobileConfig()
  const extensions = (await loadExtensions()).filter(item => !item.id.startsWith('ui-mention-') && !item.instructions?.includes('SKILL_UI_ACTIVE'))
  await saveExtensions(extensions); await saveExtensions(extensions)
  for (const name of ['bob-mobile-agent', 'ui-fixture-initialized', 'ui-mentions-fixture-v1', 'native-pdf-test.pdf', 'pro-native-report.json']) await FileSystem.deleteAsync(`${root}${name}`, { idempotent: true })
  await FileSystem.writeAsStringAsync(`${root}ui-cleanup-report.json`, JSON.stringify({ fixtureRemoved: true, fakeAccountRemoved: true, keychainReset: false }))
}
function Cleanup() {
  const [message, setMessage] = useState('Cleaning isolated simulator fixture')
  useEffect(() => { void cleanup().then(() => setMessage('Fixture cleanup complete')).catch(() => setMessage('Fixture cleanup blocked; data preserved')) }, [])
  return <View><Text>{message}</Text></View>
}
registerRootComponent(Cleanup)
