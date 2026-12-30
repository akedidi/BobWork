import { getRandomValues, randomUUID } from 'expo-crypto'
import { installRuntimeCompatibility } from './runtimeCompatibility'

installRuntimeCompatibility()

// LangGraph's UUID implementation needs Web Crypto random bytes. Use the
// maintained Expo native implementation; retain any existing platform methods.
if (typeof globalThis.crypto === 'undefined') {
  Object.defineProperty(globalThis, 'crypto', { value: { getRandomValues, randomUUID }, configurable: true, writable: true })
} else {
  if (typeof globalThis.crypto.getRandomValues !== 'function') Object.defineProperty(globalThis.crypto, 'getRandomValues', { value: getRandomValues, configurable: true })
  if (typeof globalThis.crypto.randomUUID !== 'function') Object.defineProperty(globalThis.crypto, 'randomUUID', { value: randomUUID, configurable: true })
}
