import { Ionicons } from '@expo/vector-icons'
import React, { useState } from 'react'
import { ActivityIndicator, Alert, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native'
import { AppModal } from '../components/AppModal'
import { modeLabel } from '../labels'
import { translate, formatDate, type Language } from '../i18n'
import { qualityCopy } from '../mobileAgent/qualityCopy'
import { projectCopy } from '../mobileAgent/projectCopy'
import { projectColors, type MobileProjectInput } from '../mobileAgent/projects'
import type { MobileConversation, MobileProject } from '../mobileAgent/types'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import { proCopy } from '../ui/proCopy'

interface Props {
  language: Language
  projects: MobileProject[]
  conversations: MobileConversation[]
  selectedId?: string
  busy: boolean
  onOpen: (id: string) => void
  onBack: () => void
  onConversation: (id: string) => void
  onNewConversation: (project: MobileProject) => void
  onSave: (input: MobileProjectInput, previous?: MobileProject) => Promise<MobileProject>
  onDelete: (id: string) => Promise<void>
}

export function MobileProjectsScreen(props: Props) {
  const { colors, commonStyles } = useTheme()
  const styles = useThemedStyles(themedStyles)
  const t = (key: Parameters<typeof translate>[1]) => translate(props.language, key)
  const copy = proCopy(props.language), local = projectCopy(props.language)
  const project = props.projects.find(p => p.id === props.selectedId)
  const [editor, setEditor] = useState<{ project?: MobileProject } | null>(null)
  const [saving, setSaving] = useState(false)
  const [archived, setArchived] = useState(false)
  const conversations = props.conversations.filter(c => c.projectId === project?.id && Boolean(c.archived) === archived).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
  const remove = () => {
    if (!project || props.busy || saving) return
    Alert.alert(t('deleteProject'), local.removeConfirm, [
      { text: t('cancel'), style: 'cancel' },
      { text: t('delete'), style: 'destructive', onPress: () => {
        setSaving(true)
        void props.onDelete(project.id).then(props.onBack).catch(() => Alert.alert(t('error'), t('projectDeleteFailed'))).finally(() => setSaving(false))
      } },
    ])
  }
  return <View testID="mobile-projects" style={styles.flex}>
    <View style={styles.heading}>
      <Pressable testID="projects-back" accessibilityRole="button" accessibilityLabel={project ? local.back : copy.close} onPress={props.onBack} style={styles.icon}><Ionicons name="chevron-back" size={24} color={colors.text} /></Pressable>
      <Text style={styles.title} numberOfLines={2}>{project?.name ?? t('projects')}</Text>
      <Pressable testID={project ? 'project-edit' : 'project-create'} accessibilityRole="button" accessibilityLabel={t(project ? 'editProject' : 'newProject')} disabled={props.busy || saving} style={[styles.icon, (props.busy || saving) && styles.disabled]} onPress={() => setEditor(project ? { project } : {})}><Ionicons name={project ? 'ellipsis-horizontal' : 'add'} size={25} color={colors.text} /></Pressable>
    </View>
    <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled">
      {props.busy && <Text style={styles.muted}>{local.busy}</Text>}
      {project ? <>
        <View style={[styles.folder, { backgroundColor: project.color }]}><Ionicons name="folder-outline" size={30} color={colors.white} /></View>
        {project.description ? <Text style={styles.description}>{project.description}</Text> : null}
        {!!project.instructions && <Pressable testID="project-instructions" accessibilityRole="button" onPress={() => !props.busy && setEditor({ project })}><Text numberOfLines={3} style={styles.muted}>{project.instructions}</Text></Pressable>}
        <Pressable testID="project-new-conversation" accessibilityRole="button" style={[commonStyles.primaryButton, styles.start]} disabled={saving} onPress={() => props.onNewConversation(project)}><Ionicons name="create-outline" color={colors.buttonText} size={20} /><Text style={commonStyles.primaryButtonText}>{t('startProjectConversation')}</Text></Pressable>
        <View style={styles.row}><Text style={styles.section}>{archived ? copy.archived : t('conversations')}</Text><Pressable testID="project-archive-filter" accessibilityRole="button" accessibilityLabel={archived ? copy.recent : copy.archived} style={styles.icon} onPress={() => setArchived(value => !value)}><Ionicons name={archived ? 'chatbubbles-outline' : 'archive-outline'} size={20} color={colors.textMuted} /></Pressable></View>
        {!conversations.length && <Text style={styles.muted}>{local.empty}</Text>}
        {conversations.map(c => <Pressable testID={`project-conversation-${c.id}`} accessibilityRole="button" key={c.id} style={styles.card} onPress={() => props.onConversation(c.id)}><Ionicons name="chatbubble-outline" size={20} color={colors.textMuted} /><View style={styles.flex}><Text style={styles.name} numberOfLines={2}>{c.title || copy.newChat}</Text><Text style={styles.muted}>{c.messages.length ? formatDate(c.updatedAt, props.language) : copy.draft}</Text></View>{c.state === 'running' ? <ActivityIndicator color={colors.textMuted} /> : <Ionicons name="chevron-forward" size={17} color={colors.textMuted} />}</Pressable>)}
        <Pressable testID="project-delete" accessibilityRole="button" disabled={props.busy || saving} style={[styles.remove, (props.busy || saving) && styles.disabled]} onPress={remove}><Ionicons name="trash-outline" color={colors.danger} size={18} /><Text style={{ color: colors.danger }}>{t('deleteProject')}</Text></Pressable>
      </> : <>
        <Text style={styles.description}>{local.intro}</Text>
        {!props.projects.length && <View style={styles.empty}><Ionicons name="folder-open-outline" size={45} color={colors.textMuted} /><Text style={styles.section}>{t('noProjects')}</Text><Pressable testID="project-create-empty" accessibilityRole="button" disabled={props.busy} style={commonStyles.primaryButton} onPress={() => setEditor({})}><Text style={commonStyles.primaryButtonText}>{t('newProject')}</Text></Pressable></View>}
        {props.projects.map(p => <Pressable testID={`project-${p.id}`} key={p.id} accessibilityRole="button" style={styles.card} onPress={() => { setArchived(false); props.onOpen(p.id) }}><View style={[styles.smallFolder, { backgroundColor: p.color }]}><Ionicons name="folder-outline" size={22} color={colors.white} /></View><View style={styles.flex}><Text style={styles.name} numberOfLines={1}>{p.name}</Text><Text style={styles.muted}>{translate(props.language, 'conversationsCount', { count: props.conversations.filter(c => c.projectId === p.id && !c.archived).length })}</Text></View><Ionicons name="chevron-forward" size={18} color={colors.textMuted} /></Pressable>)}
        <Text style={styles.local}>{local.local}</Text>
      </>}
    </ScrollView>
    {editor && <MobileProjectForm key={editor.project?.id ?? 'new'} language={props.language} project={editor.project} busy={saving || props.busy} onClose={() => { if (!saving) setEditor(null) }} onSave={async input => {
      setSaving(true)
      try { const saved = await props.onSave(input, editor.project); setEditor(null); props.onOpen(saved.id) }
      catch { Alert.alert(t('error'), t(editor.project ? 'projectUpdateFailed' : 'projectCreateFailed')) }
      finally { setSaving(false) }
    }} />}
  </View>
}

export function MobileProjectForm({ language, project, busy, onClose, onSave }: { language: Language; project?: MobileProject; busy: boolean; onClose: () => void; onSave: (input: MobileProjectInput) => Promise<void> }) {
  const { colors, commonStyles } = useTheme(), styles = useThemedStyles(themedStyles)
  const t = (key: Parameters<typeof translate>[1]) => translate(language, key)
  const [input, setInput] = useState<MobileProjectInput>(() => ({ name: project?.name ?? '', description: project?.description ?? '', instructions: project?.instructions ?? '', color: project?.color ?? projectColors[0]!, defaultMode: project?.defaultMode ?? 'agent', memory: { enabled: project?.memory?.enabled ?? false, text: project?.memory?.text ?? '' } }))
  return <AppModal visible title={t(project ? 'editProject' : 'newProject')} onClose={onClose}>
    <ScrollView testID="project-form" keyboardShouldPersistTaps="handled">
      {(['name', 'description', 'instructions'] as const).map(key => <View key={key} style={styles.field}><Text style={commonStyles.label}>{t(key === 'name' ? 'projectName' : key === 'instructions' ? 'customInstructions' : 'description')}</Text><TextInput testID={`project-field-${key}`} accessibilityLabel={t(key === 'name' ? 'projectName' : key === 'instructions' ? 'customInstructions' : 'description')} value={input[key]} onChangeText={value => setInput(current => ({ ...current, [key]: value }))} editable={!busy} maxLength={key === 'name' ? 100 : key === 'description' ? 2000 : 12000} multiline={key !== 'name'} style={[commonStyles.input, key !== 'name' && styles.multiline]} placeholderTextColor={colors.textMuted} /></View>)}
      <Text style={styles.muted}>{projectCopy(language).instructions}</Text>
      <View testID="project-memory" style={{ gap: 10, marginTop: 18, padding: 12, borderWidth: 1, borderColor: colors.border, borderRadius: 14 }}>
        <Text style={styles.name}>{qualityCopy(language).memory}</Text>
        <Pressable testID="project-memory-toggle" accessibilityRole="switch" accessibilityState={{ checked: input.memory?.enabled, disabled: busy }} disabled={busy} onPress={() => setInput(current => ({ ...current, memory: { enabled: !current.memory?.enabled, text: current.memory?.text ?? '' } }))} style={{ minHeight: 48, flexDirection: 'row', gap: 10, alignItems: 'center' }}><Ionicons name={input.memory?.enabled ? 'checkbox' : 'square-outline'} size={23} color={colors.accent} /><Text style={[styles.name, { flex: 1 }]}>{qualityCopy(language).memoryEnable}</Text></Pressable>
        <Text style={styles.muted}>{qualityCopy(language).memoryHint}</Text>
        <TextInput testID="project-memory-text" accessibilityLabel={qualityCopy(language).memory} multiline maxLength={6000} value={input.memory?.text ?? ''} onChangeText={text => setInput(current => ({ ...current, memory: { enabled: current.memory?.enabled ?? false, text } }))} editable={!busy} style={[commonStyles.input, styles.multiline]} placeholder={qualityCopy(language).memoryPlaceholder} placeholderTextColor={colors.textMuted} />
        <Pressable testID="project-memory-clear" accessibilityRole="button" disabled={busy || !input.memory?.text} style={{ minHeight: 44, justifyContent: 'center' }} onPress={() => setInput(current => ({ ...current, memory: { enabled: false, text: '' } }))}><Text style={{ color: colors.danger }}>{qualityCopy(language).memoryClear}</Text></Pressable>
      </View>
      <Text style={[commonStyles.label, styles.field]}>{t('projectColor')}</Text>
      <View style={styles.choices}>{projectColors.map(color => <Pressable key={color} accessibilityRole="radio" accessibilityLabel={color} accessibilityState={{ selected: color === input.color }} disabled={busy} style={[styles.swatch, { backgroundColor: color, borderColor: color === input.color ? colors.text : 'transparent' }]} onPress={() => setInput(current => ({ ...current, color }))} />)}</View>
      <Text style={[commonStyles.label, styles.field]}>{t('defaultMode')}</Text>
      <View style={styles.choices}>{(['agent', 'ask', 'plan'] as const).map(mode => <Pressable testID={`project-mode-${mode}`} key={mode} accessibilityRole="radio" accessibilityState={{ selected: mode === input.defaultMode }} disabled={busy} style={[styles.choice, mode === input.defaultMode && { borderColor: colors.accent }]} onPress={() => setInput(current => ({ ...current, defaultMode: mode }))}><Text style={styles.name}>{modeLabel(mode, t)}</Text></Pressable>)}</View>
      <Pressable testID="project-save" accessibilityRole="button" accessibilityLabel={t(project ? 'saveChanges' : 'create')} style={[commonStyles.primaryButton, styles.start, (!input.name.trim() || busy) && styles.disabled]} disabled={!input.name.trim() || busy} onPress={() => void onSave(input)}>{busy ? <ActivityIndicator color={colors.buttonText} /> : <Text style={commonStyles.primaryButtonText}>{t(project ? 'saveChanges' : 'create')}</Text>}</Pressable>
    </ScrollView>
  </AppModal>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  flex: { flex: 1, minWidth: 0 }, heading: { flexDirection: 'row', gap: 8, alignItems: 'center', paddingHorizontal: 12, minHeight: 60 }, icon: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }, title: { flex: 1, fontSize: 23, fontWeight: '700', color: colors.text }, content: { padding: 22, paddingBottom: 45, gap: 14 }, description: { color: colors.textMuted, fontSize: 15, lineHeight: 23 }, muted: { color: colors.textMuted, fontSize: 13, lineHeight: 20 }, card: { flexDirection: 'row', alignItems: 'center', padding: 16, borderRadius: 16, backgroundColor: colors.surface, gap: 12 }, name: { color: colors.text, fontSize: 15, fontWeight: '600' }, section: { flex: 1, color: colors.text, fontSize: 17, fontWeight: '600' }, row: { flexDirection: 'row', alignItems: 'center' }, folder: { width: 60, height: 60, borderRadius: 18, alignItems: 'center', justifyContent: 'center' }, smallFolder: { width: 42, height: 42, borderRadius: 13, alignItems: 'center', justifyContent: 'center' }, start: { marginTop: 12, marginBottom: 8, flexDirection: 'row', gap: 10 }, remove: { alignSelf: 'flex-start', paddingVertical: 18, flexDirection: 'row', gap: 8, marginTop: 24 }, disabled: { opacity: .45 }, local: { color: colors.textMuted, fontSize: 11, textAlign: 'center', marginTop: 20 }, empty: { alignItems: 'center', paddingVertical: 44, gap: 20 }, field: { marginTop: 14 }, multiline: { minHeight: 85, textAlignVertical: 'top' }, choices: { flexDirection: 'row', flexWrap: 'wrap', gap: 12, marginTop: 8 }, swatch: { width: 34, height: 34, borderRadius: 17, borderWidth: 2 }, choice: { borderColor: colors.border, borderWidth: 1, borderRadius: 16, padding: 12 },
})
