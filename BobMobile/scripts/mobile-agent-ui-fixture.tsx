/** Separate native test entry. The production index.ts never imports this file. */
import { registerRootComponent } from 'expo'
import { fetch as expoFetch } from 'expo/fetch'
import * as SecureStore from 'expo-secure-store'
import * as FileSystem from 'expo-file-system/legacy'
import React, { useEffect, useState } from 'react'
import { ActivityIndicator, View } from 'react-native'
import App from '../App'
import { DEFAULT_CONFIG, MobileBobClient } from '../src/mobileAgent/client'
import { MOBILE_LANGUAGE_KEY, MOBILE_MODE_KEY, saveMobileConfig } from '../src/mobileAgent/device'
import { MobileServicesContext } from '../src/mobileAgent/MobileServices'
import { nativeMobileTools } from '../modules/bob-mobile-native'
import { loadExtensions, saveExtensions } from '../src/mobileAgent/extensionStore'

const services = {
  createClient: (config: typeof DEFAULT_CONFIG) => new MobileBobClient(config, ((url: RequestInfo | URL, init?: RequestInit) => expoFetch(`http://127.0.0.1:8100${new URL(String(url)).pathname}`, init as never)) as unknown as typeof fetch),
}

async function bootstrap() {
  const root = FileSystem.documentDirectory!
  const sentinel = `${root}ui-fixture-initialized`
  if (!(await FileSystem.getInfoAsync(sentinel)).exists) {
    await saveMobileConfig({ ...DEFAULT_CONFIG, apiKey: 'native-ui-test-key' })
    await SecureStore.setItemAsync(MOBILE_LANGUAGE_KEY, 'fr')
    await SecureStore.setItemAsync(MOBILE_MODE_KEY, 'mobile')
    await SecureStore.deleteItemAsync('bob_mobile_connection_v1')
    await FileSystem.writeAsStringAsync(sentinel, 'isolated-ui-fixture')
  }
  const mentionsSentinel = `${root}ui-mentions-fixture-v1`
  if (!(await FileSystem.getInfoAsync(mentionsSentinel)).exists) {
    const items = await loadExtensions()
    await saveExtensions([...items.filter(item => !item.id.startsWith('ui-mention-')),
      { id: 'ui-mention-skill', kind: 'skill', name: 'Synthèse professionnelle', description: 'Résumer les points essentiels.', instructions: 'Présente une synthèse concise.', enabled: true },
      { id: 'ui-mention-plugin', kind: 'plugin', name: 'Révision de texte', description: 'Relire une réponse.', instructions: 'Relis la formulation.', enabled: true },
      { id: 'ui-mention-mcp', kind: 'mcp', name: 'DeepWiki', description: 'Documentation de projets.', endpoint: 'https://example.invalid/mcp', auth: 'none', enabled: true },
      { id: 'ui-mention-api', kind: 'api', name: 'Calendrier et disponibilité de toute l’équipe produit — rendez-vous et suivi des réunions', description: 'Exemple de nom long.', endpoint: 'https://example.invalid/api', auth: 'none', method: 'GET', enabled: true },
    ])
    await FileSystem.writeAsStringAsync(mentionsSentinel, 'isolated-ui-mentions')
  }
  const report: Record<string, unknown> = { nativeModule: !!nativeMobileTools, model: 'controlled-http-fixture', realCredentials: false }
  if (nativeMobileTools) {
    report.capabilities = nativeMobileTools.capabilities()
    const stream = 'BT /F1 18 Tf 72 720 Td (Bob Mobile PDF validation) Tj ET'
    const objects = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>', '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>', `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
    let pdf = '%PDF-1.4\n'; const offsets = [0]
    objects.forEach((object, i) => { offsets.push(pdf.length); pdf += `${i + 1} 0 obj\n${object}\nendobj\n` })
    const xref = pdf.length
    pdf += `xref\n0 6\n0000000000 65535 f \n${offsets.slice(1).map(n => `${String(n).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF`
    const uri = `${root}native-pdf-test.pdf`
    await FileSystem.writeAsStringAsync(uri, pdf)
    try { const extracted = await nativeMobileTools.extractPDF(uri); report.pdf = extracted.text.includes('Bob Mobile PDF validation') } catch { report.pdf = false }
  }
  await FileSystem.writeAsStringAsync(`${root}pro-native-report.json`, JSON.stringify(report, null, 2))
}

function Fixture() {
  const [ready, setReady] = useState(false)
  useEffect(() => { void bootstrap().then(() => setReady(true)) }, [])
  return ready ? <MobileServicesContext.Provider value={services}><App /></MobileServicesContext.Provider> : <View style={{ flex: 1, backgroundColor: '#181818', justifyContent: 'center' }}><ActivityIndicator /></View>
}
registerRootComponent(Fixture)
