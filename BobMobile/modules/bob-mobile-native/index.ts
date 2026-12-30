import { requireOptionalNativeModule } from 'expo-modules-core'

export interface DictationEvent { text?: string; final?: boolean; error?: string }
interface BobMobileNative {
  capabilities(): { pdf: boolean; dictation: boolean }
  extractPDF(uri: string): Promise<{ text: string; pages: number; truncated: boolean }>
  startDictation(locale: string): Promise<void>
  stopDictation(): Promise<void>
  addListener(name: 'dictation', callback: (event: DictationEvent) => void): { remove(): void }
}
export const nativeMobileTools = requireOptionalNativeModule<BobMobileNative>('BobMobileNative')
