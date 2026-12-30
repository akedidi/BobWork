import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { listen } from '@tauri-apps/api/event'
import WatchersView, { WatcherEditor } from './WatchersView'
import { AppDialogProvider } from '../components/AppDialog'
import { newWatcherInput, type Watcher } from '../lib/watchers'
import { setTestLocale } from '../i18n'

const ipc = vi.hoisted(() => ({
  getProjects: vi.fn(), getWatchers: vi.fn(), getWatcherStatus: vi.fn(), getWatcherRuns: vi.fn(),
  createWatcher: vi.fn(), updateWatcher: vi.fn(), duplicateWatcher: vi.fn(),
  setWatcherState: vi.fn(), testWatcher: vi.fn(), deleteWatcher: vi.fn(),
}))
vi.mock('../lib/ipc', () => ipc)
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(vi.fn()) }))

const watcher = (): Watcher => ({
  ...newWatcherInput(), id: 'wake-rule', name: 'Reprise', prompt: 'Résume mes tâches.',
  state: 'active', createdAt: '2026-11-02T12:00:00Z', updatedAt: '2026-11-02T12:00:00Z',
})
function renderPage() {
  return render(<MemoryRouter><AppDialogProvider><Routes>
    <Route path="/" element={<WatchersView />} />
    <Route path="/chat/:id" element={<p>Conversation du watcher</p>} />
  </Routes></AppDialogProvider></MemoryRouter>)
}

describe('Watchers', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.mocked(listen).mockResolvedValue(vi.fn())
    setTestLocale('fr')
    ipc.getProjects.mockResolvedValue([])
    ipc.getWatchers.mockResolvedValue([watcher()])
    ipc.getWatcherStatus.mockResolvedValue({ available: true, keepsRunningWhenWindowClosed: true })
    ipc.getWatcherRuns.mockResolvedValue([])
    ipc.createWatcher.mockResolvedValue(watcher())
    ipc.updateWatcher.mockResolvedValue(watcher())
    ipc.setWatcherState.mockResolvedValue(watcher())
    ipc.duplicateWatcher.mockResolvedValue({ ...watcher(), state: 'paused' })
    ipc.testWatcher.mockResolvedValue('test-run')
  })

  it('creates a persistent wake action with explicit mode and permissions', async () => {
    const user = userEvent.setup(); const saved = vi.fn()
    render(<WatcherEditor onClose={vi.fn()} onSaved={saved} />)
    await user.type(screen.getByLabelText('Nom'), 'reprise-travail')
    await user.type(screen.getByLabelText('Prompt de l’action'), 'Résume les tâches ouvertes.')
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }))
    await waitFor(() => expect(saved).toHaveBeenCalledOnce())
    expect(ipc.createWatcher).toHaveBeenCalledWith(expect.objectContaining({
      name: 'reprise-travail', prompt: 'Résume les tâches ouvertes.', triggerKind: 'system.wake',
      mode: 'ask', minSleepSeconds: 0, cooldownSeconds: 0, once: false,
      taskApproval: { autoApprovalEnabled: true, allowedPermissions: ['read', 'skill'] },
    }))
  })

  it('edits a persisted watcher without sending id/state/timestamps as input', async () => {
    const user = userEvent.setup()
    render(<WatcherEditor watcher={watcher()} onClose={vi.fn()} onSaved={vi.fn()} />)
    await user.clear(screen.getByLabelText('Prompt de l’action'))
    await user.type(screen.getByLabelText('Prompt de l’action'), 'Nouvelle action.')
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }))
    await waitFor(() => expect(ipc.updateWatcher).toHaveBeenCalledOnce())
    const [id, input] = ipc.updateWatcher.mock.calls[0]
    expect(id).toBe('wake-rule'); expect(input.prompt).toBe('Nouvelle action.')
    for (const field of ['id', 'state', 'createdAt', 'updatedAt']) expect(input).not.toHaveProperty(field)
  })

  it('preserves the form and reports a failed save', async () => {
    const user = userEvent.setup(); const saved = vi.fn()
    ipc.updateWatcher.mockRejectedValue(new Error('Sauvegarde impossible'))
    render(<WatcherEditor watcher={watcher()} onClose={vi.fn()} onSaved={saved} />)
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Sauvegarde impossible')
    expect(screen.getByLabelText('Prompt de l’action')).toHaveValue('Résume mes tâches.')
    expect(saved).not.toHaveBeenCalled()
  })

  it('can pause and duplicate without launching the prompt', async () => {
    const user = userEvent.setup(); renderPage()
    await user.click(await screen.findByRole('switch', { name: 'Activer le watcher Reprise' }))
    await waitFor(() => expect(ipc.setWatcherState).toHaveBeenCalledWith('wake-rule', 'paused'))
    await user.click(screen.getByRole('button', { name: 'Dupliquer' }))
    await waitFor(() => expect(ipc.duplicateWatcher).toHaveBeenCalledWith('wake-rule', 'Reprise (copie)'))
    expect(ipc.testWatcher).not.toHaveBeenCalled()
  })

  it('executes a confirmed test and exposes the resulting conversation in history', async () => {
    const user = userEvent.setup()
    ipc.getWatcherRuns.mockResolvedValue([{
      id: 'run', watcherId: 'wake-rule', eventId: 'event', state: 'completed', isTest: true,
      conversationId: 'watcher-run', createdAt: '2026-11-02T12:00:00Z',
    }])
    renderPage()
    await user.click(await screen.findByRole('button', { name: 'Tester l’action' }))
    expect(ipc.testWatcher).not.toHaveBeenCalled()
    const confirmation = screen.getByRole('alertdialog')
    expect(confirmation).toHaveTextContent('Ce test exécute l’action')
    await user.click(within(confirmation).getByRole('button', { name: 'Tester l’action' }))
    await waitFor(() => expect(ipc.testWatcher).toHaveBeenCalledWith('wake-rule'))
    expect(await screen.findByText('Terminée')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Ouvrir la conversation' }))
    expect(await screen.findByText('Conversation du watcher')).toBeInTheDocument()
  })

  it('does not delete when the user cancels the confirmation', async () => {
    const user = userEvent.setup(); renderPage()
    await user.click(await screen.findByRole('button', { name: 'Supprimer' }))
    await user.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Annuler' }))
    expect(ipc.deleteWatcher).not.toHaveBeenCalled()
  })
})
