// ============================================================
// Bob Work – Vitest test setup
// ============================================================
import '@testing-library/jest-dom'
import { vi } from 'vitest'
import { setTestLocale } from './i18n'

// Keep existing French assertions stable; locale resolution is unit-tested separately.
setTestLocale('fr')

// JSDOM has no layout or scrolling engine. Keep browser scroll calls observable
// without allowing deferred effects to raise unrelated unhandled test errors.
if (!HTMLElement.prototype.scrollIntoView) {
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', { configurable: true, writable: true, value: vi.fn() })
}
