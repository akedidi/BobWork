/** Cleanup for the isolated, opt-in live attachment test applications only. */
import { registerRootComponent } from 'expo'
import * as FileSystem from 'expo-file-system/legacy'
import React, { useEffect, useState } from 'react'
import { Text, View } from 'react-native'
import { forgetMobileConfig, loadMobileConfig } from '../src/mobileAgent/device'
async function cleanup() {
  const root = FileSystem.documentDirectory!
  if (await FileSystem.readAsStringAsync(`${root}attachment-live-fixture`) !== 'isolated-attachments-only') throw Error('Unknown data; preserving account')
  await forgetMobileConfig()
  await FileSystem.deleteAsync(`${root}pending-ui-config.json`, { idempotent: true })
  if (await loadMobileConfig() !== null) throw Error('Account cleanup incomplete')
  await FileSystem.writeAsStringAsync(`${root}attachment-cleanup.json`, JSON.stringify({ accountRemoved: true, temporaryConfigRemoved: true, keychainReset: false }))
}
function Cleanup() {
  const [done, setDone] = useState(false)
  useEffect(() => { void cleanup().then(() => setDone(true)) }, [])
  return <View><Text>{done ? 'Isolated attachment account removed' : 'Removing isolated attachment account'}</Text></View>
}
registerRootComponent(Cleanup)
