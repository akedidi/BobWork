import { Ionicons } from '@expo/vector-icons'
import React from 'react'
import { View } from 'react-native'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'

export function NoProjectIcon({ size = 18, color }: { size?: number; color?: string }) {
  const { colors, commonStyles } = useTheme()

  return (
    <View style={{ width: size, height: size, alignItems: 'center', justifyContent: 'center' }} accessibilityElementsHidden>
      <Ionicons name="folder-outline" size={size} color={color ?? colors.textMuted} />
      <View
        pointerEvents="none"
        style={{
          position: 'absolute',
          width: size + 2,
          height: Math.max(1.5, size * .11),
          borderRadius: 99,
          backgroundColor: color ?? colors.textMuted,
          transform: [{ rotate: '-45deg' }],
        }}
      />
    </View>
  )
}
