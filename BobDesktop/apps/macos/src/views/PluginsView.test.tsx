import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { open } from '@tauri-apps/plugin-dialog'
import PluginsView from './PluginsView'
import { useAppStore } from '../stores/appStore'
import { AppDialogProvider } from '../components/AppDialog'

function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location">{`${location.pathname}|${JSON.stringify(location.state)}`}</div>
}

const mocks = vi.hoisted(() => ({
  getPlugins: vi.fn(),
  updatePlugin: vi.fn(),
  togglePlugin: vi.fn(),
  getPluginMcpStatus: vi.fn(),
  getPluginSkills: vi.fn(),
  getPluginExtensionStatus: vi.fn(),
  getPluginResourceStatus: vi.fn(),
  getPluginPackagePath: vi.fn(),
  getSkills: vi.fn(),
  deletePlugin: vi.fn(),
  validatePlugin: vi.fn(),
  exportPluginZip: vi.fn(),
  importPluginZip: vi.fn(),
  testPluginMcp: vi.fn(),
  listPluginFileResources: vi.fn(),
  uploadPluginFileResource: vi.fn(),
  deletePluginFileResource: vi.fn(),
  listPluginLinkedDatabases: vi.fn(),
  linkPluginDatabase: vi.fn(),
  unlinkPluginDatabase: vi.fn(),
  getDbConnections: vi.fn(),
  openPreviewResource: vi.fn(),
  revealInFileManager: vi.fn(),
  getCapabilityPacks: vi.fn(),
  inspectCapabilityPack: vi.fn(),
  planCapabilityPack: vi.fn(),
  planCapabilityPackUpgrade: vi.fn(),
  installCapabilityPack: vi.fn(),
  upgradeCapabilityPack: vi.fn(),
  activateCapabilityPackMcp: vi.fn(),
  deactivateCapabilityPackMcp: vi.fn(),
  toggleCapabilityPack: vi.fn(),
  doctorCapabilityPack: vi.fn(),
  removeCapabilityPack: vi.fn(),
  getCapabilityWorkflowGraph: vi.fn(),
  runCapabilityWorkflow: vi.fn(),
  resumeCapabilityWorkflow: vi.fn(),
  cancelCapabilityWorkflow: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
  save: vi.fn(),
}))

vi.mock('../lib/ipc', () => ({
  getPlugins: mocks.getPlugins,
  togglePlugin: mocks.togglePlugin,
  getPluginMcpStatus: mocks.getPluginMcpStatus,
  getPluginSkills: mocks.getPluginSkills,
  getPluginExtensionStatus: mocks.getPluginExtensionStatus,
  getPluginResourceStatus: mocks.getPluginResourceStatus,
  getPluginPackagePath: mocks.getPluginPackagePath,
  getSkills: mocks.getSkills,
  createPlugin: vi.fn(),
  updatePlugin: mocks.updatePlugin,
  deletePlugin: mocks.deletePlugin,
  validatePlugin: mocks.validatePlugin,
  exportPluginZip: mocks.exportPluginZip,
  importPluginZip: mocks.importPluginZip,
  testPluginMcp: mocks.testPluginMcp,
  listPluginFileResources: mocks.listPluginFileResources,
  uploadPluginFileResource: mocks.uploadPluginFileResource,
  deletePluginFileResource: mocks.deletePluginFileResource,
  listPluginLinkedDatabases: mocks.listPluginLinkedDatabases,
  linkPluginDatabase: mocks.linkPluginDatabase,
  unlinkPluginDatabase: mocks.unlinkPluginDatabase,
  getDbConnections: mocks.getDbConnections,
  openPreviewResource: mocks.openPreviewResource,
  revealInFileManager: mocks.revealInFileManager,
  getCapabilityPacks: mocks.getCapabilityPacks,
  inspectCapabilityPack: mocks.inspectCapabilityPack,
  planCapabilityPack: mocks.planCapabilityPack,
  planCapabilityPackUpgrade: mocks.planCapabilityPackUpgrade,
  installCapabilityPack: mocks.installCapabilityPack,
  upgradeCapabilityPack: mocks.upgradeCapabilityPack,
  activateCapabilityPackMcp: mocks.activateCapabilityPackMcp,
  deactivateCapabilityPackMcp: mocks.deactivateCapabilityPackMcp,
  toggleCapabilityPack: mocks.toggleCapabilityPack,
  doctorCapabilityPack: mocks.doctorCapabilityPack,
  removeCapabilityPack: mocks.removeCapabilityPack,
  getCapabilityWorkflowGraph: mocks.getCapabilityWorkflowGraph,
  runCapabilityWorkflow: mocks.runCapabilityWorkflow,
  resumeCapabilityWorkflow: mocks.resumeCapabilityWorkflow,
  cancelCapabilityWorkflow: mocks.cancelCapabilityWorkflow,
}))

const plugins = [{
  id: 'builtin-documents', name: 'Documents', version: '1.0.0', description: 'Créer et lire des documents.', scope: 'system', category: 'recipe', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, icon: 'document', slug: 'bob-work-documents', capabilities: ['document.read', 'document.create'], permissions: [{ type: 'file.read' }, { type: 'file.write' }] },
}, {
  id: 'cloud', name: 'Cloud Architect', version: '1.0.0', availableVersion: '1.1.0', description: 'Analyser une architecture cloud.', scope: 'personal', category: 'executable', installState: 'disabled', validationState: 'valid', createdAt: '2026-08-08T08:00:00Z', updatedAt: '2026-08-09T10:00:00Z',
  manifest: { agentic: true, slug: 'cloud-architect', runtime: { python: '>=3.9', cli: true }, instructions: 'Analyser et vérifier.', permissions: [{ type: 'command.execute' }, { type: 'mcp.connect' }], mcpServers: { architecture: { command: 'python3' } }, integrations: [{ provider: 'cloud' }], browserExtensions: [{ id: 'browser' }], hooks: [{ id: 'prepare' }], scheduledTaskTemplates: [{ id: 'review' }], skills: [
    { name: 'architecture-review', displayName: 'Revue d’architecture', description: 'Challenger une architecture avant décision.' },
    { name: 'tradeoff-analysis', displayName: 'Arbitrages', description: 'Comparer les options et leurs compromis.' },
  ], specializedMode: { allowedSkills: ['architecture-review', 'tradeoff-analysis'] }, resources: [
    { kind: 'api-public', label: 'Stooq', optional: false, notes: 'Sans clé' },
    { kind: 'api-key', label: 'Finnhub', optional: true, notes: 'FINNHUB_API_KEY' },
  ], workflows: [{
    document: {
      dsl: '1.0.0',
      namespace: 'bob.work.plugins',
      name: 'weekly-cloud-review',
      version: '1.0.0',
      title: 'Revue cloud hebdomadaire',
      summary: 'Collecter les signaux, analyser l’architecture, préparer un résumé.',
    },
    schedule: { cron: '0 9 * * 1' },
    do: [
      { collect: { set: { phase: 'collect' }, metadata: { description: 'Collecter les signaux' } } },
      { analyze: { set: { phase: 'analyze' }, metadata: { description: 'Analyser l’architecture' } } },
      { summarize: { set: { phase: 'summarize' }, metadata: { description: 'Préparer le résumé' } } },
    ],
  }] },
}, {
  id: 'builtin-ibm-qiskit', name: 'Qiskit', version: '2.0.0', description: 'Concevoir et simuler des circuits quantiques.', scope: 'system', category: 'executable', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, icon: 'qiskit', slug: 'ibm-qiskit', capabilities: ['qiskit.circuit.create', 'qiskit.circuit.validate', 'qiskit.local.simulate', 'qiskit.visualize'] },
}, {
  id: 'builtin-beeai-framework', name: 'BeeAI Framework', version: '1.0.0', description: 'Construire des agents fiables.', scope: 'system', category: 'recipe', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, agentic: true, vendor: 'IBM', productFamily: 'IBM AI', slug: 'ibm-beeai-framework', icon: 'https://avatars.githubusercontent.com/u/178592583?v=4' },
}, {
  id: 'builtin-ibm-agentic-designer', name: 'Designer', version: '1.0.1', description: 'Transformer un besoin en expérience.', scope: 'system', category: 'recipe', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, agentic: true, slug: 'ibm-agentic-designer', icon: 'designer' },
}, {
  id: 'builtin-docling', name: 'Docling', version: '1.0.0', description: 'Convertir des documents en Markdown.', scope: 'system', category: 'executable', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, slug: 'bob-work-docling', icon: 'docling' },
}, {
  id: 'builtin-ica-pptx-ibm', name: 'PowerPoint IBM', version: '1.0.0', description: 'Créer des présentations ICA.', scope: 'system', category: 'executable', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { builtin: true, productFamily: 'ICA', vendor: 'IBM Consulting Advantage', runtimeFamily: 'ica', slug: 'pptx-ibm', icon: 'powerpoint' },
}, {
  id: 'agentic-docling', name: 'Docling', version: '1.0.0', description: 'Convertir des documents en Markdown.', scope: 'personal', category: 'executable', installState: 'installed', validationState: 'valid', createdAt: '', updatedAt: '',
  manifest: { agentic: true, slug: 'docling' },
}]

describe('PluginsView', () => {
  beforeEach(() => {
    mocks.getPlugins.mockResolvedValue(plugins)
    mocks.getCapabilityPacks.mockResolvedValue([])
    mocks.togglePlugin.mockResolvedValue(undefined)
    mocks.getPluginMcpStatus.mockResolvedValue([{ id: 'architecture', name: 'Outils architecture', description: 'Analyse structurée', transport: 'stdio', tools: ['assess_architecture'], configured: true, enabled: true, required: true }])
    mocks.getPluginSkills.mockImplementation((pluginId: string) => Promise.resolve(pluginId === 'cloud' ? [
      { name: 'architecture-review', displayName: 'Revue d’architecture', description: 'Challenger une architecture avant décision.', path: 'skills/architecture-review/SKILL.md', content: 'Toujours challenger le couplage.' },
      { name: 'tradeoff-analysis', displayName: 'Arbitrages', description: 'Comparer les options et leurs compromis.', content: '' },
    ] : []))
    mocks.getPluginResourceStatus.mockImplementation((pluginId: string) => Promise.resolve(pluginId === 'cloud' ? [
      { id: 'api-public-0', label: 'Stooq', kind: 'api-public', optional: false, state: 'ready', message: 'Prêt · API publique, aucune clé requise.', setupHint: null },
      { id: 'api-key-1', label: 'Finnhub', kind: 'api-key', optional: true, state: 'needs_key', message: 'Définissez FINNHUB_API_KEY pour activer cette source.', setupHint: 'Configurez FINNHUB_API_KEY dans Intégrations → APIs', configureTab: 'apis', envKey: 'FINNHUB_API_KEY', configureUrl: 'https://finnhub.io/api/v1/quote' },
    ] : pluginId === 'builtin-documents' ? [
      { id: 'db-sales', label: 'sales', kind: 'database', optional: true, state: 'needs_setup', message: 'Liez une connexion DB.', setupHint: 'Intégrations → DB', configureTab: 'db' },
    ] : []))
    mocks.getPluginPackagePath.mockResolvedValue('/Users/me/.bob/skills/bob-work-documents')
    mocks.getPluginExtensionStatus.mockResolvedValue({
      integrations: [{ provider: 'cloud', name: 'Compte cloud', authType: 'mcp', scopes: ['architecture.read'], state: 'connected', required: true, message: 'Outils MCP actifs.' }],
      browserExtensions: [{ id: 'browser', name: 'Sources cloud', capability: 'browser', state: 'ready', required: false, message: 'Capacité autorisée.' }],
      hooks: [{ id: 'prepare', name: 'Préparation du contexte', event: 'before_task', enabled: true, required: true }],
      scheduledTaskTemplates: [{ id: 'review', name: 'Revue hebdomadaire', instructions: 'Analyse les écarts.', cronOrEvent: 'every week', offlineBehavior: 'run_on_wake', overlapPolicy: 'queue' }],
    })
    mocks.deletePlugin.mockResolvedValue(undefined)
    mocks.validatePlugin.mockResolvedValue({ valid: true, warnings: [], errors: [], riskLevel: 'low' })
    mocks.exportPluginZip.mockResolvedValue(undefined)
    mocks.importPluginZip.mockResolvedValue(plugins[1])
    mocks.testPluginMcp.mockResolvedValue([])
    mocks.listPluginFileResources.mockResolvedValue([])
    mocks.listPluginLinkedDatabases.mockResolvedValue([])
    mocks.getDbConnections.mockResolvedValue([])
    mocks.getSkills.mockResolvedValue([
      { slug: 'architecture-review', name: 'Revue d’architecture', description: 'Challenger une architecture.', content: '', sourcePath: '/Users/me/.bob/skills/architecture-review/SKILL.md', scope: 'global-bob', enabled: true },
      { slug: 'cloud-architect', name: 'Cloud Architect', description: 'Orchestrateur.', content: '', sourcePath: '/Users/me/.bob/skills/cloud-architect/SKILL.md', scope: 'global-bob', enabled: true },
    ])
  })

  it('saves the edited description while preserving the plugin author and scope', async () => {
    const personal = {
      ...plugins[0], id: 'personal-review', name: 'Revue personnelle',
      author: 'Équipe recette', scope: 'project', description: 'Description initiale',
      manifest: { slug: 'personal-review', instructions: 'Relire les changements.', permissions: [], capabilities: ['prompt'] },
    }
    mocks.getPlugins.mockResolvedValue([personal])
    mocks.updatePlugin.mockResolvedValue({ ...personal, version: '1.0.1', description: 'Description mise à jour' })
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Revue personnelle Description initiale/ }))
    const detail = await screen.findByRole('complementary', { name: 'Détails du plugin Revue personnelle' })
    fireEvent.click(within(detail).getByRole('button', { name: 'Modifier' }))
    fireEvent.change(screen.getByLabelText(/Description/), { target: { value: 'Description mise à jour' } })
    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer' }))
    await waitFor(() => expect(mocks.updatePlugin).toHaveBeenCalledWith('personal-review', expect.objectContaining({
      description: 'Description mise à jour', author: 'Équipe recette', scope: 'project',
      manifest: expect.objectContaining({ description: 'Description mise à jour', instructions: 'Relire les changements.' }),
    })))
  })

  it('uses a simple enabled/disabled interface without technical categories', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    expect(await screen.findByText('Documents')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Tous' })).toBeVisible()
    expect(screen.queryByRole('button', { name: 'ICA' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Business' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'IBM' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Activés' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Désactivés' })).toBeVisible()
    expect(screen.queryByText('Recette')).not.toBeInTheDocument()
    expect(screen.queryByText('Exécutable')).not.toBeInTheDocument()
    expect(screen.queryByText('Python')).not.toBeInTheDocument()
    expect(screen.queryByText('CLI')).not.toBeInTheDocument()
  })

  it('groups IBM plugins under an IBM section', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    expect(await screen.findByText('BeeAI Framework')).toBeVisible()
    const ibmSection = screen.getByTestId('plugin-section-ibm')
    expect(within(ibmSection).getByText('BeeAI Framework')).toBeVisible()
    expect(within(ibmSection).getByText('Docling')).toBeVisible()
    expect(screen.getAllByRole('button', { name: /Docling / })).toHaveLength(1)
    expect(within(ibmSection).queryByText('Designer')).not.toBeInTheDocument()
    expect(within(screen.getByTestId('plugin-section-business')).getByText('Designer')).toBeVisible()
    expect(within(screen.getByTestId('plugin-section-builtin')).getByText('Documents')).toBeVisible()
    expect(within(screen.getByTestId('plugin-section-personal')).getByText('Cloud Architect')).toBeVisible()
    expect(screen.queryByTestId('plugin-section-ica')).not.toBeInTheDocument()
    expect(screen.queryByText('PowerPoint IBM')).not.toBeInTheDocument()
  })

  it('keeps ICA SKILL.md packs out of the plugin catalog', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    expect(await screen.findByText('BeeAI Framework')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'ICA' })).not.toBeInTheDocument()
    expect(screen.queryByText('PowerPoint IBM')).not.toBeInTheDocument()
    expect(screen.queryByTestId('plugin-section-ica')).not.toBeInTheDocument()
  })

  it('filters the catalog to IBM products', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    fireEvent.click(await screen.findByRole('button', { name: 'IBM' }))

    expect(screen.getByText('BeeAI Framework')).toBeVisible()
    expect(screen.getByText('Docling')).toBeVisible()
    expect(screen.queryByText('Designer')).not.toBeInTheDocument()
    expect(screen.queryByText('Documents')).not.toBeInTheDocument()
    expect(screen.queryByText('Cloud Architect')).not.toBeInTheDocument()
    expect(screen.queryByText('PowerPoint IBM')).not.toBeInTheDocument()
    expect(screen.getByTestId('plugin-section-ibm')).toBeVisible()
    expect(screen.queryByTestId('plugin-section-business')).not.toBeInTheDocument()
    expect(screen.queryByTestId('plugin-section-builtin')).not.toBeInTheDocument()
  })

  it('filters the catalog to Business professions', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    fireEvent.click(await screen.findByRole('button', { name: 'Business' }))

    expect(screen.getByText('Designer')).toBeVisible()
    expect(screen.getByTestId('plugin-section-business')).toBeVisible()
    expect(screen.queryByText('BeeAI Framework')).not.toBeInTheDocument()
    expect(screen.queryByText('Docling')).not.toBeInTheDocument()
    expect(screen.queryByText('Documents')).not.toBeInTheDocument()
    expect(screen.queryByTestId('plugin-section-ibm')).not.toBeInTheDocument()
    expect(screen.queryByTestId('plugin-section-builtin')).not.toBeInTheDocument()
  })

  it('shows friendly capabilities and permissions when a plugin is selected', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Documents Créer et lire des documents/ }))

    expect(await screen.findByRole('complementary', { name: 'Détails du plugin Documents' })).toBeVisible()
    expect(screen.getByText('Ce plugin peut faire')).toBeVisible()
    expect(screen.getByText('Lire des documents')).toBeVisible()
    expect(screen.getByText('Lire les fichiers que vous avez autorisés')).toBeVisible()
  })

  it('ouvre le dossier du package depuis le détail du plugin', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Documents Créer et lire des documents/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Ouvrir le dossier du plugin' }))

    await waitFor(() => expect(mocks.getPluginPackagePath).toHaveBeenCalledWith('builtin-documents'))
    expect(mocks.openPreviewResource).toHaveBeenCalledWith('/Users/me/.bob/skills/bob-work-documents')
  })

  it('shows one friendly entry when a plugin declares several capabilities from the same product family', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Qiskit Concevoir et simuler des circuits quantiques/ }))

    expect(await screen.findByRole('complementary', { name: 'Détails du plugin Qiskit' })).toBeVisible()
    expect(screen.getAllByText('Utiliser qiskit')).toHaveLength(1)
  })

  it('keeps remote plugin artwork the same size in the list and detail panel', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /BeeAI Framework Construire des agents fiables/ }))

    const detail = await screen.findByRole('complementary', { name: 'Détails du plugin BeeAI Framework' })
    const detailIcon = detail.querySelector('.skill-detail-title .plugin-icon')
    expect(detailIcon).toHaveClass('plugin-icon--md', 'plugin-icon--remote')
    expect(detailIcon).not.toHaveClass('plugin-icon--lg')
  })

  it('ouvre le chat pour créer un plugin, sans wizard ni popup', async () => {
    useAppStore.setState({ builderSession: null })
    render(
      <MemoryRouter initialEntries={['/plugins']}>
        <Routes>
          <Route path="/plugins" element={<PluginsView />} />
          <Route path="/chat" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Assistant guidé' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: '+ Nouveau plugin' }))

    await waitFor(() => {
      const probe = screen.getByTestId('location').textContent ?? ''
      expect(probe.startsWith('/chat|')).toBe(true)
      expect(probe).toContain('plugin_builder')
      expect(probe).not.toContain('initialPrompt')
    })
    expect(useAppStore.getState().builderSession).toMatchObject({ kind: 'plugin_builder', guided: false })
    expect(screen.queryByRole('dialog', { name: 'Nouveau plugin' })).not.toBeInTheDocument()
  })

  it('ouvre le wizard uniquement via Assistant guidé', async () => {
    render(
      <MemoryRouter initialEntries={['/plugins']}>
        <Routes>
          <Route path="/plugins" element={<PluginsView />} />
          <Route path="/plugins/new" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Assistant guidé' }))
    expect(screen.getByTestId('location').textContent).toMatch(/^\/plugins\/new\|/)
  })

  it('toggles a plugin from the list', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Activer le plugin Cloud Architect' }))
    await waitFor(() => expect(mocks.togglePlugin).toHaveBeenCalledWith('cloud', true))
  })

  it('shows MCP tools as an integrated part of an agentic plugin', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))

    expect(await screen.findByText('Outils connectés')).toBeVisible()
    expect(await screen.findByText('Outils architecture')).toBeVisible()
    expect(screen.getByText('Installé · non testé')).toBeVisible()
    expect(screen.getByText('assess architecture')).toBeVisible()
    expect(screen.getByText('Utiliser les outils connectés fournis par ce plugin')).toBeVisible()
    expect(screen.getByText('Sources')).toBeVisible()
    expect(screen.getByText('Finnhub')).toBeVisible()
    expect(screen.getByText(/Clé API manquante/)).toBeVisible()
    expect(screen.queryByText('Non utilisé')).not.toBeInTheDocument()
    expect(screen.queryByText(/· optionnel/)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Configurer dans APIs' })).toBeVisible()
    expect(screen.getByText(/Configurez FINNHUB_API_KEY dans Intégrations → APIs/)).toBeVisible()
  })

  it('shows declared workflows next to the plugin description', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))

    expect(await screen.findByText('Workflows')).toBeVisible()
    expect(screen.getByText('Revue cloud hebdomadaire')).toBeVisible()
    expect(screen.getByText(/Collecter les signaux, analyser/)).toBeVisible()
    expect(screen.getByText('Planifié')).toBeVisible()
    expect(screen.getByText(/Planification : 0 9 \* \* 1/)).toBeVisible()
    expect(screen.getByText(/Open Workflow DSL 1\.0\.0/)).toBeVisible()
    expect(screen.getAllByText(/Collecter les signaux/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Analyser l’architecture/).length).toBeGreaterThan(0)
    expect(screen.getByText('Collect')).toBeVisible()
    expect(screen.getByText('Analyze')).toBeVisible()
  })

  it('shows authenticated connections, browser capability, hooks and schedule templates together', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))

    expect(await screen.findByText('Connexions')).toBeVisible()
    expect(screen.getByText('Compte cloud')).toBeVisible()
    expect(screen.getByText('Connecté')).toBeVisible()
    expect(screen.getByText('Navigateur')).toBeVisible()
    expect(screen.getByText('Sources cloud')).toBeVisible()
    expect(screen.getByText('Actions automatiques')).toBeVisible()
    expect(screen.getByText(/Préparation du contexte/)).toBeVisible()
    expect(screen.getByText('Automatisations')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Planifier' })).toBeVisible()
  })

  it('shows only the current plugin version without manual update controls', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))

    expect(await screen.findByText('Version 1.0.0')).toBeVisible()
    expect(screen.getByText('Version utilisée actuellement')).toBeVisible()
    expect(screen.getByText('Actuelle')).toBeVisible()
    expect(screen.queryByText('Version 1.1.0 disponible')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Mettre à jour' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Voir les changements' })).not.toBeInTheDocument()
  })

  it('keeps plugin scope badges readable and hides staged update state', async () => {
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    const documentsRow = await screen.findByRole('button', { name: /Documents Créer et lire des documents/ })
    expect(documentsRow).toHaveTextContent('Intégré')
    expect(documentsRow).toHaveTextContent('v1.0.0')
    expect(documentsRow).not.toHaveTextContent(/^In…$|In\.\.\./)

    const cloudRow = screen.getByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ })
    expect(cloudRow).not.toHaveTextContent('Mise à jour')
    expect(cloudRow).toHaveTextContent('v1.0.0')
    expect(cloudRow).toHaveTextContent('Personnel')
  })

  it('allows deleting non-builtin plugins from the list', async () => {
    render(<AppDialogProvider><MemoryRouter><PluginsView /></MemoryRouter></AppDialogProvider>)

    expect(await screen.findByText('Cloud Architect')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Supprimer le plugin Cloud Architect' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))
    await waitFor(() => expect(mocks.deletePlugin).toHaveBeenCalledWith('cloud'))
    expect(screen.queryByRole('button', { name: 'Supprimer le plugin Documents' })).not.toBeInTheDocument()
  })

  it('allows deleting non-builtin plugins and protects builtins', async () => {
    render(<AppDialogProvider><MemoryRouter><PluginsView /></MemoryRouter></AppDialogProvider>)

    fireEvent.click(await screen.findByRole('button', { name: /Documents Créer et lire des documents/ }))
    expect(await screen.findByText(/Plugin intégré : désactivation possible/)).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Supprimer' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))
    await waitFor(() => expect(mocks.deletePlugin).toHaveBeenCalledWith('cloud'))
  })

  it('liste les skills du manifeste et ouvre le catalogue Skills', async () => {
    render(
      <MemoryRouter initialEntries={['/plugins']}>
        <Routes>
          <Route path="/plugins" element={<PluginsView />} />
          <Route path="/skills" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))

    expect(await screen.findByRole('heading', { name: 'Skills' })).toBeVisible()
    expect(screen.getByText('Créé le')).toBeVisible()
    expect(screen.getByText('Modifié le')).toBeVisible()
    expect(screen.getByText('Revue d’architecture')).toBeVisible()
    expect(screen.getByText('Challenger une architecture avant décision.')).toBeVisible()
    expect(screen.getByText('Arbitrages')).toBeVisible()
    expect(screen.getAllByText('Inclus dans le plugin').length).toBeGreaterThan(0)
    const viewButtons = await screen.findAllByRole('button', { name: 'Voir le texte' })
    expect(viewButtons.length).toBeGreaterThan(0)
    fireEvent.click(viewButtons[0])
    expect(screen.getByText('Toujours challenger le couplage.')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Masquer le texte' }))
    expect(screen.queryByText('Toujours challenger le couplage.')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Ouvrir dans Skills' }))
    expect(screen.getByTestId('location').textContent).toBe('/skills|{"skillSlug":"architecture-review"}')
  })

  it('montre une erreur de chargement au lieu d’un catalogue vide', async () => {
    mocks.getPlugins.mockRejectedValueOnce(new Error('plugins IPC failed'))
    render(<MemoryRouter><PluginsView /></MemoryRouter>)

    expect(await screen.findByRole('alert')).toHaveTextContent('plugins IPC failed')
    expect(screen.queryByText('Aucun plugin.')).not.toBeInTheDocument()
  })

  it('masque les fichiers ressources sur les plugins intégrés', async () => {
    render(
      <MemoryRouter>
        <AppDialogProvider>
          <PluginsView />
        </AppDialogProvider>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: /Documents Créer et lire des documents/ }))
    expect(await screen.findByText('Ce plugin peut faire')).toBeVisible()
    expect(screen.queryByText('Fichiers ressources')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Ajouter un fichier' })).not.toBeInTheDocument()
  })

  it('uploade, ouvre et supprime un fichier ressource sur un plugin personnel', async () => {
    const uploaded = { id: 'f2', pluginId: 'cloud', fileName: 'notes.pdf', path: '/tmp/notes.pdf', kind: 'pdf', size: 1024, uploadedAt: '2026-08-28T00:00:00Z' }
    vi.mocked(open).mockResolvedValue(['/tmp/notes.pdf'])
    mocks.uploadPluginFileResource.mockResolvedValue(uploaded)
    mocks.listPluginFileResources.mockResolvedValueOnce([]).mockResolvedValue([uploaded])
    mocks.deletePluginFileResource.mockResolvedValue(undefined)
    mocks.openPreviewResource.mockResolvedValue(undefined)
    mocks.revealInFileManager.mockResolvedValue(undefined)
    render(
      <MemoryRouter>
        <AppDialogProvider>
          <PluginsView />
        </AppDialogProvider>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))
    expect(await screen.findByText('Aucun fichier uploadé.')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Ajouter un fichier' }))
    await waitFor(() => expect(mocks.uploadPluginFileResource).toHaveBeenCalledWith('cloud', '/tmp/notes.pdf'))
    expect(await screen.findByText('notes.pdf')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Ouvrir' }))
    expect(mocks.openPreviewResource).toHaveBeenCalledWith('/tmp/notes.pdf')
    fireEvent.click(screen.getByRole('button', { name: 'Afficher dans le Finder' }))
    expect(mocks.revealInFileManager).toHaveBeenCalledWith('/tmp/notes.pdf')
    mocks.listPluginFileResources.mockResolvedValue([])
    fireEvent.click(screen.getByRole('button', { name: 'Retirer' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))
    await waitFor(() => expect(mocks.deletePluginFileResource).toHaveBeenCalledWith('cloud', 'f2'))
  })

  it('conserve les fichiers ressources sans afficher de bases liées sur un plugin personnel', async () => {
    mocks.listPluginFileResources.mockResolvedValue([
      { id: 'f1', pluginId: 'cloud', fileName: 'brief.pdf', path: '/tmp/brief.pdf', kind: 'pdf', size: 2048, uploadedAt: '2026-08-28T00:00:00Z' },
    ])
    mocks.getDbConnections.mockResolvedValue([
      { id: 'db-1', name: 'sales', engine: 'sqlite', config: { filePath: '/tmp/sales.sqlite' }, hasSecret: false, enabled: true, createdAt: '', updatedAt: '' },
    ])
    mocks.linkPluginDatabase.mockResolvedValue([{ connectionId: 'db-1', name: 'sales' }])
    render(
      <MemoryRouter initialEntries={['/plugins']}>
        <AppDialogProvider>
          <Routes>
            <Route path="/plugins" element={<PluginsView />} />
            <Route path="/integrations" element={<LocationProbe />} />
          </Routes>
        </AppDialogProvider>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))
    expect(await screen.findByText('Fichiers ressources')).toBeVisible()
    expect(screen.getByText('brief.pdf')).toBeVisible()
    expect(screen.queryByText('Bases liées')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Configurer dans APIs' })).toBeVisible()
  })

  it('ne propose plus de liaison DB exclusive dans les fiches plugins', async () => {
    mocks.getDbConnections.mockResolvedValue([
      { id: 'db-1', name: 'sales', engine: 'sqlite', config: { filePath: '/tmp/sales.sqlite' }, hasSecret: false, enabled: true, createdAt: '', updatedAt: '' },
    ])
    mocks.linkPluginDatabase.mockResolvedValue([{ connectionId: 'db-1', name: 'sales' }])
    render(
      <MemoryRouter>
        <AppDialogProvider>
          <PluginsView />
        </AppDialogProvider>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: /Cloud Architect Analyser une architecture cloud/ }))
    expect(await screen.findByText('Fichiers ressources')).toBeVisible()
    expect(screen.queryByTestId('plugin-linked-databases')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Lier' })).not.toBeInTheDocument()
    expect(mocks.listPluginLinkedDatabases).not.toHaveBeenCalled()
  })

  it('affiche les packs agentiques installés et leur provenance', async () => {
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1,
      packId: 'everything-claude-code',
      packVersion: '2.2.2',
      source: 'github:affaan-m/everything-claude-code@v2.2.2',
      resolvedRef: 'https://github.com/affaan-m/everything-claude-code.git@v2.2.2',
      commit: '934195f955cf0da847d59fcd6f68856bce112d8b',
      installedAt: '2026-09-20T00:00:00Z',
      profile: 'core',
      adapter: 'ecc',
      enabled: true,
      components: [
        { id: 'everything-claude-code/review', kind: 'agent', name: 'Review', description: 'Audits code quality', sourcePath: 'agents/review.md', compatibility: { level: 'adapted', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } },
        { id: 'everything-claude-code/review-flow', kind: 'workflow', name: 'Review flow', description: 'Approval workflow', sourcePath: 'workflows/review.yaml', compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } },
      ],
      files: [],
      projections: [],
    }])
    render(<MemoryRouter><AppDialogProvider><PluginsView /></AppDialogProvider></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'Packs agentiques' }))
    expect(await screen.findByText(/everything-claude-code/)).toBeVisible()
    expect(screen.getByText(/934195f955/)).toBeVisible()
    expect(screen.getByRole('button', { name: 'Vérifier' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Voir les détails' }))
    expect(screen.getByRole('region', { name: 'Agents' })).toBeVisible()
    expect(screen.getByText('@agent:everything-claude-code/review')).toBeVisible()
    expect(screen.getByText(/Compatibilité adapted/)).toBeVisible()
    const componentSearch = screen.getByRole('textbox', { name: 'Rechercher un composant…' })
    fireEvent.change(componentSearch, { target: { value: 'flow' } })
    expect(screen.queryByText('@agent:everything-claude-code/review')).not.toBeInTheDocument()
    expect(screen.getByText('@workflow:everything-claude-code/review-flow')).toBeVisible()
    fireEvent.change(componentSearch, { target: { value: 'quality' } })
    expect(screen.getByText('@agent:everything-claude-code/review')).toBeVisible()
    expect(screen.queryByText('@workflow:everything-claude-code/review-flow')).not.toBeInTheDocument()
  })

  it('ouvre une vue de graphe en lecture seule pour un workflow compatible', async () => {
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1, packId: 'demo', packVersion: '1.0.0', source: 'local', resolvedRef: '/tmp/demo', installedAt: '', profile: 'core', adapter: 'agent-plugins-v1', enabled: true,
      components: [{ id: 'demo/flow', kind: 'workflow', name: 'Flow', description: '', sourcePath: 'workflows/flow.yaml', compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } }], files: [], projections: [],
    }])
    mocks.getCapabilityWorkflowGraph.mockResolvedValue({
      id: 'demo/flow', packId: 'demo', version: '1.0.0', dslVersion: '1.0.3', validatorVersion: 'test',
      nodes: [{ id: 'first', kind: 'set', config: {}, maxAttempts: 1 }, { id: 'second', kind: 'approval', config: {}, maxAttempts: 1 }],
      edges: [{ from: 'first', to: 'second' }], triggers: [], compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] },
    })
    mocks.runCapabilityWorkflow.mockResolvedValue({ id: 'run-1', workflowId: 'demo/flow', workflowVersion: '1.0.0', state: 'completed', input: {}, context: {}, output: {}, nextNode: 2, steps: [{ nodeId: 'first', attempt: 1, state: 'completed', startedAt: '', completedAt: '' }], createdAt: '', updatedAt: '' })
    render(<MemoryRouter><AppDialogProvider><PluginsView /></AppDialogProvider></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'Packs agentiques' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Voir les détails' }))
    fireEvent.click(screen.getByRole('button', { name: 'Voir le graphe' }))
    expect(await screen.findByLabelText('Graphe demo/flow')).toBeVisible()
    expect(screen.getByText('first')).toBeVisible()
    expect(screen.getByText('second')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Exécuter' }))
    expect(await screen.findByText('Exécution : completed')).toBeVisible()
  })

  it('met à jour un pack depuis le parcours principal de l’interface', async () => {
    const installed = {
      schemaVersion: 1, packId: 'demo', packVersion: '1.0.0', source: '/tmp/demo', resolvedRef: '/tmp/demo', commit: 'old', installedAt: '', profile: 'core', adapter: 'agent-skills', enabled: true,
      components: [{ id: 'demo/skill', kind: 'skill', name: 'Skill', description: '', sourcePath: 'SKILL.md', compatibility: { level: 'native', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } }], files: [], projections: [],
    }
    mocks.getCapabilityPacks.mockResolvedValue([installed])
    mocks.planCapabilityPackUpgrade.mockResolvedValue({
      operation: 'install', destination: '/tmp/home/packs/demo/1.1.0', fileCount: 1, totalBytes: 10,
      executableFiles: [], sensitivePermissions: [], selectedComponentCount: 1, excludedComponentCount: 0, dryRun: true,
      pack: { schemaVersion: '1.0', id: 'demo', name: 'Demo', version: '1.1.0', description: '', adapter: 'agent-skills', source: { requested: '/tmp/demo', resolvedRef: '/tmp/demo', commit: 'new' }, components: installed.components, dependencies: [], permissions: [], warnings: [], metadata: {} },
    })
    mocks.upgradeCapabilityPack.mockResolvedValue({ ...installed, packVersion: '1.1.0', commit: 'new' })
    render(<MemoryRouter><AppDialogProvider><PluginsView /></AppDialogProvider></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'Packs agentiques' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Mettre à jour' }))
    await waitFor(() => expect(mocks.upgradeCapabilityPack).toHaveBeenCalledWith('demo', false))
    expect(await screen.findByText('demo a été mis à jour vers 1.1.0.')).toBeVisible()
  })

  it('exige une action visible avant de reprendre un workflow en attente', async () => {
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1, packId: 'demo', packVersion: '1.0.0', source: 'local', resolvedRef: '/tmp/demo', installedAt: '', profile: 'core', adapter: 'agent-plugins-v1', enabled: true,
      components: [{ id: 'demo/approval', kind: 'workflow', name: 'Approval', description: '', sourcePath: 'workflows/approval.yaml', compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } }], files: [], projections: [],
    }])
    mocks.getCapabilityWorkflowGraph.mockResolvedValue({
      id: 'demo/approval', packId: 'demo', version: '1.0.0', dslVersion: '1.0.0', validatorVersion: 'test',
      nodes: [{ id: 'approve', kind: 'approval', config: {}, maxAttempts: 1 }], edges: [], triggers: [], compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] },
    })
    mocks.runCapabilityWorkflow.mockResolvedValue({ id: 'run-approval', workflowId: 'demo/approval', workflowVersion: '1.0.0', state: 'waiting_approval', input: {}, context: {}, nextNode: 0, steps: [{ nodeId: 'approve', attempt: 1, state: 'waiting_approval', startedAt: '' }], createdAt: '', updatedAt: '' })
    mocks.resumeCapabilityWorkflow.mockResolvedValue({ id: 'run-approval', workflowId: 'demo/approval', workflowVersion: '1.0.0', state: 'completed', input: {}, context: {}, output: {}, nextNode: 1, steps: [{ nodeId: 'approve', attempt: 1, state: 'waiting_approval', startedAt: '' }], createdAt: '', updatedAt: '' })
    render(<MemoryRouter><AppDialogProvider><PluginsView /></AppDialogProvider></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'Packs agentiques' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Voir les détails' }))
    fireEvent.click(screen.getByRole('button', { name: 'Voir le graphe' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Exécuter' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Approuver et reprendre' }))
    await waitFor(() => expect(mocks.resumeCapabilityWorkflow).toHaveBeenCalledWith('run-approval', true))
    expect(await screen.findByText('Exécution : completed')).toBeVisible()
  })
})
