import React, { useEffect, useState } from 'react'
import { ActivityIndicator, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native'
import { AppModal } from './AppModal'
import { modeLabel } from '../labels'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import type { ModeOption, Project, ProjectMutationInput } from '../types'

type Translate = (key: any, params?: Record<string, string | number>) => string

const PROJECT_COLORS = ['#6366f1', '#0891b2', '#059669', '#d97706', '#dc2626', '#7c3aed', '#db2777']

interface Props {
  visible: boolean
  project?: Project | null
  modes: ModeOption[]
  busy: boolean
  t: Translate
  onClose: () => void
  onSubmit: (input: ProjectMutationInput) => void
}

export function ProjectEditorModal({ visible, project, modes, busy, t, onClose, onSubmit }: Props) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [objective, setObjective] = useState('')
  const [color, setColor] = useState('')
  const [customInstructions, setCustomInstructions] = useState('')
  const [language, setLanguage] = useState('auto')
  const [defaultMode, setDefaultMode] = useState('agent')
  const [memoryEnabled, setMemoryEnabled] = useState(true)

  useEffect(() => {
    if (!visible) return
    setName(project?.name ?? '')
    setDescription(project?.description ?? '')
    setObjective(project?.objective ?? '')
    setColor(project?.color ?? '')
    setCustomInstructions(project?.customInstructions ?? '')
    setLanguage(project?.language || 'auto')
    setDefaultMode(project?.defaultMode ?? 'agent')
    setMemoryEnabled(project?.memoryEnabled ?? true)
  }, [project, visible])

  const submit = () => onSubmit({
    name: name.trim(),
    description: description.trim(),
    objective: objective.trim(),
    color: color || undefined,
    customInstructions: customInstructions.trim(),
    language,
    defaultMode,
    memoryEnabled,
  })

  const palette = color && !PROJECT_COLORS.includes(color) ? [color, ...PROJECT_COLORS] : PROJECT_COLORS

  return <AppModal visible={visible} title={project ? t('editProject') : t('newProject')} onClose={onClose}>
    <ScrollView keyboardShouldPersistTaps="handled" showsVerticalScrollIndicator={false}>
      <Text style={commonStyles.label}>{t('projectName')}</Text>
      <TextInput style={commonStyles.input} value={name} onChangeText={setName} placeholder={t('projectNamePlaceholder')} placeholderTextColor={colors.textMuted} />
      <Text style={styles.labelGap}>{t('projectColor')}</Text>
      <View style={styles.colors}>
        {palette.map(item => (
          <Pressable
            key={item}
            accessibilityLabel={item}
            accessibilityState={{ selected: color === item }}
            onPress={() => setColor(item)}
            style={[styles.swatch, { backgroundColor: item }, color === item && styles.swatchSelected]}
          />
        ))}
      </View>
      <Text style={styles.labelGap}>{t('description')}</Text>
      <TextInput style={[commonStyles.input, styles.multiline]} value={description} onChangeText={setDescription} placeholder={t('descriptionPlaceholder')} placeholderTextColor={colors.textMuted} multiline />
      <Text style={styles.labelGap}>{t('objective')}</Text>
      <TextInput style={[commonStyles.input, styles.multiline]} value={objective} onChangeText={setObjective} placeholder={t('objectivePlaceholder')} placeholderTextColor={colors.textMuted} multiline />
      <Text style={styles.labelGap}>{t('customInstructions')}</Text>
      <TextInput style={[commonStyles.input, styles.multiline]} value={customInstructions} onChangeText={setCustomInstructions} placeholder={t('customInstructionsPlaceholder')} placeholderTextColor={colors.textMuted} multiline />

      <Text style={styles.section}>{t('projectLanguage')}</Text>
      <View style={styles.tags}>
        <Choice label={t('automatic')} selected={language === 'auto'} onPress={() => setLanguage('auto')} />
        <Choice label={t('french')} selected={language === 'fr'} onPress={() => setLanguage('fr')} />
        <Choice label={t('english')} selected={language === 'en'} onPress={() => setLanguage('en')} />
        <Choice label={t('spanish')} selected={language === 'es'} onPress={() => setLanguage('es')} />
      </View>

      <Text style={styles.section}>{t('defaultMode')}</Text>
      <View style={styles.tags}>{modes.map(item => <Choice key={item.id} label={modeLabel(item.id, t)} selected={defaultMode === item.id} onPress={() => setDefaultMode(item.id)} />)}</View>
      <Text style={styles.section}>{t('memory')}</Text>
      <View style={styles.tags}><Choice label={t('memoryOn')} selected={memoryEnabled} onPress={() => setMemoryEnabled(true)} /><Choice label={t('memoryOff')} selected={!memoryEnabled} onPress={() => setMemoryEnabled(false)} /></View>

      <Pressable style={[commonStyles.primaryButton, styles.submit, (!name.trim() || busy) && styles.disabled]} disabled={!name.trim() || busy} onPress={submit}>{busy ? <ActivityIndicator color={colors.white} /> : <Text style={commonStyles.primaryButtonText}>{project ? t('saveChanges') : t('create')}</Text>}</Pressable>
    </ScrollView>
  </AppModal>
}

function Choice({ label, selected, onPress }: { label: string; selected: boolean; onPress: () => void }) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)

  return <Pressable style={[styles.tag, selected && styles.tagSelected]} onPress={onPress}><Text style={[styles.tagText, selected && styles.tagTextSelected]} numberOfLines={2}>{label}</Text></Pressable>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  labelGap: { color: colors.textMuted, fontSize: 12, fontWeight: '700', marginBottom: 7, marginTop: 15 },
  multiline: { minHeight: 76, paddingTop: 12, textAlignVertical: 'top' },
  section: { color: colors.text, fontSize: 14, fontWeight: '800', marginTop: 20, marginBottom: 8 },
  colors: { flexDirection: 'row', flexWrap: 'wrap', gap: 10, marginTop: 4 },
  swatch: { width: 28, height: 28, borderRadius: 14, borderWidth: 2, borderColor: 'transparent' },
  swatchSelected: { borderColor: colors.text },
  tags: { flexDirection: 'row', flexWrap: 'wrap', gap: 7 },
  tag: { maxWidth: '100%', minWidth: 0, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 11, paddingVertical: 8, borderRadius: 16, borderWidth: 1, borderColor: colors.border },
  tagSelected: { borderColor: colors.accent, backgroundColor: colors.accentSoft },
  tagText: { flexShrink: 1, color: colors.textMuted, fontSize: 12, textAlign: 'center' },
  tagTextSelected: { color: colors.text, fontWeight: '700' },
  submit: { marginTop: 24, marginBottom: 10 },
  disabled: { opacity: .5 },
})
