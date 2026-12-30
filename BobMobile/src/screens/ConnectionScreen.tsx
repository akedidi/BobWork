import { Ionicons } from '@expo/vector-icons'
import { CameraView, useCameraPermissions } from 'expo-camera'
import * as Clipboard from 'expo-clipboard'
import React, { useContext, useRef, useState } from 'react'
import { ActivityIndicator, KeyboardAvoidingView, Linking, Modal, Platform, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native'
import { SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context'
import { ApiError, parseConnectionLink } from '../api'
import { AppContext } from '../context/AppContext'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { desktopCopy } from '../remote/copy'
import { proCopy } from '../ui/proCopy'

export function ConnectionScreen({ onOpenMobileAgent, onConnected, onBack }: { onOpenMobileAgent: () => void; onConnected?: () => void; onBack?: () => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const insets = useSafeAreaInsets()
  const { t, connect, language } = useContext(AppContext)
  const copy = proCopy(language)
  const names = desktopCopy(language)
  const [name, setName] = useState('')
  const [link, setLink] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [scanning, setScanning] = useState(false)
  const [cameraPermission, requestCameraPermission] = useCameraPermissions()
  const scanLock = useRef(false)
  let destination = ''
  try { destination = new URL(parseConnectionLink(link).serverUrl).host } catch { /* Incomplete input. */ }
  const submit = async () => {
    if (busy) return
    setBusy(true); setError('')
    try { await connect(link, name); onConnected?.() }
    catch (caught) {
      if (caught instanceof ApiError && caught.message === 'missing-token') setError(t('missingToken'))
      else if (caught instanceof ApiError && caught.message === 'invalid-link') setError(t('invalidLink'))
      else if (caught instanceof ApiError && caught.message === 'request-timeout') setError(t('connectionTimeout'))
      else if (caught instanceof ApiError && caught.message === 'api-unavailable') setError(t('apiUnavailable'))
      else if (caught instanceof ApiError && [401, 403, 404, 410].includes(caught.status ?? 0)) setError(t('connectionExpired'))
      else setError(t('connectionFailed'))
    } finally { setBusy(false) }
  }
  const scanned = (data: string) => {
    if (scanLock.current) return
    scanLock.current = true; setScanning(false)
    try { parseConnectionLink(data); setLink(data); setError('') }
    catch { setError(copy.invalidQR) }
  }
  return <KeyboardAvoidingView enabled={false} style={commonStyles.screen} behavior={Platform.OS === 'ios' ? 'padding' : undefined} keyboardVerticalOffset={insets.top + 64}>
    {onBack && <Pressable accessibilityRole="button" disabled={busy} accessibilityLabel={copy.back} style={styles.back} onPress={onBack}><Ionicons name="chevron-back" size={24} color={colors.text} /><Text style={styles.linkText}>{copy.back}</Text></Pressable>}
    <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled">
      <View style={styles.heroIcon}><Ionicons name="laptop-outline" size={42} color={colors.text} /></View>
      <Text style={styles.title}>{copy.pairingTitle}</Text><Text style={styles.description}>{copy.pairingDesc}</Text>
      <Pressable accessibilityRole="button" testID="pair-scan" style={styles.scanButton} disabled={busy} onPress={() => { scanLock.current = false; setScanning(true) }}><Ionicons name="qr-code-outline" size={23} color={colors.buttonText} /><Text style={styles.scanLabel}>{copy.scan}</Text></Pressable>
      <View style={styles.divider}><View style={styles.line} /><Text style={styles.or}>{language === 'fr' ? 'ou' : language === 'es' ? 'o' : 'or'}</Text><View style={styles.line} /></View>
      <Text style={commonStyles.label}>{names.name}</Text>
      <TextInput testID="pair-name" accessibilityLabel={names.name} style={[commonStyles.input, { marginBottom: 18 }]} value={name} onChangeText={setName} placeholder={names.namePlaceholder} placeholderTextColor={colors.textMuted} editable={!busy} maxLength={60} autoCorrect={false} />
      <Text style={commonStyles.label}>{copy.link}</Text>
      <TextInput testID="pair-link" accessibilityLabel={copy.link} style={[commonStyles.input, styles.linkInput]} value={link} onChangeText={value => { setLink(value); setError('') }} placeholder="https://…/#token=…" placeholderTextColor={colors.textMuted} autoCapitalize="none" autoCorrect={false} keyboardType="url" editable={!busy} maxLength={12_000} />
      <Pressable accessibilityRole="button" disabled={busy} style={styles.paste} onPress={() => void Clipboard.getStringAsync().then(setLink).catch(() => setError(copy.failure))}><Ionicons name="clipboard-outline" size={17} color={colors.textMuted} /><Text style={styles.linkText}>{copy.paste}</Text></Pressable>
      {destination ? <View style={styles.destination}><Ionicons name="shield-checkmark-outline" size={18} color={colors.success} /><Text style={styles.description}>{destination}</Text></View> : null}
      {error ? <Text style={styles.error} accessibilityRole="alert">{error}</Text> : null}
      <Pressable accessibilityRole="button" testID="pair-connect" disabled={!link.trim() || busy} style={[commonStyles.primaryButton, styles.connectButton, (!link.trim() || busy) && styles.disabled]} onPress={() => void submit()}>{busy ? <View style={styles.row}><ActivityIndicator color={colors.buttonText} /><Text style={styles.scanLabel}>{copy.connecting}</Text></View> : <Text style={styles.scanLabel}>{copy.connect}</Text>}</Pressable>
      <Text style={styles.privacy}>{copy.connectedHint}</Text>
      <Pressable accessibilityRole="button" disabled={busy} style={styles.mobileEntry} onPress={onOpenMobileAgent}><Ionicons name="phone-portrait-outline" size={17} color={colors.textMuted} /><Text style={styles.linkText}>{copy.mobile}</Text><Ionicons name="arrow-forward" size={16} color={colors.textMuted} /></Pressable>
    </ScrollView>
    <Modal visible={scanning} animationType="slide" onRequestClose={() => setScanning(false)}><SafeAreaView style={commonStyles.screen}>
      <View style={styles.cameraHeader}><Text style={styles.cameraTitle}>{copy.scan}</Text><Pressable accessibilityRole="button" accessibilityLabel={copy.close} onPress={() => setScanning(false)} style={styles.back}><Ionicons name="close" size={26} color={colors.text} /></Pressable></View>
      {cameraPermission?.granted ? <View style={styles.camera}><CameraView style={StyleSheet.absoluteFill} facing="back" barcodeScannerSettings={{ barcodeTypes: ['qr'] }} onBarcodeScanned={event => scanned(event.data)} /><View pointerEvents="none" style={styles.scanFrame} /></View> : <View style={commonStyles.empty}><Ionicons name="camera-outline" color={colors.textMuted} size={48} /><Text style={commonStyles.emptyText}>{copy.cameraPermission}</Text><Pressable accessibilityRole="button" style={commonStyles.primaryButton} onPress={() => { if (cameraPermission?.canAskAgain === false) void Linking.openSettings(); else void requestCameraPermission() }}><Text style={commonStyles.primaryButtonText}>{copy.allowCamera}</Text></Pressable></View>}
      <Text style={[styles.privacy, { padding: 22 }]}>{copy.pairingDesc}</Text>
    </SafeAreaView></Modal>
  </KeyboardAvoidingView>
}
const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  content: { flexGrow: 1, justifyContent: 'center', padding: 26, paddingTop: 26, paddingBottom: 36, maxWidth: 520, width: '100%', alignSelf: 'center' }, back: { flexDirection: 'row', alignItems: 'center', padding: 12, gap: 4 }, heroIcon: { width: 82, height: 82, borderRadius: 25, backgroundColor: colors.surfaceRaised, alignItems: 'center', justifyContent: 'center', alignSelf: 'center', marginBottom: 25 }, title: { fontSize: 29, lineHeight: 36, color: colors.text, fontWeight: '600', textAlign: 'center', letterSpacing: -.6 }, description: { fontSize: 14, lineHeight: 22, color: colors.textMuted, textAlign: 'center', marginTop: 12 }, scanButton: { height: 56, borderRadius: 28, flexDirection: 'row', gap: 11, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.button, marginTop: 30 }, scanLabel: { color: colors.buttonText, fontWeight: '700', fontSize: 15 }, divider: { flexDirection: 'row', alignItems: 'center', gap: 12, marginVertical: 24 }, line: { flex: 1, height: 1, backgroundColor: colors.border }, or: { color: colors.textMuted, fontSize: 12 }, linkInput: { height: 52, fontSize: 13 }, paste: { flexDirection: 'row', alignItems: 'center', gap: 8, alignSelf: 'flex-end', paddingVertical: 14 }, linkText: { fontSize: 13, color: colors.textMuted }, destination: { flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 9, paddingBottom: 12 }, connectButton: { backgroundColor: colors.button, borderRadius: 26, height: 52 }, disabled: { opacity: .4 }, privacy: { color: colors.textMuted, fontSize: 12, textAlign: 'center', lineHeight: 19, marginTop: 17 }, error: { color: colors.danger, lineHeight: 20, marginBottom: 14 }, mobileEntry: { flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8, marginTop: 25, padding: 10 }, row: { flexDirection: 'row', alignItems: 'center', gap: 10 }, camera: { flex: 1, alignItems: 'center', justifyContent: 'center' }, scanFrame: { width: 250, height: 250, borderColor: '#fff', borderWidth: 2, borderRadius: 25 }, cameraHeader: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: 22 }, cameraTitle: { color: colors.text, fontSize: 19, fontWeight: '700' },
})
