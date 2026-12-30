import { configProvider, validateConfig } from './client.ts'
import type { MobileAgentConfig } from './types.ts'

export const MOBILE_CONFIG_KEY = 'bob_mobile_ibm_agent_v1'
interface SecureConfigStorage {
  getItemAsync(key: string): Promise<string | null>
  setItemAsync(key: string, value: string): Promise<void>
  deleteItemAsync(key: string): Promise<void>
}
const profileKey = (provider: 'ica' | 'bob') => `${MOBILE_CONFIG_KEY}_${provider}`

/** Independent secure credentials for ICA and Bob; migrates the original slot. */
export class MobileConfigStore {
  private storage: SecureConfigStorage
  constructor(storage: SecureConfigStorage) { this.storage = storage }
  async load(): Promise<MobileAgentConfig | null> {
    const raw = await this.storage.getItemAsync(MOBILE_CONFIG_KEY)
    return raw ? validateConfig(JSON.parse(raw)) : null
  }
  async loadProvider(provider: 'ica' | 'bob'): Promise<MobileAgentConfig | null> {
    const raw = await this.storage.getItemAsync(profileKey(provider))
    if (raw) {
      const config = validateConfig(JSON.parse(raw))
      if (configProvider(config) !== provider) throw new Error('invalid-provider-profile')
      return config
    }
    const current = await this.load()
    return current && configProvider(current) === provider ? current : null
  }
  async save(config: MobileAgentConfig): Promise<void> {
    const next = validateConfig(config)
    const current = await this.load()
    if (current) await this.storage.setItemAsync(profileKey(configProvider(current)), JSON.stringify(current))
    await this.storage.setItemAsync(profileKey(configProvider(next)), JSON.stringify(next))
    await this.storage.setItemAsync(MOBILE_CONFIG_KEY, JSON.stringify(next))
  }
  async forget(provider?: 'ica' | 'bob'): Promise<void> {
    const current = await this.load()
    const selected = provider ?? (current ? configProvider(current) : undefined)
    if (selected) await this.storage.deleteItemAsync(profileKey(selected))
    if (!current || configProvider(current) === selected) await this.storage.deleteItemAsync(MOBILE_CONFIG_KEY)
  }
}
