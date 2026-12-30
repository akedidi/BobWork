/** React Native's AbortSignal predates the method used by LangGraph streams. */
export function installRuntimeCompatibility() {
  // LangSmith's environment detection assumes navigator.userAgent is a string.
  // React Native provides navigator.product but may omit userAgent.
  if (typeof navigator !== 'undefined' && typeof navigator.userAgent !== 'string') {
    Object.defineProperty(navigator, 'userAgent', { value: 'bob-mobile/0.1.0 (React Native)', configurable: true })
  }
  if (typeof AbortSignal !== 'undefined' && typeof AbortSignal.prototype.throwIfAborted !== 'function') {
    Object.defineProperty(AbortSignal.prototype, 'throwIfAborted', {
      configurable: true, writable: true,
      value(this: AbortSignal) {
        if (!this.aborted) return
        if (this.reason !== undefined) throw this.reason
        const error = new Error('Aborted'); error.name = 'AbortError'; throw error
      },
    })
  }
}
