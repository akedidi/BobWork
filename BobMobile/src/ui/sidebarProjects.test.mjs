import test from 'node:test'
import assert from 'node:assert/strict'
import { sidebarProjectGroups, sidebarHistoryRows } from './sidebarProjects.ts'

const projects = [{ id: 'a', name: 'Alpha', color: '#5B6CF9' }, { id: 'b', name: 'Beta', color: '#12A88A' }, { id: 'empty', name: 'Empty', color: '#DA8A18' }]
const row = (id, projectId, extra = {}) => ({ id, projectId, title: id, updatedAt: '2026-12-22T12:00:00Z', ...extra })
const rows = [row('old', 'a', { updatedAt: '2026-12-20T12:00:00Z' }), row('draft', 'a', { draft: true }), row('pinned', 'a', { pinned: true, updatedAt: '2026-12-19T12:00:00Z' }), row('archived', 'a', { archived: true }), row('beta', 'b'), row('orphan', 'deleted'), row('outside')]

test('sidebar project lists keep drafts, pins and project boundaries without mutating history', () => {
  const original = structuredClone(rows)
  const groups = sidebarProjectGroups(projects, rows)
  assert.deepEqual(groups[0].conversations.map(row => row.id), ['pinned', 'draft', 'old'])
  assert.equal(groups[0].conversations[1].draft, true)
  assert.deepEqual(groups[1].conversations.map(row => row.id), ['beta'])
  assert.deepEqual(groups[2].conversations, [])
  assert.deepEqual(rows, original)
})

test('recents avoid project duplicates while global search, archive and orphaned chats remain accessible', () => {
  assert.deepEqual(sidebarHistoryRows(rows, projects, '', false).map(row => row.id), ['orphan', 'outside'])
  assert.strictEqual(sidebarHistoryRows(rows, projects, 'Alpha', false), rows)
  assert.strictEqual(sidebarHistoryRows(rows, projects, '', true), rows)
  assert.deepEqual(sidebarHistoryRows(rows, [], '', false), rows)
})
