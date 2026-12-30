import { render, screen, fireEvent, waitFor, cleanup } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import WorkspacePanel from './WorkspacePanel'
import { setTestLocale } from '../../i18n'
import { useAppStore } from '../../stores/appStore'
vi.mock('../../lib/ipc', () => ({ prepareFilePreview: vi.fn(async (path: string) => ({ path, name: 'note.txt', kind: 'text', content: 'Aperçu conservé', size: 20 })), openPreviewResource: vi.fn(), revealInFileManager: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => path }))
beforeEach(() => setTestLocale('fr'))
afterEach(() => { cleanup(); setTestLocale(null) })
const resource = { id: 'note', name: 'note.txt', pathOrUrl: '/tmp/note.txt', ioType: 'output' }
it('retrouve et déduplique les fichiers historiques sans tâche récente', async () => {
  render(<WorkspacePanel detail={null} live={[]} running={false} resources={[resource, { ...resource, id: 'same' }]} sectionRequest={{ id: 1, tab: 'files' }} onClose={vi.fn()} />)
  expect(screen.getAllByRole('button', { name: /note.txt.*tmp/ })).toHaveLength(1)
  fireEvent.click(screen.getByRole('button', { name: /note.txt.*tmp/ }))
  await waitFor(() => expect(screen.getByRole('tab', { name: /note.txt/ })).toBeVisible())
  expect(screen.getByRole('tab', { name: /Fichiers/ })).toBeVisible()
})
it('conserve les onglets d’aperçu au passage fichiers-activité', async () => {
  const props = { detail: null, live: [], running: false, onClose: vi.fn(), resources: [resource] }
  const view = render(<WorkspacePanel {...props} request={{ id: 'preview-1', target: resource.pathOrUrl }} />)
  await waitFor(() => expect(screen.getByRole('tab', { name: /note.txt/ })).toHaveAttribute('aria-selected', 'true'))
  view.rerender(<WorkspacePanel {...props} request={{ id: 'preview-1', target: resource.pathOrUrl }} sectionRequest={{ id: 2, tab: 'activity' }} />)
  expect(screen.getByRole('tab', { name: /Activité/ })).toHaveAttribute('aria-selected', 'true')
  fireEvent.click(screen.getByRole('tab', { name: /note.txt/ }))
  expect(screen.getByRole('tab', { name: /note.txt/ })).toHaveAttribute('aria-selected', 'true')
})
it('affiche l’activité historique quand aucun événement de tâche n’est disponible', () => {
  render(<WorkspacePanel detail={null} live={[]} historyActivities={[{ eventType: 'tool_result', title: 'Lecture historique', payload: {} }]} running={false} onClose={vi.fn()} />)
  expect(screen.getByText('Lecture historique')).toBeVisible()
})
it('limite le redimensionnement pour préserver la largeur de lecture', async () => {
  const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({ width: 1200 } as DOMRect)
  render(<WorkspacePanel detail={null} live={[]} running={false} onClose={vi.fn()} />)
  fireEvent.keyDown(screen.getByRole('separator'), { key: 'End' })
  expect(screen.getByRole('separator')).toHaveAttribute('aria-valuenow', '640')
  await waitFor(() => expect(useAppStore.getState().inspectorWidth).toBe(640))
  rect.mockRestore()
})
