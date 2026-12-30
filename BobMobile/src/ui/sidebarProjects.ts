import type { ChatRow } from './conversationGroups.ts'

export interface SidebarProject { id: string; name: string; color: string; conversations: ChatRow[] }

export function sidebarProjectGroups(projects: ReadonlyArray<Pick<SidebarProject, 'id' | 'name' | 'color'>>, rows: readonly ChatRow[]): SidebarProject[] {
  return projects.map(project => ({ ...project, conversations: rows.filter(row => row.projectId === project.id && !row.archived).sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned) || b.updatedAt.localeCompare(a.updatedAt)) }))
}

/** Keep search and the archive global; ordinary recents omit chats already listed under a known project. */
export function sidebarHistoryRows(rows: ChatRow[], projects: readonly Pick<SidebarProject, 'id'>[], query: string, archived: boolean): ChatRow[] {
  if (query.trim() || archived) return rows
  const ids = new Set(projects.map(project => project.id))
  return rows.filter(row => !row.projectId || !ids.has(row.projectId))
}
