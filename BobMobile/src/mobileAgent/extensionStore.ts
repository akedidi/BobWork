import * as FileSystem from 'expo-file-system/legacy'
import * as SecureStore from 'expo-secure-store'
import { importExtensions, validateExtension, type MobileExtension } from './extensions'
import { newId } from './types'
import * as DocumentPicker from 'expo-document-picker'
import { mergeBuiltinSkills, splitBuiltinSkills } from './builtinSkills'
import { parseExtensionSnapshot } from './extensionSnapshot'

function folder() { if (!FileSystem.documentDirectory) throw new Error('extension-storage'); return `${FileSystem.documentDirectory}bob-mobile-extensions/` }
const secretKey = (id: string) => `bob_mobile_extension_${validateId(id)}`
function validateId(id: string) { if (!/^[a-z0-9][a-z0-9._-]{0,79}$/.test(id)) throw new Error('invalid-id'); return id }
let revision = 0
let queue: Promise<unknown> = Promise.resolve()
export async function loadExtensions(): Promise<MobileExtension[]> {
  await queue
  const slots = await Promise.all([0, 1].map(async slot => {
    const file = `${folder()}extensions-${slot}.json`
    if (!(await FileSystem.getInfoAsync(file)).exists) return null
    return FileSystem.readAsStringAsync(file)
  }))
  const valid: { revision: number; items: MobileExtension[]; disabled: string[] }[] = []
  for (const text of slots) {
    if (text === null) continue
    try {
      valid.push(parseExtensionSnapshot(text))
    } catch { /* The previous revision remains readable if a write was interrupted. */ }
  }
  if (!valid.length && slots.some(value => value !== null)) throw new Error('extension-storage')
  const latest = valid.sort((a, b) => b.revision - a.revision)[0]
  revision = latest?.revision ?? 0
  return mergeBuiltinSkills(latest?.items ?? [], latest?.disabled ?? [])
}
export function saveExtensions(items: MobileExtension[]): Promise<void> {
  const { custom, disabled } = splitBuiltinSkills(items)
  if (custom.length > 100 || new Set(items.map(e => e.id)).size !== items.length) return Promise.reject(new Error('too-many-extensions'))
  const snapshot = custom.map(validateExtension)
  const result = queue.then(async () => {
    await FileSystem.makeDirectoryAsync(folder(), { intermediates: true })
    const next = revision + 1
    await FileSystem.writeAsStringAsync(`${folder()}extensions-${next % 2}.json`, JSON.stringify({ version: 1, revision: next, items: snapshot, disabledBuiltinSkills: disabled }))
    revision = next
  })
  queue = result.catch(() => {})
  return result
}
export const readExtensionSecret = (id: string) => SecureStore.getItemAsync(secretKey(id))
export async function writeExtensionSecret(id: string, value: string) {
  if (value.length > 1800 || /[\r\n]/.test(value)) throw new Error('invalid-connector-key')
  if (value) await SecureStore.setItemAsync(secretKey(id), value)
  else await SecureStore.deleteItemAsync(secretKey(id))
}
export async function pickExtensions(): Promise<MobileExtension[]> {
  const picked = await DocumentPicker.getDocumentAsync({ type: '*/*', copyToCacheDirectory: true })
  if (picked.canceled) return []
  const file = picked.assets[0]!
  if ((file.size ?? 0) > 150000) throw new Error('import-too-large')
  const text = await FileSystem.readAsStringAsync(file.uri)
  return importExtensions(text, file.name, newId)
}
