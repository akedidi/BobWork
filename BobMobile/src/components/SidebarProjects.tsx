import { Ionicons } from '@expo/vector-icons'
import React from 'react'
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from 'react-native'
import { translate, type Language } from '../i18n'
import { projectCopy } from '../mobileAgent/projectCopy'
import { useTheme, useThemedStyles, type ThemeColors } from '../theme'
import type { ChatRow } from '../ui/conversationGroups'
import { proCopy } from '../ui/proCopy'
import type { SidebarProject } from '../ui/sidebarProjects'

export interface SidebarProjectNavigation {
  projects: SidebarProject[]
  activeProjectId?: string
  disabled?: boolean
  createDisabled?: boolean
  onCreate: () => void
  onOpen: (id: string) => void
  onNewConversation: (id: string) => void
}

export function SidebarProjects({ language, navigation, activeId, onAll, onCreate, onOpen, onNew, onConversation, onConversationActions, expandedIds, onToggle }: {
  language: Language; navigation: SidebarProjectNavigation; activeId?: string | null; expandedIds: string[]; onToggle: (id: string) => void
  onAll: () => void; onCreate: () => void; onOpen: (id: string) => void; onNew: (id: string) => void
  onConversation: (id: string) => void; onConversationActions: (row: ChatRow) => void
}) {
  const { colors } = useTheme(), styles = useThemedStyles(themedStyles), copy = proCopy(language)
  return <View testID="sidebar-project-section">
    <View style={styles.heading}>
      <Pressable testID="sidebar-projects" accessibilityRole="button" accessibilityLabel={copy.projects} style={styles.headingLabel} onPress={onAll}><Ionicons name="folder-outline" color={colors.text} size={21} /><Text style={styles.title}>{copy.projects}</Text></Pressable>
      <Pressable testID="sidebar-project-create" accessibilityRole="button" accessibilityLabel={translate(language, 'newProject')} disabled={navigation.createDisabled} style={[styles.icon, navigation.createDisabled && styles.disabled]} onPress={onCreate}><Ionicons name="add" size={23} color={colors.text} /></Pressable>
    </View>
    {navigation.projects.map(project => {
      const open = expandedIds.includes(project.id)
      return <View key={project.id} testID={`sidebar-project-${project.id}`}>
        <View style={[styles.projectRow, navigation.activeProjectId === project.id && styles.active]}>
          <Pressable testID={`sidebar-project-toggle-${project.id}`} accessibilityRole="button" accessibilityLabel={project.name} accessibilityHint={translate(language, 'conversationsCount', { count: project.conversations.length })} accessibilityState={{ expanded: open }} style={styles.projectLabel} onPress={() => onToggle(project.id)}>
            <Ionicons name={open ? 'chevron-down' : 'chevron-forward'} size={14} color={colors.textMuted} /><Ionicons name="folder-outline" color={project.color} size={19} /><Text numberOfLines={1} style={styles.name}>{project.name}</Text>{project.conversations.length > 0 && <Text style={styles.count}>{project.conversations.length}</Text>}
          </Pressable>
          <Pressable testID={`sidebar-project-new-${project.id}`} accessibilityRole="button" accessibilityLabel={`${copy.newChat} · ${project.name}`} disabled={navigation.disabled} style={[styles.icon, navigation.disabled && styles.disabled]} onPress={() => onNew(project.id)}><Ionicons name="add" size={21} color={colors.text} /></Pressable>
        </View>
        {open && <View style={styles.children}>
          {project.conversations.map(row => <Pressable key={row.id} testID={`sidebar-project-conversation-${project.id}-${row.id}`} accessibilityRole="button" accessibilityLabel={row.title || copy.newChat} accessibilityState={{ selected: activeId === row.id }} accessibilityHint={row.draft ? copy.draft : undefined} style={[styles.conversation, activeId === row.id && styles.active]} onPress={() => onConversation(row.id)} onLongPress={() => onConversationActions(row)}><Ionicons name="chatbubble-outline" size={15} color={colors.textMuted} /><Text numberOfLines={1} style={styles.chatTitle}>{row.title || copy.newChat}</Text>{row.draft && <Text testID={`sidebar-project-draft-${row.id}`} style={styles.draft}>{copy.draft}</Text>}{row.running ? <ActivityIndicator size="small" color={colors.textMuted} /> : row.pinned ? <Ionicons name="pin" size={12} color={colors.textMuted} /> : null}</Pressable>)}
          {!project.conversations.length && <Text style={styles.empty}>{projectCopy(language).empty}</Text>}
          <Pressable testID={`sidebar-project-open-${project.id}`} accessibilityRole="button" accessibilityLabel={`${translate(language, 'openProject')} · ${project.name}`} style={styles.conversation} onPress={() => onOpen(project.id)}><Ionicons name="ellipsis-horizontal" size={17} color={colors.textMuted} /><Text style={styles.details}>{translate(language, 'openProject')}</Text></Pressable>
        </View>}
      </View>
    })}
  </View>
}

const themedStyles = (colors: ThemeColors) => StyleSheet.create({
  heading: { flexDirection: 'row', alignItems: 'center', minHeight: 48 }, headingLabel: { flex: 1, minHeight: 48, flexDirection: 'row', alignItems: 'center', gap: 13, paddingLeft: 14 }, title: { color: colors.text, fontSize: 15, fontWeight: '600' }, icon: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }, projectRow: { flexDirection: 'row', alignItems: 'center', borderRadius: 10 }, projectLabel: { flex: 1, minWidth: 0, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 7, paddingLeft: 12 }, name: { color: colors.text, fontSize: 14, flex: 1 }, count: { color: colors.textMuted, fontSize: 11 }, active: { backgroundColor: colors.surfaceRaised }, children: { marginLeft: 28, paddingLeft: 6, borderLeftWidth: 1, borderColor: colors.border, marginBottom: 5 }, conversation: { minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 7, paddingHorizontal: 8, paddingVertical: 9, borderRadius: 9 }, chatTitle: { color: colors.text, fontSize: 13, flex: 1 }, draft: { color: colors.accent, fontSize: 10 }, empty: { color: colors.textMuted, fontSize: 12, lineHeight: 18, padding: 8 }, details: { color: colors.textMuted, fontSize: 12 }, disabled: { opacity: .4 },
})
