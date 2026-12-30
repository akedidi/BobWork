/** Isolated essential-skill validation. No real credential or IBM request. */
import { registerRootComponent } from 'expo'
import * as SecureStore from 'expo-secure-store'
import * as FileSystem from 'expo-file-system/legacy'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, View } from 'react-native'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import { retiredBuiltinSkillIds } from '../src/mobileAgent/builtinSkills'
import type { AgentMessage, AgentTool, Completion } from '../src/mobileAgent/types'

const creator = 'builtin-bob-work-skill-creator'
class FixtureClient extends MobileBobClient {
  constructor() { super({ ...DEFAULT_CONFIG, apiKey: 'essentials-fixture-not-a-secret' }) }
  override async verify(): Promise<void> {}
  override async complete(messages: AgentMessage[], tools: AgentTool[], _signal: AbortSignal, _onText: (text: string) => void): Promise<Completion> {
    const result = messages.findLast(m => m.role === 'tool' && m.tool_call_id === 'mobile-format')
    let message: AgentMessage
    if (!result) {
      if (!tools.some(t => t.function.name === 'read_skill_resource')) throw new Error('missing-resource-tool')
      message = { role: 'assistant', content: null, tool_calls: [{ id: 'mobile-format', type: 'function', function: { name: 'read_skill_resource', arguments: JSON.stringify({ skill: creator, path: 'references/portable-format.md' }) } }] }
    } else {
      if (!result.content || !JSON.parse(result.content).content?.includes('A mobile skill is a set of instructions')) throw new Error('missing-portable-format')
      message = { role: 'assistant', content: 'Skill Creator opérationnel. ESSENTIALS-742. La référence mobile a été lue.' }
    }
    return { message, usage: { promptTokens: 1, completionTokens: 1 }, finishReason: message.tool_calls ? 'tool_calls' : 'stop' }
  }
}
const services = { createClient: () => new FixtureClient() }
async function bootstrap() {
  const root = FileSystem.documentDirectory!, sentinel = root + 'essential-fixture-initialized'
  if (!(await FileSystem.getInfoAsync(sentinel)).exists) {
    await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'essentials-fixture-not-a-secret' })
    await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
    await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
    await FileSystem.makeDirectoryAsync(root + 'bob-mobile-extensions', { intermediates: true })
    await FileSystem.writeAsStringAsync(root + 'bob-mobile-extensions/extensions-1.json', JSON.stringify({ version: 1, revision: 41, disabledBuiltinSkills: [...retiredBuiltinSkillIds, 'builtin-bob-work-meeting-minutes'], items: [{ id: 'fixture-personal-skill', name: 'Mon skill personnel', kind: 'skill', description: 'Extension conservée lors du tri', enabled: true, instructions: 'Respecte mes consignes personnelles.' }] }))
    await FileSystem.writeAsStringAsync(sentinel, 'isolated-essential-skills-fixture')
  }
}
function Fixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
