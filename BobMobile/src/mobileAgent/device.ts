import './nativeRuntime'
import { SessionStore, SessionPolicyStore } from './sessionStore'
import { MobileRestoreService, type RestoreJournal } from './session'
import * as FileSystem from 'expo-file-system/legacy'
import * as SecureStore from 'expo-secure-store'
import * as DocumentPicker from 'expo-document-picker'
import * as ImagePicker from 'expo-image-picker'
import * as ImageManipulator from 'expo-image-manipulator'
import { fetch as expoFetch } from 'expo/fetch'
import { MobileBobClient, MobileAgentError } from './client'
import { MobileHistory, validConversation } from './history'
import { MobileComposer } from './composer'
import { MAX_FILE_BYTES, byteLength, workspacePath, reversibleText } from './tools'
import { newId, type AgentAttachment, type MobileAgentConfig, type MobileConversation, type Workspace, type WorkspaceFile } from './types'
import { nativeMobileTools } from '../../modules/bob-mobile-native'
import { MobileConfigStore } from './configStore'
export { MOBILE_CONFIG_KEY } from './configStore'

export const MOBILE_MODE_KEY = 'bob_mobile_execution_mode_v1'
export const MOBILE_LANGUAGE_KEY = 'bob_mobile_language_v1'

function root(): string {
  if (!FileSystem.documentDirectory) throw new MobileAgentError('storage')
  return `${FileSystem.documentDirectory}bob-mobile-agent/`
}

async function ensureRoot() { await FileSystem.makeDirectoryAsync(root(), { intermediates: true }) }

const agentFiles = {
  async read(name: string) {
    await ensureRoot()
    const uri = `${root()}${name}`
    if (!(await FileSystem.getInfoAsync(uri)).exists) return null
    return FileSystem.readAsStringAsync(uri)
  },
  async write(name: string, content: string) {
    try { await ensureRoot(); await FileSystem.writeAsStringAsync(`${root()}${name}`, content) }
    catch { throw new MobileAgentError('storage') }
  },
}

export const mobileHistory = new MobileHistory(agentFiles)
export const mobileComposer = new MobileComposer(agentFiles)
export const mobileSessionPolicies = new SessionPolicyStore(agentFiles)
const restorationServices = new Map<string, MobileRestoreService>()
export function mobileRestoration(id: string): MobileRestoreService {
  workspaceRoot(id)
  let service = restorationServices.get(id)
  if (!service) {
    const store = new SessionStore<RestoreJournal | null>(agentFiles, `restore-${id}`, raw => {
      if (raw === null) return null
      const r = raw as RestoreJournal
      if (!r || r.version !== 1 || !['prepared', 'committed'].includes(r.state) || !validConversation(r.original) || !validConversation(r.restored) || r.original.id !== id || r.restored.id !== id || !Array.isArray(r.files) || r.files.length > 200 || JSON.stringify(r).length > 32000000) throw new Error('invalid-restore-journal')
      for (const file of r.files) { workspacePath(file.path); if (![file.before, file.after].every(v => v === null || typeof v === 'string' && byteLength(v) <= MAX_FILE_BYTES)) throw new Error('invalid-restore-journal') }
      return r
    })
    service = new MobileRestoreService(mobileWorkspace(id), { async read() { return await store.read() }, async write(value) { await store.write(value) } })
    restorationServices.set(id, service)
  }
  return service
}

const configStore = new MobileConfigStore(SecureStore)
export async function loadMobileConfig(): Promise<MobileAgentConfig | null> {
  try { return await configStore.load() } catch { throw new MobileAgentError('invalid-config') }
}
export const loadMobileProviderConfig = (provider: 'ica' | 'bob') => configStore.loadProvider(provider)

export async function saveMobileConfig(config: MobileAgentConfig) {
  await configStore.save(config)
}

export async function forgetMobileConfig(provider?: 'ica' | 'bob') { await configStore.forget(provider) }

export function mobileClient(config: MobileAgentConfig, conversationId?: string) {
  return new MobileBobClient(config, expoFetch as unknown as typeof fetch, { resolveImage: conversationId ? async attachment => {
    const uri = mobileFileUri(conversationId, attachment.path)
    const info = await FileSystem.getInfoAsync(uri)
    if (!info.exists || info.isDirectory || info.size > 4 * 1024 * 1024) throw new Error('image-unavailable')
    const data = await FileSystem.readAsStringAsync(uri, { encoding: FileSystem.EncodingType.Base64 })
    return `data:${attachment.mimeType};base64,${data}`
  } : undefined })
}

function workspaceRoot(id: string) {
  if (!/^[a-z0-9-]{1,80}$/.test(id)) throw new MobileAgentError('storage')
  return `${root()}workspaces/${id}/`
}

export function mobileFileUri(id: string, path: string) { return workspaceRoot(id) + workspacePath(path).split('/').map(encodeURIComponent).join('/') }

export function mobileWorkspace(id: string): Workspace {
  const base = workspaceRoot(id)
  const prepare = () => FileSystem.makeDirectoryAsync(base, { intermediates: true })
  return {
    async list(path) {
      await prepare()
      const relative = workspacePath(path, true)
      const uri = relative ? mobileFileUri(id, relative) : base
      const names = (await FileSystem.readDirectoryAsync(uri)).sort()
      // Bound metadata work as well as the result returned to the model.
      return Promise.all(names.slice(0, 201).map(async name => {
        const info = await FileSystem.getInfoAsync(`${uri.replace(/\/$/, '')}/${encodeURIComponent(name)}`)
        return { name, directory: info.exists && info.isDirectory, ...(info.exists && !info.isDirectory ? { size: info.size } : {}) } satisfies WorkspaceFile
      }))
    },
    async read(path) {
      const uri = mobileFileUri(id, path)
      const info = await FileSystem.getInfoAsync(uri)
      if (!info.exists || info.isDirectory || info.size > MAX_FILE_BYTES) throw new Error('file-unavailable-or-too-large')
      const content = await FileSystem.readAsStringAsync(uri)
      if (!reversibleText(content)) throw new Error('file-not-utf8-text')
      return content
    },
    async remove(path) {
      const uri = mobileFileUri(id, path), info = await FileSystem.getInfoAsync(uri)
      if (info.exists && info.isDirectory) throw new Error('not-a-file')
      await FileSystem.deleteAsync(uri, { idempotent: true })
    },
    async write(path, content) {
      if (byteLength(content) > MAX_FILE_BYTES || !reversibleText(content)) throw new Error('file-too-large-or-not-text')
      const uri = mobileFileUri(id, path)
      await FileSystem.makeDirectoryAsync(uri.slice(0, uri.lastIndexOf('/')), { intermediates: true })
      await FileSystem.writeAsStringAsync(uri, content)
    },
  }
}

export async function importMobileFile(id: string): Promise<string | null> {
  const result = await DocumentPicker.getDocumentAsync({ type: ['text/*', 'application/json', 'application/xml', 'application/javascript'], copyToCacheDirectory: true, multiple: false })
  if (result.canceled || !result.assets[0]) return null
  const asset = result.assets[0]
  const info = await FileSystem.getInfoAsync(asset.uri)
  if (!info.exists || info.isDirectory || info.size > MAX_FILE_BYTES) throw new Error('file-too-large')
  const content = await FileSystem.readAsStringAsync(asset.uri)
  if (byteLength(content) > MAX_FILE_BYTES || content.includes('\x00')) throw new Error('not-a-text-file')
  const original = asset.name.replace(/[\\/:%\x00-\x1f]/g, '_').trim() || 'import.txt'
  let name = original === '.' || original === '..' ? 'import.txt' : original
  const names = new Set((await mobileWorkspace(id).list('')).map(file => file.name))
  let suffix = 1
  while (names.has(name)) name = `${suffix++}-${original}`
  await mobileWorkspace(id).write(name, content)
  return name
}

export async function deleteMobileWorkspace(id: string) {
  await FileSystem.deleteAsync(workspaceRoot(id), { idempotent: true })
}

export async function importAgentAttachment(id: string, kind: 'document' | 'photo' | 'camera'): Promise<AgentAttachment | null> {
  await FileSystem.makeDirectoryAsync(workspaceRoot(id), { intermediates: true })
  if (kind !== 'document') {
    if (kind === 'camera' && !(await ImagePicker.requestCameraPermissionsAsync()).granted) throw new Error('camera-permission')
    const options: ImagePicker.ImagePickerOptions = { mediaTypes: ['images'], quality: .9, allowsEditing: false }
    const result = kind === 'camera' ? await ImagePicker.launchCameraAsync(options) : await ImagePicker.launchImageLibraryAsync(options)
    if (result.canceled || !result.assets[0]) return null
    const image = result.assets[0]
    const resized = await ImageManipulator.manipulateAsync(image.uri, [{ resize: image.width >= image.height ? { width: Math.min(1536, image.width) } : { height: Math.min(1536, image.height) } }], { compress: .78, format: ImageManipulator.SaveFormat.JPEG })
    const path = `image-${newId()}.jpg`
    await FileSystem.copyAsync({ from: resized.uri, to: mobileFileUri(id, path) })
    const info = await FileSystem.getInfoAsync(mobileFileUri(id, path))
    if (!info.exists || info.isDirectory || info.size > 4 * 1024 * 1024) throw new Error('image-too-large')
    return { id: newId(), name: image.fileName || path, path, kind: 'image', mimeType: 'image/jpeg', size: info.size }
  }
  const result = await DocumentPicker.getDocumentAsync({ type: ['text/*', 'application/pdf', 'application/json', 'application/xml', 'application/javascript'], copyToCacheDirectory: true, multiple: false })
  if (result.canceled || !result.assets[0]) return null
  const asset = result.assets[0]
  const info = await FileSystem.getInfoAsync(asset.uri)
  if (!info.exists || info.isDirectory) throw new Error('file-unavailable')
  const prefix = newId()
  const name = asset.name.replace(/[\\/:%\x00-\x1f]/g, '_').trim() || 'document.txt'
  const pdf = asset.mimeType === 'application/pdf' || name.toLowerCase().endsWith('.pdf')
  if (info.size > (pdf ? 20 * 1024 * 1024 : MAX_FILE_BYTES)) throw new Error(pdf ? 'pdf-too-large' : 'text-too-large')
  if (pdf) {
    if (!nativeMobileTools) throw new Error('pdf-unavailable')
    const extracted = await nativeMobileTools.extractPDF(asset.uri)
    if (!extracted.text.trim()) throw new Error('pdf-empty')
    const path = `${prefix}-${name}.txt`, originalPath = `${prefix}-${name}`
    await mobileWorkspace(id).write(path, extracted.text)
    await FileSystem.copyAsync({ from: asset.uri, to: mobileFileUri(id, originalPath) })
    return { id: prefix, name, path, originalPath, kind: 'document', mimeType: 'application/pdf', size: info.size, truncated: extracted.truncated }
  }
  const content = await FileSystem.readAsStringAsync(asset.uri)
  if (content.includes('\x00')) throw new Error('not-text')
  const path = `${prefix}-${name}`
  await mobileWorkspace(id).write(path, content)
  return { id: prefix, name, path, kind: 'document', mimeType: asset.mimeType || 'text/plain', size: info.size }
}

export async function forkMobileConversation(source: MobileConversation, beforeMessage: number): Promise<MobileConversation> {
  const id = newId(), now = new Date().toISOString()
  const from = workspaceRoot(source.id), to = workspaceRoot(id)
  await ensureRoot()
  if ((await FileSystem.getInfoAsync(from)).exists) await FileSystem.copyAsync({ from, to })
  const keepMemory = (source.contextFrom ?? 0) <= beforeMessage
  const activity = source.activity?.filter(event => event.messageIndex !== undefined && event.messageIndex < beforeMessage).map(event => ({ ...event }))
  return { ...source, executionPlan: undefined, result: undefined, activity, turns: [], lifecycleRuns: {}, metrics: [], id, title: `${source.title.replace(/ · \d+$/, '')} · ${Number(source.title.match(/ · (\d+)$/)?.[1] ?? 1) + 1}`, createdAt: now, updatedAt: now, messages: source.messages.slice(0, beforeMessage), contextFrom: keepMemory ? source.contextFrom : undefined, contextSummary: keepMemory ? source.contextSummary : undefined, state: 'idle', error: undefined, pinned: false, archived: false, usage: { promptTokens: 0, completionTokens: 0 } }
}
