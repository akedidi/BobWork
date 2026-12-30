import { validateExtension, type MobileExtension } from './extensions.ts'

/** Read older libraries independently of the size of today's built-in catalogue. */
export function parseExtensionSnapshot(text: string): { revision: number; items: MobileExtension[]; disabled: string[] } {
  const value = JSON.parse(text)
  if (value?.version !== 1 || !Number.isSafeInteger(value.revision) || value.revision < 0 || !Array.isArray(value.items) || value.items.length > 100) throw new Error('extension-storage')
  const items = value.items.map(validateExtension) as MobileExtension[]
  if (new Set(items.map(item => item.id)).size !== items.length) throw new Error('extension-storage')
  const disabled = value.disabledBuiltinSkills ?? []
  if (!Array.isArray(disabled) || disabled.length > 1000 || disabled.some(id => typeof id !== 'string' || !/^[a-z0-9][a-z0-9._-]{0,79}$/.test(id))) throw new Error('extension-storage')
  return { revision: value.revision, items, disabled }
}
