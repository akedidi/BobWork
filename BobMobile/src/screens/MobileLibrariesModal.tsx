import React, { useRef } from 'react'
import { Modal, Platform } from 'react-native'
import { SafeAreaProvider, SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context'
import type { Language } from '../i18n'
import type { MobileExtension } from '../mobileAgent/extensions'
import { useTheme } from '../theme'
import { MobileExtensionsScreen } from './MobileExtensionsScreen'
import { MobileIntegrationsScreen } from './MobileIntegrationsScreen'

/** One native presentation owns both destinations, including in-place navigation between them. */
export function MobileLibrariesModal({ visible, section, language, items, onChange, onClose, onIntegrations }: { visible: boolean; section: 'all' | 'integrations'; language: Language; items: MobileExtension[]; onChange: (items: MobileExtension[]) => void; onClose: () => void; onIntegrations: () => void }) {
  const { commonStyles } = useTheme(), insets = useSafeAreaInsets(), screen = useRef<{ back: () => void }>(null)
  const props = { visible, language, items, onChange, onClose, ref: screen }
  return <Modal visible={visible} animationType="slide" onRequestClose={() => screen.current?.back()}><SafeAreaProvider><SafeAreaView edges={['left', 'right', 'bottom']} style={[commonStyles.screen, { paddingTop: Math.max(insets.top, Platform.OS === 'ios' ? 48 : 0) }]}>
    {visible && (section === 'integrations' ? <MobileIntegrationsScreen {...props} /> : <MobileExtensionsScreen {...props} onIntegrations={onIntegrations} />)}
  </SafeAreaView></SafeAreaProvider></Modal>
}
