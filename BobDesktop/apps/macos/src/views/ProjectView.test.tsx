import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppDialogProvider } from '../components/AppDialog'
import ProjectView, { fromProject, updateInput } from './ProjectView'

const mocks = vi.hoisted(() => ({
  createProject: vi.fn(),
  deleteProject: vi.fn(),
  getBobModes: vi.fn(),
  getConversations: vi.fn(),
  getMcpServers: vi.fn(),
  getPlugins: vi.fn(),
  getProject: vi.fn(),
  getProjects: vi.fn(),
  getSkills: vi.fn(),
  updateProject: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
}))

vi.mock('../lib/ipc', () => ({
  createProject: mocks.createProject,
  deleteProject: mocks.deleteProject,
  getBobModes: mocks.getBobModes,
  getConversations: mocks.getConversations,
  getMcpServers: mocks.getMcpServers,
  getPlugins: mocks.getPlugins,
  getProject: mocks.getProject,
  getProjects: mocks.getProjects,
  getSkills: mocks.getSkills,
  updateProject: mocks.updateProject,
}))

const project = {
  id: 'project-1',
  name: 'Projet Alpha',
  description: 'Contexte',
  objective: 'Livrer',
  color: '#dc2626',
  localPath: '/tmp/alpha',
  customInstructions: 'Répondre en français',
  language: 'en',
  memoryEnabled: false,
  allowedFiles: ['/tmp/docs'],
  allowedPlugins: ['plugin-local', 'skill:documentation'],
  allowedIntegrations: ['github'],
  defaultMode: 'plan',
  createdAt: '2026-08-09T00:00:00Z',
  updatedAt: '2026-08-09T00:00:00Z',
  archived: false,
}

function renderProject(id = 'project-1') {
  return render(
    <AppDialogProvider>
      <MemoryRouter initialEntries={[`/project/${id}`]}>
        <Routes>
          <Route path="/project/:id" element={<ProjectView />} />
        </Routes>
      </MemoryRouter>
    </AppDialogProvider>,
  )
}

describe('ProjectView', () => {
  beforeEach(() => {
    mocks.getBobModes.mockResolvedValue([
      { slug: 'agent', name: 'Agent', groups: [], builtin: true, source: 'bob' },
      { slug: 'plan', name: 'Plan', groups: [], builtin: true, source: 'bob' },
    ])
    mocks.getConversations.mockResolvedValue([])
    mocks.getPlugins.mockResolvedValue([{
      id: 'plugin-local', name: 'Local Plugin', version: '1.0.0',
      description: 'Plugin de test', scope: 'personal', category: 'executable',
      manifest: {}, installState: 'installed', validationState: 'valid',
      createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
    }])
    mocks.getSkills.mockResolvedValue([{
      slug: 'documentation', name: 'Documentation', description: '', content: '',
      sourcePath: '/tmp/documentation/SKILL.md', scope: 'global', enabled: true,
    }])
    mocks.getMcpServers.mockResolvedValue([{
      name: 'custom-hub', transport: 'stdio', commandOrUrl: 'hub', args: [],
      enabled: true, builtin: false, status: 'ready', raw: {},
    }])
    mocks.getProject.mockResolvedValue(project)
    mocks.updateProject.mockImplementation(async (_id: string, input: Record<string, unknown>) => ({
      ...project,
      ...input,
    }))
  })

  it('lets the user edit project settings without capability restrictions', async () => {
    renderProject()
    fireEvent.click(await screen.findByRole('button', { name: 'Configurer' }))

    expect(screen.getByLabelText('#dc2626')).toHaveAttribute('aria-pressed', 'true')
    const language = screen.getByDisplayValue('English') as HTMLSelectElement
    expect(language.value).toBe('en')
    expect(screen.queryByRole('checkbox', { name: 'Local Plugin' })).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: 'Documentation' })).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: 'GitHub' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('#059669'))
    fireEvent.change(language, { target: { value: 'fr' } })
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer le projet' }))

    await waitFor(() => expect(mocks.updateProject).toHaveBeenCalled())
    expect(mocks.updateProject).toHaveBeenCalledWith('project-1', expect.objectContaining({
      name: 'Projet Alpha',
      description: 'Contexte',
      objective: 'Livrer',
      color: '#059669',
      localPath: '/tmp/alpha',
      customInstructions: 'Répondre en français',
      language: 'fr',
      defaultMode: 'plan',
      memoryEnabled: false,
      allowedFiles: ['/tmp/docs'],
    }))
  })
})

describe('project form mapping', () => {
  it('keeps every editable attribute when saving', () => {
    expect(updateInput(fromProject(project))).toEqual({
      name: 'Projet Alpha',
      description: 'Contexte',
      objective: 'Livrer',
      color: '#dc2626',
      localPath: '/tmp/alpha',
      customInstructions: 'Répondre en français',
      language: 'en',
      defaultMode: 'plan',
      memoryEnabled: false,
      allowedFiles: ['/tmp/docs'],
    })
  })
})
