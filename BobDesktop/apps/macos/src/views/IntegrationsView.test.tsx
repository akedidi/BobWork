import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppDialogProvider } from '../components/AppDialog'
import IntegrationsView from './IntegrationsView'

const mocks = vi.hoisted(() => ({
  getIntegrationStatuses: vi.fn(),
  getMcpServers: vi.fn(),
  getOAuthClientConfig: vi.fn(),
  setOAuthClientConfig: vi.fn(),
  startIntegrationOAuth: vi.fn(),
  connectIntegrationToken: vi.fn(),
  disconnectIntegration: vi.fn(),
  saveMcpServer: vi.fn(),
  saveApiConnection: vi.fn(),
  setMcpServerEnabled: vi.fn(),
  deleteMcpServer: vi.fn(),
  testMcpServer: vi.fn(),
  getDbConnections: vi.fn(),
  saveDbConnection: vi.fn(),
  setDbConnectionEnabled: vi.fn(),
  deleteDbConnection: vi.fn(),
  testDbConnection: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}))

vi.mock('../lib/ipc', () => ({
  getIntegrationStatuses: mocks.getIntegrationStatuses,
  getMcpServers: mocks.getMcpServers,
  getOAuthClientConfig: mocks.getOAuthClientConfig,
  setOAuthClientConfig: mocks.setOAuthClientConfig,
  startIntegrationOAuth: mocks.startIntegrationOAuth,
  connectIntegrationToken: mocks.connectIntegrationToken,
  disconnectIntegration: mocks.disconnectIntegration,
  saveMcpServer: mocks.saveMcpServer,
  saveApiConnection: mocks.saveApiConnection,
  setMcpServerEnabled: mocks.setMcpServerEnabled,
  deleteMcpServer: mocks.deleteMcpServer,
  testMcpServer: mocks.testMcpServer,
  getDbConnections: mocks.getDbConnections,
  saveDbConnection: mocks.saveDbConnection,
  setDbConnectionEnabled: mocks.setDbConnectionEnabled,
  deleteDbConnection: mocks.deleteDbConnection,
  testDbConnection: mocks.testDbConnection,
}))

function renderView(initialEntries: string[] = ['/integrations']) {
  return render(
    <AppDialogProvider>
      <MemoryRouter initialEntries={initialEntries}>
        <IntegrationsView />
      </MemoryRouter>
    </AppDialogProvider>,
  )
}

const sqliteConnection = {
  id: 'db-1',
  name: 'sales',
  engine: 'sqlite' as const,
  config: { filePath: '/tmp/sales.sqlite' },
  hasSecret: false,
  enabled: true,
  createdAt: '2026-08-28T00:00:00Z',
  updatedAt: '2026-08-28T00:00:00Z',
}

describe('IntegrationsView', () => {
  beforeEach(() => {
    window.localStorage.clear()
    Object.values(mocks).forEach(fn => fn.mockReset())
    mocks.getIntegrationStatuses.mockResolvedValue([])
    mocks.getMcpServers.mockResolvedValue([])
    mocks.getDbConnections.mockResolvedValue([])
    mocks.getOAuthClientConfig.mockResolvedValue(null)
  })

  it('affiche le catalogue après chargement', async () => {
    renderView()
    expect(await screen.findByText('GitHub')).toBeVisible()
    expect(screen.getByText('Monday.com')).toBeVisible()
    expect(screen.queryByText('Slack')).not.toBeInTheDocument()
    expect(screen.queryByText('Outlook')).not.toBeInTheDocument()
    expect(screen.queryByText('Calendrier Outlook')).not.toBeInTheDocument()
    expect(screen.queryByText('Microsoft Teams')).not.toBeInTheDocument()
    expect(screen.queryByText('OneDrive')).not.toBeInTheDocument()
    expect(screen.queryByText(/Catalogue OAuth Bob Work/)).not.toBeInTheDocument()
    expect(screen.queryByText(/Client Entra requis/)).not.toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('propose un jeton API pour Monday déconnecté, pas un bouton OAuth trompeur', async () => {
    mocks.getIntegrationStatuses.mockResolvedValue([{
      integrationId: 'monday',
      connected: false,
      oauthClientConfigured: true,
      deviceFlowAvailable: false,
      scopeSatisfied: true,
      lastTest: { ok: true, message: 'MCP OK', testedAt: '2026-08-11T11:36:00Z' },
    }])
    renderView()
    const card = (await screen.findByText('Monday.com')).closest('[data-provider="monday"]') as HTMLElement
    expect(within(card).getByText('Non connecté')).toBeVisible()
    expect(within(card).queryByText('Connecté')).not.toBeInTheDocument()
    expect(within(card).queryByText('Configuré')).not.toBeInTheDocument()
    expect(within(card).queryByTestId('connection-test-ok')).not.toBeInTheDocument()
    expect(within(card).getByRole('button', { name: 'Connecter avec un jeton API' })).toBeVisible()
    expect(within(card).queryByRole('button', { name: 'Connecter avec ce jeton' })).not.toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Tester' })).not.toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Déconnecter' })).not.toBeInTheDocument()

    fireEvent.click(within(card).getByRole('button', { name: 'Connecter avec un jeton API' }))
    expect(within(card).getByText('Monday.com → Avatar → Developers → My access tokens → API token')).toBeVisible()
    expect(within(card).getByRole('button', { name: 'Enregistrer le jeton API' })).toBeDisabled()
  })

  it('affiche Tester et Déconnecter quand Monday est connecté', async () => {
    mocks.getIntegrationStatuses.mockResolvedValue([{
      integrationId: 'monday',
      connected: true,
      authMethod: 'token',
      oauthClientConfigured: false,
      deviceFlowAvailable: false,
      scopeSatisfied: true,
      lastTest: { ok: true, message: 'MCP OK', testedAt: '2026-08-11T11:36:00Z' },
    }])
    renderView()
    const card = (await screen.findByText('Monday.com')).closest('[data-provider="monday"]') as HTMLElement
    expect(within(card).getByText('Connecté')).toBeVisible()
    expect(within(card).getByText('Jeton API')).toBeVisible()
    expect(within(card).getByTestId('connection-test-ok')).toBeVisible()
    expect(within(card).getByRole('button', { name: 'Tester' })).toBeVisible()
    expect(within(card).getByRole('button', { name: 'Déconnecter' })).toBeVisible()
    expect(within(card).queryByRole('button', { name: 'Connecter avec un jeton API' })).not.toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Connecter avec ce jeton' })).not.toBeInTheDocument()
  })

  it('montre une erreur de chargement et permet de réessayer', async () => {
    mocks.getIntegrationStatuses.mockRejectedValueOnce(new Error('backend offline'))
    renderView()

    expect(await screen.findByRole('alert')).toHaveTextContent('backend offline')
    expect(screen.queryByText('GitHub')).not.toBeInTheDocument()

    mocks.getIntegrationStatuses.mockResolvedValue([])
    fireEvent.click(screen.getByRole('button', { name: 'Réessayer' }))
    await waitFor(() => {
      expect(screen.getByText('GitHub')).toBeVisible()
    })
  })

  it('colore le badge de test MCP en vert si réussi et en rouge si échec', async () => {
    mocks.getMcpServers.mockResolvedValue([
      {
        name: 'ok-server',
        transport: 'stdio',
        commandOrUrl: 'python3',
        enabled: true,
        lastTest: { ok: true, message: 'Connexion OK', testedAt: '2026-08-11T11:36:00Z' },
      },
      {
        name: 'bad-server',
        transport: 'http',
        commandOrUrl: 'https://example.com',
        enabled: true,
        lastTest: { ok: false, message: 'Timeout', testedAt: '2026-08-11T11:30:00Z' },
      },
    ])
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'Serveurs MCP' }))

    const okBadge = await screen.findByText(/Test réussi/)
    const failBadge = screen.getByText(/Échec/)
    expect(okBadge).toHaveClass('connected')
    expect(failBadge).toHaveClass('failed')
    expect(screen.getByTestId('connection-test-ok')).toBeVisible()
    expect(okBadge.querySelector('.status-dot.green')).toBeTruthy()
    expect(failBadge.querySelector('.status-dot.red')).toBeTruthy()
  })

  it('masque les MCP gérés par les plugins intégrés dans l’onglet MCP', async () => {
    mocks.getMcpServers.mockResolvedValue([
      {
        name: 'bob-work-computer-use', transport: 'stdio', commandOrUrl: 'python3',
        enabled: true, builtin: true,
      },
      {
        name: 'airline-operations', transport: 'http', commandOrUrl: 'https://example.test/mcp',
        enabled: true, builtin: false,
      },
    ])
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'Serveurs MCP' }))

    expect(await screen.findByTestId('mcp-server-airline-operations')).toBeVisible()
    expect(screen.queryByTestId('mcp-server-bob-work-computer-use')).not.toBeInTheDocument()
    expect(within(screen.getByTestId('mcp-server-airline-operations')).getByRole('button', { name: 'Modifier' })).toBeVisible()
  })

  it('affiche une pastille verte sur une intégration dont le test a réussi', async () => {
    mocks.getIntegrationStatuses.mockResolvedValue([{
      integrationId: 'github',
      connected: true,
      oauthClientConfigured: true,
      deviceFlowAvailable: true,
      scopeSatisfied: true,
      lastTest: { ok: true, message: 'MCP OK', testedAt: '2026-08-11T11:36:00Z' },
    }])
    renderView()
    const card = (await screen.findByText('GitHub')).closest('[data-provider="github"]')
    expect(card).toBeTruthy()
    expect(within(card as HTMLElement).getByTestId('connection-test-ok')).toBeVisible()
  })

  it('affiche une pastille verte sur une API testée avec succès', async () => {
    mocks.getMcpServers.mockResolvedValue([{
      name: 'open-meteo',
      transport: 'http',
      commandOrUrl: 'https://api.open-meteo.com',
      enabled: true,
      lastTest: { ok: true, message: 'HTTP 200', testedAt: '2026-08-11T11:36:00Z' },
    }])
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'APIs' }))
    expect((await screen.findAllByTestId('connection-test-ok')).length).toBeGreaterThan(0)
    expect(screen.getAllByText('open-meteo').length).toBeGreaterThan(0)
  })

  it('permet de supprimer une API configurée après confirmation', async () => {
    mocks.getMcpServers.mockResolvedValue([{
      name: 'tmdb',
      transport: 'http',
      commandOrUrl: 'https://api.themoviedb.org/3/configuration?api_key=%3Credacted%3E',
      enabled: true,
      raw: { env: { API_KEY: '<redacted>' } },
    }])
    mocks.deleteMcpServer.mockResolvedValue(undefined)
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'APIs' }))

    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer l’API tmdb' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))

    await waitFor(() => expect(mocks.deleteMcpServer).toHaveBeenCalledWith('tmdb'))
    expect(mocks.getMcpServers).toHaveBeenCalledTimes(2)
  })

  it('préremplit le formulaire API depuis la navigation plugin', async () => {
    render(
      <MemoryRouter
        initialEntries={[{
          pathname: '/integrations',
          state: {
            tab: 'apis',
            apiKeyPreset: {
              name: 'Finnhub',
              envName: 'FINNHUB_API_KEY',
              authMode: 'env',
              url: 'https://finnhub.io/api/v1/quote',
              transport: 'http',
            },
          },
        }]}

      >
        <IntegrationsView />
      </MemoryRouter>,
    )

    expect(await screen.findByText('API protégée par clé')).toBeVisible()
    expect(screen.getByDisplayValue('finnhub')).toBeVisible()
    expect(screen.getByDisplayValue('FINNHUB_API_KEY')).toBeVisible()
    expect(screen.getByText(/Configuration à finaliser pour FINNHUB_API_KEY/)).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Configuration API à finaliser' })).toBeVisible()
    expect(screen.getByText(/« finnhub » est préremplie/)).toBeVisible()
  })

  it('restaure une configuration API à finaliser sans conserver la clé', async () => {
    window.localStorage.setItem('bob-work.pending-api-preset', JSON.stringify({
      name: 'cerberus-smoke',
      url: 'https://cerberus-api.example/v1',
      authMode: 'bearer',
      envName: 'API_KEY',
    }))

    renderView()

    expect(await screen.findByRole('heading', { name: 'Configuration API à finaliser' })).toBeVisible()
    expect(screen.getByDisplayValue('cerberus-smoke')).toBeVisible()
    expect(screen.getByDisplayValue('https://cerberus-api.example/v1')).toBeVisible()
    expect(screen.getByRole('combobox')).toHaveValue('bearer')
    expect(screen.getByPlaceholderText('sk-… / token')).toHaveValue('')
  })

  it('affiche chaque API configurée une seule fois', async () => {
    mocks.getMcpServers.mockResolvedValue([{
      name: 'deepwiki',
      transport: 'http',
      commandOrUrl: 'https://deepwiki.example/api',
      enabled: true,
      raw: {},
    }])
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'APIs' }))

    expect(await screen.findByText('APIs configurées')).toBeVisible()
    expect(screen.getAllByText('deepwiki')).toHaveLength(1)
    expect(screen.queryByText('Déjà configurées')).not.toBeInTheDocument()
  })

  it('préremplit la connexion SQLite depuis un prompt sans la créer silencieusement', async () => {
    render(
      <AppDialogProvider>
        <MemoryRouter initialEntries={[{
          pathname: '/integrations',
          state: { tab: 'db', dbPreset: { name: 'local-sales', engine: 'sqlite', filePath: '/tmp/local-sales.sqlite' } },
        }]}>
          <IntegrationsView />
        </MemoryRouter>
      </AppDialogProvider>,
    )
    expect(await screen.findByTestId('db-connections-tab')).toBeVisible()
    expect(await screen.findByDisplayValue('local-sales')).toBeVisible()
    expect(screen.getByDisplayValue('/tmp/local-sales.sqlite')).toBeVisible()
    expect(mocks.saveDbConnection).not.toHaveBeenCalled()
  })

  it('affiche l’onglet DB et enregistre une connexion SQLite', async () => {
    mocks.saveDbConnection.mockResolvedValue({
      id: 'db-1',
      name: 'sales',
      engine: 'sqlite',
      config: { filePath: '/tmp/sales.sqlite' },
      hasSecret: false,
      enabled: true,
      createdAt: '2026-08-28T00:00:00Z',
      updatedAt: '2026-08-28T00:00:00Z',
    })
    mocks.getDbConnections
      .mockResolvedValueOnce([])
      .mockResolvedValue([{
        id: 'db-1',
        name: 'sales',
        engine: 'sqlite',
        config: { filePath: '/tmp/sales.sqlite' },
        hasSecret: false,
        enabled: true,
        createdAt: '2026-08-28T00:00:00Z',
        updatedAt: '2026-08-28T00:00:00Z',
      }])
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'DB' }))
    expect(await screen.findByText('Ajouter une connexion DB')).toBeVisible()
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'sqlite' } })
    expect(screen.getByText('Fichier SQLite')).toBeVisible()
    fireEvent.change(screen.getByPlaceholderText('sales'), { target: { value: 'sales' } })
    fireEvent.change(screen.getByPlaceholderText('/chemin/vers/data.sqlite'), { target: { value: '/tmp/sales.sqlite' } })
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer la connexion' }))
    await waitFor(() => {
      expect(mocks.saveDbConnection).toHaveBeenCalled()
    })
    expect(await screen.findByText('sales')).toBeVisible()
  })

  it('propose IBM Db2 avec le port 50000', async () => {
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'DB' }))
    const engine = await screen.findByRole('combobox')
    expect(engine).toHaveTextContent('IBM Db2')
    fireEvent.change(engine, { target: { value: 'db2' } })
    expect(screen.getByText(/IBM Db2 : hôte, port 50000/)).toBeVisible()
    expect(screen.getByText('Hôte')).toBeVisible()
    expect(screen.getByLabelText('Port')).toHaveValue(50000)
    expect(screen.getByText('Base')).toBeVisible()
    expect(screen.getByText('Mot de passe')).toBeVisible()
  })

  it('affiche les champs hôte pour PostgreSQL', async () => {
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'DB' }))
    expect(await screen.findByText('Hôte')).toBeVisible()
    expect(screen.getByText('Port')).toBeVisible()
    expect(screen.getByText('Base')).toBeVisible()
    expect(screen.getByText('Mot de passe')).toBeVisible()
    expect(screen.queryByText('Fichier SQLite')).not.toBeInTheDocument()
  })

  it('change les champs du formulaire pour BigQuery', async () => {
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'DB' }))
    fireEvent.change(await screen.findByRole('combobox'), { target: { value: 'bigquery' } })
    expect(screen.getByText('ID projet')).toBeVisible()
    expect(screen.getByText('JSON compte de service')).toBeVisible()
    expect(screen.queryByText('Hôte')).not.toBeInTheDocument()
  })

  it('teste, active et supprime une connexion DB', async () => {
    mocks.getDbConnections.mockResolvedValue([{
      ...sqliteConnection,
      lastTest: { ok: true, message: 'SQLite ouvert', testedAt: '2026-08-28T00:00:00Z' },
    }])
    mocks.testDbConnection.mockResolvedValue({ ok: true, message: 'SQLite ouvert', testedAt: '2026-08-28T00:00:00Z' })
    mocks.deleteDbConnection.mockResolvedValue(undefined)
    mocks.setDbConnectionEnabled.mockResolvedValue(undefined)
    renderView()
    fireEvent.click(await screen.findByRole('button', { name: 'DB' }))
    expect(await screen.findByText('sales')).toBeVisible()
    expect(screen.getByTestId('connection-test-ok')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Tester' }))
    await waitFor(() => expect(mocks.testDbConnection).toHaveBeenCalledWith('db-1'))
    fireEvent.click(screen.getByRole('checkbox', { name: /Actif/ }))
    await waitFor(() => expect(mocks.setDbConnectionEnabled).toHaveBeenCalledWith('db-1', false))
    fireEvent.click(screen.getByRole('button', { name: 'Supprimer' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))
    await waitFor(() => expect(mocks.deleteDbConnection).toHaveBeenCalledWith('db-1'))
  })
})
