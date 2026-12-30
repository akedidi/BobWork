import React, { useMemo } from 'react'
import { KeyboardAvoidingView, Modal, PanResponder, Platform, Pressable, StyleSheet, Text, View } from 'react-native'
import { Ionicons } from '@expo/vector-icons'
import { useSafeAreaInsets } from 'react-native-safe-area-context'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { deviceLanguage } from '../i18n'

export function AppModal({ visible, title, onClose, onDismiss, children, testID, closeLabel, dismissOnSwipe = false }: { visible: boolean; title: string; onClose: () => void; onDismiss?: () => void; children: React.ReactNode; testID?: string; closeLabel?: string; dismissOnSwipe?: boolean }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)
  const insets = useSafeAreaInsets()

  const swipe = useMemo(() => PanResponder.create({
    onStartShouldSetPanResponder: () => dismissOnSwipe,
    onPanResponderTerminationRequest: () => false,
    onMoveShouldSetPanResponder: (_, gesture) => dismissOnSwipe && gesture.dy > 12 && Math.abs(gesture.dy) > Math.abs(gesture.dx) * 1.5,
    onPanResponderRelease: (_, gesture) => { if (gesture.dy > 60 || gesture.vy > .7) onClose() },
  }), [dismissOnSwipe, onClose])
  return (
    <Modal visible={visible} transparent animationType="slide" onRequestClose={onClose} onDismiss={onDismiss}>
      <KeyboardAvoidingView style={[styles.overlay, { paddingTop: insets.top, paddingLeft: insets.left, paddingRight: insets.right }]} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
        <Pressable style={StyleSheet.absoluteFill} onPress={onClose} />
        <View accessibilityViewIsModal onAccessibilityEscape={onClose} testID={testID} style={[styles.sheet, { paddingBottom: Math.max(Platform.OS === 'ios' ? 34 : 20, insets.bottom + 8) }]}>
          <View testID={testID ? `${testID}-drag` : undefined} {...swipe.panHandlers}>
          <View style={styles.handle} />
          <View style={styles.header}>
            <Text style={styles.title} numberOfLines={2}>{title}</Text>
            <Pressable testID={testID ? `${testID}-close` : undefined} accessibilityLabel={closeLabel ?? { fr: 'Fermer', en: 'Close', es: 'Cerrar' }[deviceLanguage()]} accessibilityRole="button" onPress={onClose} style={styles.close}>
              <Ionicons name="close" size={24} color={colors.textMuted} />
            </Pressable>
          </View>
          </View>
          {children}
        </View>
      </KeyboardAvoidingView>
    </Modal>
  )
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  overlay: { flex: 1, justifyContent: 'flex-end', backgroundColor: 'rgba(0,0,0,.58)' },
  sheet: { width: '100%', maxWidth: 560, alignSelf: 'center', maxHeight: '88%', backgroundColor: colors.surface, borderTopLeftRadius: 24, borderTopRightRadius: 24, borderWidth: StyleSheet.hairlineWidth, borderColor: colors.border, padding: 18, paddingBottom: Platform.OS === 'ios' ? 34 : 20 },
  close: { minWidth: 44, minHeight: 44, justifyContent: 'center', alignItems: 'center', borderRadius: 22, backgroundColor: colors.surfaceRaised },
  handle: { width: 42, height: 4, borderRadius: 99, backgroundColor: colors.border, alignSelf: 'center', marginBottom: 14 },
  header: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', marginBottom: 16 },
  title: { flex: 1, minWidth: 0, paddingRight: 12, color: colors.text, fontSize: 20, fontWeight: '800' },
})
