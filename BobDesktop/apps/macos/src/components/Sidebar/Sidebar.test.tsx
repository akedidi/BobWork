import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '../../stores/appStore'
import Sidebar, { synchronizedSpinnerDelay, USAGE_REFRESH_INTERVAL_MS, clampConversationMenuPosition } from './Sidebar'

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="location">{JSON.stringify({ pathname: location.pathname, state: location.state })}</output>
}

const mocks = vi.hoisted(() => ({
  getProjects: vi.fn(),
  getConversation: vi.fn(),
  getConversations: vi.fn(),
  getTasks: vi.fn(),
  createConversation: vi.fn(),
  updateConversation: vi.fn(),
  updateTaskPinned: vi.fn(),
  searchWorkspace: vi.fn(),
  getUsageStatus: vi.fn().mockResolvedValue(null),
  getSettings: vi.fn().mockResolvedValue({ agentProvider: 'bob' }),
  peekCachedSettings: vi.fn().mockReturnValue({ agentProvider: 'bob' }),
  getIcaStatus: vi.fn().mockResolvedValue({ ready: false, agentProvider: 'bob' }),
  getIcaUsage: vi.fn().mockResolvedValue({ available: false, totalTokens: 0, message: '' }),
  getBobAuthSnapshot: vi.fn().mockResolvedValue({ found: true, authenticated: true, authenticationMethod: 'api_key_session' }),
  getAppInfo: vi.fn().mockResolvedValue({ appName: 'Bob Work', appVersion: '0.1.9' }),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((eventName: string, listener: (event: { payload: unknown }) => void) => {
    mocks.listeners.set(eventName, listener)
    return Promise.resolve(() => mocks.listeners.delete(eventName))
  }),
}))

vi.mock('../../lib/ipc', () => ({
  detectBob: vi.fn().mockResolvedValue({ found: true, authenticated: true }),
  getBobAuthSnapshot: mocks.getBobAuthSnapshot,
  getProjects: mocks.getProjects,
  getConversation: mocks.getConversation,
  getConversations: mocks.getConversations,
  getTasks: mocks.getTasks,
  createConversation: mocks.createConversation,
  updateConversation: mocks.updateConversation,
  updateTaskPinned: mocks.updateTaskPinned,
  searchWorkspace: mocks.searchWorkspace,
  getUsageStatus: mocks.getUsageStatus,
  getSettings: mocks.getSettings,
  peekCachedSettings: mocks.peekCachedSettings,
  getIcaStatus: mocks.getIcaStatus,
  getIcaUsage: mocks.getIcaUsage,
  getAppInfo: mocks.getAppInfo,
}))

describe('Sidebar', () => {
  beforeEach(() => {
    mocks.getBobAuthSnapshot.mockResolvedValue({ found: true, authenticated: true, authenticationMethod: 'api_key_session' })
  })

  it('affiche Réglages avec un hint installation quand Bob Shell est absent', async () => {
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: false,
      path: null,
      version: null,
      authenticated: false,
      authenticationMethod: 'required',
    })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Réglages' })).toBeVisible()
    expect(await screen.findByText('Bob Shell requis — IBM Bob Shell')).toBeVisible()
    expect(screen.queryByText('Configurer Bob')).not.toBeInTheDocument()
  })

  it('affiche le nom de la release au-dessus de Nouveau chat', async () => {
    mocks.getAppInfo.mockResolvedValueOnce({ appName: 'Bob Work-test', appVersion: '0.1.9' })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByText('Bob Work-test')).toBeVisible()
    expect(screen.getByText('Nouveau chat')).toBeVisible()
  })

  it('exposes primary navigation as focusable buttons with the current page announced', async () => {
    render(<MemoryRouter><Sidebar /><LocationProbe /></MemoryRouter>)
    for (const [name, route] of [['Planifié', '/schedules'], ['Tâches', '/tasks'], ['Artefacts', '/artifacts'], ['Plugins', '/plugins'], ['Skills', '/skills'], ['Intégrations et MCP', '/integrations']]) {
      const control = await screen.findByRole('button', { name })
      expect(control.tagName).toBe('BUTTON')
      expect(control).not.toHaveAttribute('tabindex', '-1')
      fireEvent.click(control)
      expect(screen.getByTestId('location')).toHaveTextContent(route)
      expect(control).toHaveAttribute('aria-current', 'page')
    }
    expect(screen.getByRole('button', { name: 'Nouveau chat' })).toBeVisible()
  })

  it('keeps Bot out of navigation and empty search suggestions', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
        <LocationProbe />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Nouveau chat' })).toBeVisible()
    expect(screen.queryByTestId('nav-bot')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Bot' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByTitle('Rechercher'))
    const search = await screen.findByRole('dialog', { name: 'Rechercher' })
    expect(within(search).getByRole('button', { name: /Planifié/ })).toBeVisible()
    expect(within(search).queryByRole('button', { name: 'Bot' })).not.toBeInTheDocument()
  })

  it('expose Artefacts et remplace le corps de la barre par Priorité', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByText('Artefacts')).toBeVisible()
    expect(screen.queryByText('Modes')).not.toBeInTheDocument()
    fireEvent.click(screen.getByTitle('Notifications'))
    const priority = await screen.findByRole('region', { name: 'Priorité' })
    expect(priority).toBeVisible()
    expect(await screen.findByText('Aucune notification pour le moment.')).toBeVisible()
  })

  it('ouvre la recherche de chats depuis le bouton à côté du titre', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    fireEvent.click(screen.getByTitle('Rechercher'))
    expect(
      await screen.findByPlaceholderText('Rechercher dans les chats'),
    ).toBeVisible()
  })

  it('ferme la recherche avec Échap et rend le focus au bouton', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    const trigger = screen.getByTitle('Rechercher')
    trigger.focus()
    fireEvent.click(trigger)
    expect(await screen.findByRole('dialog', { name: 'Rechercher' })).toBeVisible()
    fireEvent.keyDown(document, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Rechercher' })).not.toBeInTheDocument())
    expect(trigger).toHaveFocus()
  })

  it('affiche la date du message dans les résultats de recherche', async () => {
    mocks.searchWorkspace.mockResolvedValueOnce([{
      entityType: 'message',
      entityId: 'conversation-1',
      title: 'Conversation locale',
      snippet: 'Une réponse avec architecture',
      score: -1,
      messageCreatedAt: '2026-08-11T14:30:00Z',
    }])
    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    fireEvent.click(screen.getByTitle('Rechercher'))
    fireEvent.change(await screen.findByPlaceholderText('Rechercher dans les chats'), {
      target: { value: 'architecture' },
    })

    await screen.findByText('Une réponse avec architecture')
    const timestamp = document.querySelector('time[datetime="2026-08-11T14:30:00Z"]')
    expect(timestamp).toBeVisible()
    expect(timestamp?.textContent).not.toBe('')
  })

  it('masque les diagnostics GoalEvaluator dans les résultats de recherche', async () => {
    mocks.searchWorkspace.mockResolvedValueOnce([{
      entityType: 'message',
      entityId: 'conversation-1',
      title: 'Conversation locale',
      snippet: 'GoalEvaluator a refusé la clôture (incomplete) : Objectif multi-étapes sans plan structuré vérifiable.',
      score: -1,
      messageCreatedAt: '2026-09-25T15:20:00Z',
    }])
    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    fireEvent.click(screen.getByTitle('Rechercher'))
    fireEvent.change(await screen.findByPlaceholderText('Rechercher dans les chats'), {
      target: { value: 'GoalEvaluator' },
    })

    expect(await screen.findByText('La tâche n’a pas pu être finalisée correctement.')).toBeVisible()
    expect(screen.queryByText(/GoalEvaluator a refusé/)).not.toBeInTheDocument()
  })

  it('garde le panneau Priorité ouvert après le clic d’ouverture', async () => {
    useAppStore.setState({
      notifications: [{
        id: 'n1',
        title: 'Réponse de Bob',
        body: 'Synthèse prête.',
        kind: 'chat_completed',
        createdAt: '2026-08-11T00:00:00Z',
        read: false,
      }],
    })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    const bell = screen.getByTitle('Notifications')
    fireEvent.pointerDown(bell)
    fireEvent.click(bell)
    expect(await screen.findByText('Synthèse prête.')).toBeVisible()
    expect(screen.getByRole('region', { name: 'Priorité' })).toBeVisible()
    expect(screen.queryByText('Nouveau chat')).not.toBeInTheDocument()
  })

  it('ouvre le centre Priorité quand une notification interne arrive', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(screen.queryByRole('region', { name: 'Priorité' })).not.toBeInTheDocument()
    act(() => {
      useAppStore.getState().pushNotification({
        id: 'n-live',
        title: 'Réponse de Bob',
        body: 'Le brief AXA est prêt.',
        kind: 'bob_completed',
        createdAt: '2026-08-13T00:00:00Z',
        conversationId: 'conversation-1',
      })
      useAppStore.getState().revealNotificationCenter()
    })
    expect(await screen.findByRole('region', { name: 'Priorité' })).toBeVisible()
    expect(screen.getByText('Le brief AXA est prêt.')).toBeVisible()
    expect(screen.queryByText('Nouveau chat')).not.toBeInTheDocument()
  })

  it('revient à la navigation normale au second clic sur la cloche', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    const bell = screen.getByTitle('Notifications')
    fireEvent.click(bell)
    expect(await screen.findByRole('region', { name: 'Priorité' })).toBeVisible()
    fireEvent.click(bell)
    expect(await screen.findByText('Nouveau chat')).toBeVisible()
    expect(screen.getByText('Projets')).toBeVisible()
    expect(screen.queryByRole('region', { name: 'Priorité' })).not.toBeInTheDocument()
  })

  beforeEach(() => {
    mocks.listeners.clear()
    const projects = [{
      id: 'project-1',
      name: 'Projet Alpha',
      language: 'fr',
      memoryEnabled: true,
      allowedFiles: [],
      allowedPlugins: [],
      allowedIntegrations: [],
      createdAt: '2026-08-09T00:00:00Z',
      updatedAt: '2026-08-09T00:00:00Z',
      archived: false,
    }]
    const conversations = [{
      id: 'conversation-1',
      title: 'Conversation locale',
      type: 'chat' as const,
      date: '2024-01-01T12:00:00Z',
      pinned: false,
      localOnly: true,
      archived: false,
    }]

    mocks.getProjects.mockResolvedValue(projects)
    mocks.getConversation.mockResolvedValue(conversations[0])
    mocks.getConversations.mockResolvedValue(conversations)
    mocks.getTasks.mockResolvedValue([])
    mocks.createConversation.mockResolvedValue({
      id: 'conversation-new',
      title: 'Nouvelle conversation',
      type: 'chat',
      businessMode: 'agent',
      bobMode: 'agent',
      date: '2026-08-15T12:00:00Z',
      pinned: false,
      localOnly: true,
      archived: false,
    })
    mocks.updateConversation.mockResolvedValue(undefined)
    mocks.updateTaskPinned.mockResolvedValue(undefined)
    mocks.searchWorkspace.mockResolvedValue([])
    mocks.getUsageStatus.mockResolvedValue(null)
    mocks.getSettings.mockResolvedValue({ agentProvider: 'bob' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'bob' })
    mocks.getIcaStatus.mockResolvedValue({ ready: false, agentProvider: 'bob' })
    mocks.getIcaUsage.mockResolvedValue({ available: false, totalTokens: 0, message: '' })
    useAppStore.setState({ activeProjectId: null, projects, conversations, tasks: [], bobStatus: 'ready', notifications: [], notificationsOpen: false, unreadConversationIds: [], unreadCompletedTasks: [] })
  })

  it('actualise les projets quand un projet est créé depuis le mobile', async () => {
    const mobileProject = {
      ...useAppStore.getState().projects[0],
      id: 'project-mobile',
      name: 'Projet mobile',
    }
    mocks.getProjects.mockResolvedValueOnce(useAppStore.getState().projects)
    mocks.getProjects.mockResolvedValueOnce([...useAppStore.getState().projects, mobileProject])

    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    await waitFor(() => expect(mocks.listeners.has('project-updated')).toBe(true))
    act(() => {
      mocks.listeners.get('project-updated')?.({ payload: mobileProject.id })
    })

    await waitFor(() => expect(screen.getByText('Projet mobile')).toBeVisible())
    expect(useAppStore.getState().projects.map(project => project.id)).toContain('project-mobile')
  })

  it('ajoute immédiatement une conversation créée depuis Bob Mobile', async () => {
    const mobileConversation = {
      ...useAppStore.getState().conversations[0],
      id: 'conversation-mobile',
      title: 'Conversation mobile en direct',
      date: '2026-08-30T05:30:00Z',
    }
    mocks.getConversation.mockResolvedValueOnce(mobileConversation)

    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    await waitFor(() => expect(mocks.listeners.has('conversation-updated')).toBe(true))
    // The global refresh may fail transiently; the changed row must still be
    // inserted from the targeted lookup triggered by the desktop event.
    mocks.getConversations.mockRejectedValueOnce(new Error('global refresh delayed'))
    act(() => {
      mocks.listeners.get('conversation-updated')?.({ payload: mobileConversation.id })
    })

    expect(await screen.findByText('Conversation mobile en direct')).toBeVisible()
    expect(useAppStore.getState().conversations[0].id).toBe(mobileConversation.id)
  })

  it('shows a loader on conversations with active tasks', async () => {
    const runningTask = {
      id: 'task-1',
      objective: 'Synthèse en cours',
      conversationId: 'conversation-1',
      state: 'running' as const,
      bobProcessId: 'sess_1',
      permissionPolicy: 'ask_for_important' as const,
      progress: 40,
      resumable: false,
      pinned: false,
      createdAt: '2026-08-12T08:00:00Z',
      updatedAt: '2026-08-12T08:01:00Z',
    }
    mocks.getTasks.mockResolvedValue([runningTask])
    useAppStore.setState({ tasks: [runningTask] })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByLabelText('Tâche en cours')).toBeVisible()
    expect(screen.getByText('Conversation locale')).toBeVisible()
  })

  it('cale les loaders sur une phase d’animation commune', () => {
    const period = 750
    const observedAt = 1_600
    const firstMountedAt = 1_000
    const secondMountedAt = 1_250
    const firstPhase = (observedAt - firstMountedAt - synchronizedSpinnerDelay(firstMountedAt)) % period
    const secondPhase = (observedAt - secondMountedAt - synchronizedSpinnerDelay(secondMountedAt)) % period

    expect(firstPhase).toBe(secondPhase)
  })

  it('hides the loader after the conversation task is cancelled', async () => {
    const cancelledTask = {
      id: 'task-1',
      objective: 'Synthèse arrêtée',
      conversationId: 'conversation-1',
      state: 'cancelled' as const,
      permissionPolicy: 'ask_for_important' as const,
      progress: 40,
      resumable: false,
      pinned: false,
      createdAt: '2026-08-12T08:00:00Z',
      updatedAt: '2026-08-12T08:01:00Z',
    }
    mocks.getTasks.mockResolvedValue([cancelledTask])
    useAppStore.setState({ tasks: [cancelledTask], unreadConversationIds: [] })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByText('Conversation locale')).toBeVisible()
    expect(screen.queryByLabelText('Tâche en cours')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Résultat non consulté')).not.toBeInTheDocument()
  })

  it('shows an unread dot when a finished conversation has not been opened', async () => {
    useAppStore.setState({ unreadConversationIds: ['conversation-1'] })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByLabelText('Résultat non consulté')).toBeVisible()
    expect(screen.queryByLabelText('Tâche en cours')).not.toBeInTheDocument()

    fireEvent.click(screen.getByText('Conversation locale'))

    expect(screen.queryByLabelText('Résultat non consulté')).not.toBeInTheDocument()
    expect(useAppStore.getState().unreadConversationIds).not.toContain('conversation-1')
  })

  it('efface toutes les pastilles quand les notifications sont ouvertes', async () => {
    useAppStore.setState({
      notifications: [{
        id: 'notification-1',
        title: 'Tâche terminée',
        body: 'Le résultat est prêt.',
        kind: 'chat_completed',
        createdAt: '2026-09-09T14:00:00Z',
        conversationId: 'conversation-1',
        taskId: 'task-1',
        read: false,
      }],
    })
    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    act(() => {
      const store = useAppStore.getState()
      store.markCompletedTaskUnread('task-1', 'conversation-1')
      store.markCompletedTaskUnread('task-2', 'conversation-1')
    })
    expect(await screen.findByLabelText('Résultat non consulté')).toBeVisible()
    expect(screen.queryByText('2', { selector: '.sidebar-completed-task-badge' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Notifications (1)' }))

    expect(useAppStore.getState().unreadConversationIds).toEqual([])
    expect(useAppStore.getState().unreadCompletedTasks).toEqual([])
    expect(useAppStore.getState().notifications.every(item => item.read)).toBe(true)
    expect(screen.queryByLabelText('Résultat non consulté')).not.toBeInTheDocument()
  })

  it('uses a calendar icon to align scheduled conversations', async () => {
    const scheduledConversation = {
      ...useAppStore.getState().conversations[0],
      id: 'scheduled-conversation',
      title: '[Planifié] Rapport hebdomadaire',
    }
    mocks.getConversations.mockResolvedValue([scheduledConversation])
    useAppStore.setState({ conversations: [scheduledConversation] })

    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    expect(await screen.findByLabelText('Conversation planifiée')).toBeVisible()
    expect(screen.getByText('[Planifié] Rapport hebdomadaire')).toBeVisible()
  })

  it('places recent conversations below projects', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    await waitFor(() => expect(screen.getByText('Conversation locale')).toBeVisible())
    const projectsHeading = screen.getByText('Projets')
    const conversationsHeading = screen.getByText('Conversations')

    expect(projectsHeading.compareDocumentPosition(conversationsHeading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.queryByText('Documents')).not.toBeInTheDocument()
  })

  it('ouvre un nouveau prompt avec le projet déjà sélectionné', async () => {
    render(
      <MemoryRouter initialEntries={['/project/project-1']}>
        <Sidebar />
        <LocationProbe />
      </MemoryRouter>,
    )

    const projectsHeader = screen.getByText('Projets').parentElement!
    const newProjectButton = within(projectsHeader).getByRole('button', { name: 'Nouveau projet' })
    const newConversationButton = await within(projectsHeader).findByRole('button', { name: 'Nouvelle conversation dans Projet Alpha' })

    expect(newProjectButton.compareDocumentPosition(newConversationButton) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(within(screen.getByText('Projet Alpha').closest('.sidebar-item')!).queryByRole('button')).not.toBeInTheDocument()

    fireEvent.click(newConversationButton)

    expect(screen.getByTestId('location')).toHaveTextContent(JSON.stringify({
      pathname: '/chat',
      state: { projectId: 'project-1', mode: 'agent', focusComposer: true },
    }))
    expect(mocks.createConversation).not.toHaveBeenCalled()
  })

  it('orders Conversations by last activity, including pinned chats', async () => {
    const olderPinned = {
      ...useAppStore.getState().conversations[0],
      id: 'older-pinned',
      title: 'Ancienne épinglée',
      pinned: true,
      date: '2026-08-14T10:00:00Z',
    }
    const newest = {
      ...olderPinned,
      id: 'newest-chat',
      title: 'Nouvelle active',
      pinned: false,
      date: '2026-08-15T10:00:00Z',
    }
    mocks.getConversations.mockResolvedValue([olderPinned, newest])
    useAppStore.setState({ conversations: [olderPinned, newest] })

    render(<MemoryRouter><Sidebar /></MemoryRouter>)

    await screen.findByText('Nouvelle active')
    const recent = document.querySelector('[aria-label="Conversations récentes"]')!
    const items = Array.from(recent.querySelectorAll('[data-conversation-location="recent"]'))
    expect(items.map(item => item.getAttribute('data-conversation-id'))).toEqual(['newest-chat', 'older-pinned'])
    expect(document.querySelector('[data-conversation-location="pinned"][data-conversation-id="older-pinned"]')).toBeTruthy()
  })

  it('does not display a distinct draft when Nouveau chat is clicked until a prompt is sent', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
        <LocationProbe />
      </MemoryRouter>,
    )

    await screen.findByText('Conversation locale')
    fireEvent.click(screen.getByText('Nouveau chat'))

    expect(screen.getByTestId('location')).toHaveTextContent(JSON.stringify({
      pathname: '/',
      state: { focusComposer: true },
    }))
    expect(mocks.createConversation).not.toHaveBeenCalled()
    expect(useAppStore.getState().conversations.map(item => item.id)).not.toContain('conversation-new')
  })

  it('keeps a pinned conversation selected in both Épinglés and Conversations', async () => {
    const pinnedConversation = {
      ...useAppStore.getState().conversations[0],
      pinned: true,
    }
    mocks.getConversations.mockResolvedValue([pinnedConversation])
    useAppStore.setState({ conversations: [pinnedConversation] })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    await waitFor(() => expect(document.querySelector('[data-conversation-location="pinned"]')).toBeTruthy())
    fireEvent.click(document.querySelector('[data-conversation-location="pinned"]')!)
    await waitFor(() => {
      expect(document.querySelector('[data-conversation-location="pinned"]')).toHaveClass('active')
      expect(document.querySelector('[data-conversation-location="recent"]')).toHaveClass('active')
    })
  })

  it('routes a recent conversation to its thread instead of the home view', async () => {
    render(
      <MemoryRouter initialEntries={['/']}>
        <Sidebar />
        <LocationProbe />
      </MemoryRouter>,
    )

    fireEvent.click(await screen.findByText('Conversation locale'))

    expect(screen.getByTestId('location')).toHaveTextContent(JSON.stringify({
      pathname: '/chat/conversation-1',
      state: null,
    }))
  })

  it('keeps Nouveau chat outside the scrollable conversation list', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    await waitFor(() => expect(screen.getByText('Nouveau chat')).toBeVisible())

    const newChat = screen.getByText('Nouveau chat')
    const scrollArea = document.querySelector('.sidebar-content')

    expect(scrollArea).toBeTruthy()
    expect(newChat.closest('.sidebar-nav')).toBeTruthy()
    expect(scrollArea?.contains(newChat)).toBe(false)
  })

  it('keeps the conversation context menu outside the sidebar overflow', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    const conversation = await screen.findByText('Conversation locale')
    fireEvent.contextMenu(conversation)

    const menu = await screen.findByRole('menu', { name: 'Actions de la conversation' })
    expect(menu).toBeVisible()
    expect(menu.closest('.sidebar')).toBeNull()
    expect(document.body.contains(menu)).toBe(true)
    expect(screen.getByRole('menuitem', { name: /Épingler le chat/i })).toBeVisible()
  })

  it('opens the project picker as an accessible modal and closes it with Escape', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    fireEvent.contextMenu(await screen.findByText('Conversation locale'))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Déplacer vers un projet' }))

    const picker = await screen.findByRole('dialog', { name: 'Déplacer vers un projet' })
    expect(picker).toBeVisible()
    expect(picker.closest('.sidebar')).toBeNull()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Aucun projet (Conversations)' })).toHaveFocus())

    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Déplacer vers un projet' })).not.toBeInTheDocument()
  })

  it('affiche email et instance entre Réglages et Bobcoins quand le profil API est connu', async () => {
    mocks.getUsageStatus.mockResolvedValue({
      available: true,
      usedAmount: 10,
      totalAmount: 100,
      remainingAmount: 90,
      unit: 'Bobcoins',
      accountEmail: 'akedidi@fr.ibm.com',
      instanceName: 'IBM Internal',
      message: 'ok',
    })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    const account = await screen.findByText('akedidi@fr.ibm.com - IBM Internal')
    expect(account).toBeVisible()
    const settings = screen.getByRole('button', { name: 'Réglages' })
    const meter = screen.getByRole('progressbar')
    expect(meter.compareDocumentPosition(account) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(account.compareDocumentPosition(settings) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('n’affiche pas la ligne compte sans e-mail de profil', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Réglages' })).toBeVisible()
    expect(screen.queryByText(/@/)).not.toBeInTheDocument()
  })

  it('masque le contexte et les compteurs quand un runtime hors Bob est actif', async () => {
    mocks.getSettings.mockResolvedValue({ agentProvider: 'ica' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'ica' })
    mocks.getIcaStatus.mockResolvedValue({ ready: true })
    mocks.getIcaUsage.mockResolvedValue({
      available: true,
      totalTokens: 1280,
      message: 'ok',
      unit: 'tokens',
    })
    mocks.getUsageStatus.mockResolvedValue({
      available: true,
      usedAmount: 10,
      totalAmount: 100,
      remainingAmount: 90,
      unit: 'Bobcoins',
      message: 'ok',
    })
    useAppStore.setState({ bobStatus: 'ready' })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    await waitFor(() => {
      expect(screen.queryByText('Contexte')).not.toBeInTheDocument()
      expect(screen.queryByText('tokens')).not.toBeInTheDocument()
      expect(screen.queryByText('Bobcoins')).not.toBeInTheDocument()
    })
  })

  it('switch ICA→Bob restores Context and Bobcoins', async () => {
    mocks.getSettings.mockResolvedValue({ agentProvider: 'ica' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'ica' })
    mocks.getIcaStatus.mockResolvedValue({ ready: true })
    mocks.getIcaUsage.mockResolvedValue({
      available: true,
      totalTokens: 1280,
      promptTokens: 1000,
      completionTokens: 280,
      requests: 3,
      message: 'ok',
    })
    mocks.getUsageStatus.mockResolvedValue({
      available: true,
      usedAmount: 10,
      totalAmount: 100,
      remainingAmount: 90,
      unit: 'Bobcoins',
      message: 'ok',
    })
    useAppStore.setState({ bobStatus: 'ready' })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    await waitFor(() => expect(screen.queryByText('Contexte')).not.toBeInTheDocument())

    mocks.getSettings.mockResolvedValue({ agentProvider: 'bob' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'bob' })
    await act(async () => {
      mocks.listeners.get('settings-updated')?.({ payload: { agentProvider: 'bob' } })
      await Promise.resolve()
      await Promise.resolve()
    })
    expect(await screen.findByText('Bobcoins')).toBeVisible()
    expect(screen.getByText('Contexte')).toBeVisible()
    expect(screen.queryByText('tokens')).not.toBeInTheDocument()

    await act(async () => {
      mocks.listeners.get('ica-usage-updated')?.({
        payload: {
          available: true,
          totalTokens: 9999,
          promptTokens: 9000,
          completionTokens: 999,
          requests: 9,
          message: 'stale',
        },
      })
      await Promise.resolve()
    })
    expect(screen.getByText('Bobcoins')).toBeVisible()
    expect(screen.queryByText('tokens')).not.toBeInTheDocument()
  })

  it('restores Bobcoins when Bob became ready after the sidebar mounted', async () => {
    mocks.getSettings.mockResolvedValue({ agentProvider: 'ica' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'ica' })
    mocks.getUsageStatus.mockResolvedValue({
      available: true,
      usedAmount: 12,
      totalAmount: 100,
      remainingAmount: 88,
      unit: 'Bobcoins',
      message: 'ok',
    })
    useAppStore.setState({ bobStatus: 'detecting' })

    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    await waitFor(() => expect(useAppStore.getState().bobStatus).toBe('ready'))
    expect(screen.queryByText('Bobcoins')).not.toBeInTheDocument()

    mocks.getSettings.mockResolvedValue({ agentProvider: 'bob' })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'bob' })
    await act(async () => {
      mocks.listeners.get('settings-updated')?.({ payload: { agentProvider: 'bob' } })
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(await screen.findByText('Bobcoins')).toBeVisible()
    expect(screen.getByText('Contexte')).toBeVisible()
    expect(mocks.getUsageStatus).toHaveBeenCalledWith(true)
  })

  it.each([
    ['ica', 'settings-updated'],
    ['ollama', 'bob-settings-updated'],
    ['custom', 'settings-updated'],
  ] as const)('switch Bob→%s (%s) hides Context and all usage counters', async (kind, channel) => {
    mocks.getSettings.mockResolvedValue({ agentProvider: 'bob', icaEndpointKind: kind })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'bob', icaEndpointKind: kind })
    mocks.getIcaStatus.mockResolvedValue({ ready: true })
    mocks.getIcaUsage.mockResolvedValue({
      available: true,
      totalTokens: 640,
      promptTokens: 400,
      completionTokens: 240,
      requests: 1,
      message: 'ok',
    })
    mocks.getUsageStatus.mockResolvedValue({
      available: true,
      usedAmount: 10,
      totalAmount: 100,
      remainingAmount: 90,
      unit: 'Bobcoins',
      message: 'ok',
    })
    useAppStore.setState({ bobStatus: 'ready' })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByText('Bobcoins')).toBeVisible()

    mocks.getSettings.mockResolvedValue({ agentProvider: 'ica', icaEndpointKind: kind })
    mocks.peekCachedSettings.mockReturnValue({ agentProvider: 'ica', icaEndpointKind: kind })
    await act(async () => {
      if (channel === 'settings-updated') {
        mocks.listeners.get('settings-updated')?.({ payload: { agentProvider: 'ica', icaEndpointKind: kind } })
      } else {
        window.dispatchEvent(new CustomEvent('bob-settings-updated', {
          detail: { agentProvider: 'ica', icaEndpointKind: kind },
        }))
      }
      await Promise.resolve()
      await Promise.resolve()
    })
    await waitFor(() => {
      expect(screen.queryByText('Contexte')).not.toBeInTheDocument()
      expect(screen.queryByText('tokens')).not.toBeInTheDocument()
      expect(screen.queryByText('Bobcoins')).not.toBeInTheDocument()
    })
  })

  it('relit le statut Bobcoins chaque minute pour les autres apps Bob', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
    try {
      render(
        <MemoryRouter>
          <Sidebar />
        </MemoryRouter>,
      )
      await act(async () => {
        await Promise.resolve()
      })
      const callsAfterMount = mocks.getUsageStatus.mock.calls.length
      expect(callsAfterMount).toBeGreaterThan(0)

      await act(async () => {
        vi.advanceTimersByTime(USAGE_REFRESH_INTERVAL_MS)
      })
      expect(mocks.getUsageStatus.mock.calls.length).toBeGreaterThan(callsAfterMount)
      expect(mocks.getUsageStatus).toHaveBeenCalledWith(true)
    } finally {
      vi.useRealTimers()
    }
  })

  it('clamps the context menu inside the viewport', () => {
    expect(clampConversationMenuPosition(12, 18, 800, 600)).toEqual({ x: 12, y: 18 })
    expect(clampConversationMenuPosition(790, 590, 800, 600)).toEqual({ x: 572, y: 424 })
  })

  it('exécute les actions du menu contextuel malgré le pointerdown global', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    fireEvent.contextMenu(await screen.findByText('Conversation locale'), { clientX: 40, clientY: 80 })
    const menu = await screen.findByRole('menu', { name: 'Actions de la conversation' })
    expect(menu).toHaveClass('conversation-context-menu')
    expect(menu).toHaveStyle({ top: '80px', left: '40px' })

    const pin = screen.getByRole('menuitem', { name: /Épingler le chat/i })
    fireEvent.pointerDown(pin)
    fireEvent.click(pin)

    await waitFor(() => {
      expect(mocks.updateConversation).toHaveBeenCalledWith('conversation-1', { pinned: true })
    })
    expect(screen.queryByRole('menu', { name: 'Actions de la conversation' })).not.toBeInTheDocument()
  })

  it('renomme une conversation depuis le menu contextuel', async () => {
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )

    fireEvent.contextMenu(await screen.findByText('Conversation locale'))
    fireEvent.pointerDown(screen.getByRole('menuitem', { name: 'Renommer le chat' }))
    fireEvent.click(screen.getByRole('menuitem', { name: 'Renommer le chat' }))

    const input = await screen.findByDisplayValue('Conversation locale')
    fireEvent.change(input, { target: { value: 'Brief client' } })
    fireEvent.blur(input)

    await waitFor(() => {
      expect(mocks.updateConversation).toHaveBeenCalledWith('conversation-1', { title: 'Brief client' })
    })
  })

  it('affiche une erreur visible si le chargement IPC échoue', async () => {
    mocks.getConversations.mockRejectedValue(new Error('IPC down'))
    mocks.getProjects.mockRejectedValue(new Error('IPC down'))
    mocks.getTasks.mockRejectedValue(new Error('IPC down'))
    useAppStore.setState({ projects: [], conversations: [], tasks: [] })
    render(
      <MemoryRouter>
        <Sidebar />
      </MemoryRouter>,
    )
    expect(await screen.findByText('IPC down')).toBeVisible()
  })
})
