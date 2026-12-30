import { useEffect, useRef, useState } from 'react'
import { Alert, AppState } from 'react-native'
import type { Language } from '../i18n'
import { proCopy } from '../ui/proCopy'
import { nativeMobileTools } from '../../modules/bob-mobile-native'

export function useDictation(language: Language, active: boolean, getText: () => string, onText: (text: string) => void) {
  const [listening, setListening] = useState(false)
  const base = useRef('')
  const accepting = useRef(false)
  const starting = useRef(false)
  const generation = useRef(0)
  const available = useRef(active)
  available.current = active
  const callback = useRef(onText)
  callback.current = onText
  const stop = async () => {
    accepting.current = false
    generation.current++
    setListening(false)
    await nativeMobileTools?.stopDictation().catch(() => {})
  }
  useEffect(() => {
    const subscription = nativeMobileTools?.addListener('dictation', event => {
      if (!accepting.current || !available.current) return
      if (event.text) callback.current(`${base.current}${base.current ? ' ' : ''}${event.text}`)
      if (event.final || event.error) { accepting.current = false; setListening(false) }
    })
    const state = AppState.addEventListener('change', next => { if (next !== 'active') void stop() })
    return () => { accepting.current = false; generation.current++; subscription?.remove(); state.remove(); void nativeMobileTools?.stopDictation().catch(() => {}) }
  }, [])
  useEffect(() => { if (!active) void stop() }, [active])
  const toggle = async () => {
    if (accepting.current || starting.current) { await stop(); return }
    if (!active) return
    if (!nativeMobileTools) { Alert.alert(proCopy(language).dictate, proCopy(language).dictationFailed); return }
    const attempt = ++generation.current
    base.current = getText().trimEnd()
    accepting.current = true
    starting.current = true
    setListening(true)
    try {
      await nativeMobileTools.startDictation(({ fr: 'fr-FR', en: 'en-US', es: 'es-ES' })[language])
      if (attempt !== generation.current || !available.current) await nativeMobileTools.stopDictation().catch(() => {})
    } catch (error) {
      if (attempt !== generation.current) return
      accepting.current = false
      setListening(false)
      const code = error && typeof error === 'object' && 'code' in error ? String(error.code) : ''
      Alert.alert(proCopy(language).dictate, proCopy(language)[code.includes('permission') ? 'dictationDenied' : 'dictationFailed'])
    } finally { starting.current = false }
  }
  return { listening, toggle }
}
