export interface ChatRow { id: string; projectId?: string; title: string; updatedAt: string; pinned?: boolean; archived?: boolean; running?: boolean; draft?: boolean; preview?: string }
export type ChatGroup = 'pinned' | 'today' | 'yesterday' | 'previous'

export function groupConversations(rows: ChatRow[], search: string, archived: boolean, now = new Date()): Array<{ key: ChatGroup; rows: ChatRow[] }> {
  const day = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime()
  const query = search.trim().toLocaleLowerCase()
  const groups: Record<ChatGroup, ChatRow[]> = { pinned: [], today: [], yesterday: [], previous: [] }
  for (const row of [...rows].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))) {
    if (Boolean(row.archived) !== archived || (query && !`${row.title} ${row.preview ?? ''}`.toLocaleLowerCase().includes(query))) continue
    const time = Date.parse(row.updatedAt)
    groups[row.pinned ? 'pinned' : time >= day ? 'today' : time >= yesterday ? 'yesterday' : 'previous'].push(row)
  }
  return (Object.keys(groups) as ChatGroup[]).flatMap(key => groups[key].length ? [{ key, rows: groups[key] }] : [])
}
