import React, { useContext, useEffect, useRef, useState } from 'react'
import { ActivityIndicator, FlatList, InteractionManager, Keyboard, Platform, Pressable, Text, TextInput, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import { AppModal } from './AppModal'
import { MobileServicesContext } from '../mobileAgent/MobileServices'
import { configProvider, errorCode, MobileAgentError } from '../mobileAgent/client'
import { mobileErrorText } from '../mobileAgent/copy'
import type { AgentErrorCode, MobileAgentConfig } from '../mobileAgent/types'
import type { Language } from '../i18n'
import { useTheme } from '../theme'
import { chatErgonomicsCopy, headerModelLabel } from '../ui/chatErgonomics'

export function MobileModelPicker({ visible, config, language, onChoose, onClose, onAccount }: {
  visible: boolean; config: MobileAgentConfig | null; language: Language
  onChoose: (model: string) => Promise<void>; onClose: () => void; onAccount: () => void
}) {
  const { colors, commonStyles } = useTheme(), copy = chatErgonomicsCopy[language]
  const services = useContext(MobileServicesContext)
  const [models, setModels] = useState<string[]>([]), [search, setSearch] = useState(''), [manual, setManual] = useState('')
  const [manualOpen, setManualOpen] = useState(false)
  const [loading, setLoading] = useState(false), [saving, setSaving] = useState(false), [error, setError] = useState<AgentErrorCode | null>(null)
  const [attempt, setAttempt] = useState(0), accountAfterClose = useRef(false), saveLock = useRef(false)
  const active = useRef(false), mounted = useRef(true)
  useEffect(() => { mounted.current = true; return () => { mounted.current = false } }, [])
  useEffect(() => {
    active.current = visible
    if (!visible) return
    setManualOpen(config ? configProvider(config) !== 'ica' : false)
    setSearch(''); setManual(config?.model ?? ''); setError(null); setModels(config?.model ? [config.model] : [])
    const controller = new AbortController()
    if (config && configProvider(config) === 'ica') {
      setLoading(true)
      void services.createClient(config).listModels(controller.signal).then(items => {
        if (!controller.signal.aborted) setModels(Array.from(new Set([config.model, ...items].filter(Boolean))))
      }).catch(error => { if (!controller.signal.aborted) setError(errorCode(error, controller.signal)) })
        .finally(() => { if (!controller.signal.aborted) setLoading(false) })
    } else setLoading(false)
    return () => { active.current = false; controller.abort() }
  }, [visible, config, services, attempt])
  const close = () => { if (!saveLock.current) { Keyboard.dismiss(); onClose() } }
  const account = () => { accountAfterClose.current = true; close(); if (Platform.OS !== 'ios') InteractionManager.runAfterInteractions(finishClose) }
  const finishClose = () => { if (accountAfterClose.current) { accountAfterClose.current = false; onAccount() } }
  async function select(model: string) {
    if (saveLock.current || !model.trim()) return
    saveLock.current = true; setSaving(true); setError(null); Keyboard.dismiss()
    try { await onChoose(model.trim()); if (active.current) onClose() }
    catch (error) { if (active.current) setError(error instanceof MobileAgentError ? error.code : 'storage') }
    finally { saveLock.current = false; if (mounted.current) setSaving(false) }
  }
  const row = { minHeight: 52, flexDirection: 'row' as const, alignItems: 'center' as const, gap: 12, paddingVertical: 10 }
  return <AppModal testID="model-picker" visible={visible} title={copy.model} dismissOnSwipe onClose={close} onDismiss={finishClose}>
    <Text style={{ color: colors.textMuted, marginBottom: 12 }}>{copy.saved}</Text>
    {config && <>
      {!manualOpen ? <TextInput testID="model-search" accessibilityLabel={copy.search} placeholder={copy.search} placeholderTextColor={colors.textMuted} value={search} onChangeText={setSearch} autoCorrect={false} autoCapitalize="none" style={commonStyles.input} /> : <Text style={{ color: colors.textMuted }}>{copy.manual}</Text>}
      {loading && <View style={row}><ActivityIndicator color={colors.textMuted} /><Text style={{ color: colors.textMuted }}>{copy.loading}</Text></View>}
      {!manualOpen && <FlatList testID="model-list" style={{ maxHeight: 280 }} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" data={models.filter(m => m.toLocaleLowerCase().includes(search.toLocaleLowerCase()))} keyExtractor={item => item}
        ListEmptyComponent={!loading ? <Text style={{ color: colors.textMuted, paddingVertical: 18 }}>{copy.empty}</Text> : null}
        renderItem={({ item }) => <Pressable testID={`model-option-${item}`} disabled={saving} accessibilityRole="radio" accessibilityState={{ checked: config.model === item, disabled: saving }} style={row} onPress={() => void select(item)}>
          <View style={{ flex: 1 }}><Text style={{ color: colors.text, fontSize: 16 }}>{headerModelLabel(item)}</Text><Text style={{ color: colors.textMuted, fontSize: 12 }}>{item}</Text></View>{config.model === item && <Ionicons name="checkmark" size={22} color={colors.accent} />}
        </Pressable>} />}
      {configProvider(config) === 'ica' && <Pressable testID="model-manual-toggle" accessibilityRole="button" style={row} onPress={() => { Keyboard.dismiss(); setManualOpen(value => !value) }}><Ionicons name={manualOpen ? 'list-outline' : 'pencil-outline'} size={20} color={colors.textMuted} /><Text style={{ color: colors.text }}>{manualOpen ? copy.catalogue : copy.manualEntry}</Text></Pressable>}
      {manualOpen && <><Text style={[commonStyles.label, { marginTop: 10 }]}>{copy.custom}</Text>
      <TextInput testID="model-custom-input" accessibilityLabel={copy.custom} value={manual} onChangeText={setManual} autoCapitalize="none" autoCorrect={false} maxLength={256} editable={!saving} style={commonStyles.input} />
      <Pressable testID="model-apply" accessibilityRole="button" disabled={saving || !manual.trim()} style={[commonStyles.primaryButton, { marginTop: 10, opacity: saving || !manual.trim() ? .5 : 1 }]} onPress={() => void select(manual)}>{saving ? <ActivityIndicator color={colors.buttonText} /> : <Text style={commonStyles.primaryButtonText}>{copy.choose}</Text>}</Pressable></>}
    </>}
    {error && <View accessibilityLiveRegion="polite" style={{ gap: 10, marginTop: 12 }}><Text accessibilityRole="alert" style={{ color: colors.danger }}>{mobileErrorText(language, error)}</Text>{!saving && <Pressable testID="model-retry" accessibilityRole="button" style={commonStyles.secondaryButton} onPress={() => setAttempt(n => n + 1)}><Text style={commonStyles.secondaryButtonText}>{copy.retry}</Text></Pressable>}</View>}
    <Pressable testID="model-account" accessibilityRole="button" disabled={saving} style={[commonStyles.secondaryButton, { marginTop: 12 }]} onPress={account}><Text style={commonStyles.secondaryButtonText}>{copy.account}</Text></Pressable>
  </AppModal>
}
