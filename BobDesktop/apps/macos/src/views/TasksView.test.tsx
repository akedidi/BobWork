import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useNavigate, useLocation } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import TasksView from './TasksView'
import { useAppStore } from '../stores/appStore'

const mocks = vi.hoisted(() => ({
  getTasks: vi.fn(),
  getTaskDetail: vi.fn(),
  updateTaskPinned: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}))

vi.mock('../lib/ipc', () => ({
  getTasks: mocks.getTasks,
  getTaskDetail: mocks.getTaskDetail,
  updateTaskPinned: mocks.updateTaskPinned,
  cancelTask: vi.fn().mockResolvedValue(undefined),
}))

const task = {
  id: 'task-1',
  objective: 'Préparer le rapport client',
  permissionPolicy: 'always_ask' as const,
  progress: 100,
  errors: [],
  resumable: false,
  pinned: false,
  state: 'completed' as const,
  createdAt: '2026-08-09T00:00:00Z',
  updatedAt: '2026-08-09T00:00:00Z',
}

describe('TasksView pinning', () => {
  beforeEach(() => {
    useAppStore.setState({ settings: null })
    mocks.getTasks.mockReset().mockResolvedValue([task])
    mocks.getTaskDetail.mockReset().mockResolvedValue(null)
    mocks.updateTaskPinned.mockReset().mockResolvedValue(undefined)
  })

  it('shows a pin action on every task and persists it', async () => {
    render(<MemoryRouter><TasksView /></MemoryRouter>)

    const pin = await screen.findByRole('button', { name: 'Épingler la tâche' })
    fireEvent.click(pin)

    await waitFor(() => expect(mocks.updateTaskPinned).toHaveBeenCalledWith('task-1', true))
  })

  it('resumes interrupted Agno work with its task state and original restrictive mode without a Shell checkpoint', async () => {
    useAppStore.setState({ settings: { agentProvider: 'ica' } as never })
    const interrupted = { ...task, state: 'failed', mode: 'plan', conversationId: 'conv-1', errors: [{ code: 'desktop-interrupted' }] }
    mocks.getTasks.mockResolvedValue([interrupted])
    mocks.getTaskDetail.mockResolvedValue({ task: interrupted, runs: [], inputs: [], outputs: [], events: [] })
    function Target() { const location = useLocation(); return <output aria-label="Reprise">{JSON.stringify(location.state)}</output> }
    render(<MemoryRouter initialEntries={[{ pathname: '/tasks', state: { taskId: task.id } }]}><Routes><Route path="/tasks" element={<TasksView />} /><Route path="/chat/:id" element={<Target />} /></Routes></MemoryRouter>)
    const resume = await screen.findByRole('button', { name: 'Reprendre le travail' })
    expect(screen.getAllByText('Interrompu au redémarrage')).toHaveLength(2)
    fireEvent.click(resume)
    expect(JSON.parse((await screen.findByLabelText('Reprise')).textContent ?? '{}')).toMatchObject({ resumeTaskId: task.id, mode: 'plan' })
  })

  it('provides a dedicated pinned filter', async () => {
    mocks.getTasks.mockResolvedValue([{ ...task, pinned: true }])
    render(<MemoryRouter><TasksView /></MemoryRouter>)

    await screen.findByText('Préparer le rapport client')
    fireEvent.click(screen.getByRole('button', { name: /Épinglées/ }))
    expect(screen.getByText('Préparer le rapport client')).toBeVisible()
  })

  it('makes the difference between all tasks and history explicit', async () => {
    mocks.getTasks.mockResolvedValue([
      task,
      { ...task, id: 'task-2', objective: 'Tâche en cours', state: 'running' },
    ])
    render(<MemoryRouter><TasksView /></MemoryRouter>)

    expect(await screen.findByRole('button', { name: 'Toutes 2' })).toBeVisible()
    const history = screen.getByRole('button', { name: 'Historique 1' })
    fireEvent.click(history)
    expect(screen.getByText('Préparer le rapport client')).toBeVisible()
    expect(screen.queryByText('Tâche en cours')).not.toBeInTheDocument()
  })

  it('updates the open detail when navigation targets another task', async () => {
    const second = { ...task, id: 'task-2', objective: 'Préparer le second rapport' }
    mocks.getTasks.mockResolvedValue([task, second])
    mocks.getTaskDetail.mockImplementation(async (id: string) => ({
      task: id === second.id ? second : task,
      runs: [], inputs: [], outputs: [], events: [],
    }))

    function Harness() {
      const navigate = useNavigate()
      return <><button onClick={() => navigate('/tasks', { state: { taskId: second.id } })}>Ouvrir seconde</button><TasksView /></>
    }

    render(<MemoryRouter initialEntries={[{ pathname: '/tasks', state: { taskId: task.id } }]}><Routes><Route path="/tasks" element={<Harness />} /></Routes></MemoryRouter>)
    await waitFor(() => expect(mocks.getTaskDetail).toHaveBeenCalledWith(task.id))
    fireEvent.click(screen.getByRole('button', { name: 'Ouvrir seconde' }))
    await waitFor(() => expect(mocks.getTaskDetail).toHaveBeenCalledWith(second.id))
  })

  it('renders a task result as GFM Markdown instead of escaped plain text', async () => {
    const markdownTask = {
      ...task,
      summary: 'Fichier écrit : `bell_results_3d.html`\n\n## Rendu 3D\n\n| Élément | Description |\n| --- | --- |\n| **Barres** | Animation fluide |',
    }
    mocks.getTasks.mockResolvedValue([markdownTask])
    mocks.getTaskDetail.mockResolvedValue({ task: markdownTask, runs: [], inputs: [], outputs: [], events: [] })
    render(<MemoryRouter><TasksView /></MemoryRouter>)

    fireEvent.click(await screen.findByText('Préparer le rapport client'))
    expect(await screen.findByRole('heading', { name: 'Rendu 3D' })).toBeVisible()
    expect(screen.getByRole('table')).toBeVisible()
    expect(screen.getByText('bell_results_3d.html')).toHaveProperty('tagName', 'CODE')
  })
})
