import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppSettings } from '@bob-work/shared-types'
import { I18nProvider } from '../i18n'
import { AppDialogProvider } from '../components/AppDialog'
import SettingsView from './SettingsView'

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(res => { resolve = res })
  return { promise, resolve }
}

const mocks = vi.hoisted(() => ({
  getSettings: vi.fn(),
  peekCachedSettings: vi.fn(() => null as AppSettings | null),
  getBobAuthSnapshot: vi.fn(),
  hasSessionSecret: vi.fn(),
  getBobProfile: vi.fn(),
  getUsageStatus: vi.fn(),
  getBobalytics: vi.fn(),
  exportBobalytics: vi.fn(),
  getPermissionGrants: vi.fn(),
  getNotificationAuthState: vi.fn(),
  getMicrophoneAuthorizationState: vi.fn(),
  getSpeechRecognitionAuthorizationState: vi.fn(),
  requestMicrophonePermission: vi.fn(),
  requestVoiceDictationPermission: vi.fn(),
  requestAccessibilityPermission: vi.fn(),
  requestChromeAutomationPermission: vi.fn(),
  getRemoteControlStatus: vi.fn(),
  getMcpServers: vi.fn(),
  testMcpServer: vi.fn(),
  getRuntimeStorage: vi.fn(),
  getMemories: vi.fn(),
  getProjects: vi.fn(),
  createMemory: vi.fn(),
  forgetMemory: vi.fn(),
  updateSettings: vi.fn(),
  getArchivedConversations: vi.fn(),
  getConversations: vi.fn(),
  updateConversation: vi.fn(),
  deleteConversation: vi.fn(),
  getOrcaCliStatus: vi.fn(),
  installBobShell: vi.fn(),
  getBobInstallationStatus: vi.fn(),
  rollbackBobShell: vi.fn(),
  uninstallBobShell: vi.fn(),
  setSessionSecret: vi.fn(),
  clearSessionSecret: vi.fn(),
  testIcaPrediction: vi.fn(),
  getIcaStatus: vi.fn(),
  getIcaUsage: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}))

vi.mock('@tauri-apps/plugin-shell', () => ({
  open: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
  save: vi.fn(),
}))

vi.mock('../lib/ipc', () => ({
  DEFAULT_APP_SETTINGS: {
    theme: 'system',
    language: 'fr',
    defaultMode: 'agent',
    sidebarWidth: 260,
    inspectorWidth: 340,
    sidebarVisible: true,
    inspectorVisible: true,
    fontSize: 15,
    reducedMotion: false,
    permissionPolicy: 'ask_for_important',
    launchAtLogin: false,
    menuBarEnabled: true,
    globalInstructions: '',
    maxCost: 0,
    mcpEnabled: true,
    subagentsEnabled: true,
    webEnabled: true,
    notificationsEnabled: true,
    notifyTaskComplete: true,
    voiceOnDevice: true,
    retainAudioRecordings: false,
    taskRetentionDays: 30,
    telemetryEnabled: false,
    computerUseEnabled: false,
    chromeControlEnabled: false,
    sandboxMode: false,
    crossConversationContext: false,
    persistentMemoryEnabled: false,
    persistentMemoryEngine: 'local',
    remoteControlEnabled: false,
    autoCondenseEnabled: true,
    autoCondenseThreshold: 0.85,
    agentProvider: 'bob',
    icaApiUrl: 'https://api.servicesessentials.ibm.com/v1',
    icaDefaultModel: '',
    icaReasoningEffort: 'medium',
    icaKnownModels: [],
    icaVerifiedUrl: '',
  },
  getTelegramRemoteStatus: vi.fn().mockResolvedValue({ enabled: false, tokenConfigured: false, state: 'disabled' }),
  getSettings: mocks.getSettings,
  peekCachedSettings: mocks.peekCachedSettings,
  getBobConnectionStatus: vi.fn().mockResolvedValue({ native: { state: 'authenticated', sharedStorage: 'ibm_encrypted_shared', loginSupported: true, logoutTransport: 'native_terminal' }, automationReady: false, automationSource: 'none' }),
  connectBobNative: vi.fn(), cancelBobNativeLogin: vi.fn(), disconnectBobNative: vi.fn(),
  getBobAuthSnapshot: mocks.getBobAuthSnapshot,
  hasSessionSecret: mocks.hasSessionSecret,
  getBobProfile: mocks.getBobProfile,
  getUsageStatus: mocks.getUsageStatus,
  getBobalytics: mocks.getBobalytics,
  exportBobalytics: mocks.exportBobalytics,
  getPermissionGrants: mocks.getPermissionGrants,
  getNotificationAuthState: mocks.getNotificationAuthState,
  getMicrophoneAuthorizationState: mocks.getMicrophoneAuthorizationState,
  getSpeechRecognitionAuthorizationState: mocks.getSpeechRecognitionAuthorizationState,
  updateSettings: mocks.updateSettings,
  revokePermissionGrant: vi.fn(),
  importConversations: vi.fn(),
  importConversationsFromBackup: vi.fn(),
  exportConversations: vi.fn(),
  getArchivedConversations: mocks.getArchivedConversations,
  getConversations: mocks.getConversations,
  updateConversation: mocks.updateConversation,
  deleteConversation: mocks.deleteConversation,
  openMacosPrivacyPane: vi.fn(),
  getChromeControlStatus: vi.fn().mockResolvedValue({
    chromeInstalled: true,
    mcpConfigured: true,
    mcpEnabled: true,
    automation: 'granted',
    automationMessage: 'ok',
    appName: 'Bob Work',
  }),
  getComputerUseStatus: vi.fn().mockResolvedValue({
    mcpConfigured: true,
    mcpEnabled: true,
    accessibility: 'granted',
    accessibilityMessage: 'ok',
  }),
  getOrcaCliStatus: mocks.getOrcaCliStatus,
  testMcpServer: mocks.testMcpServer,
  isNotificationAuthGranted: (state: string) => state === 'authorized' || state === 'provisional' || state === 'ephemeral',
  requestNotificationAuthorization: vi.fn(),
  requestMicrophonePermission: mocks.requestMicrophonePermission,
  requestVoiceDictationPermission: mocks.requestVoiceDictationPermission,
  getRemoteControlStatus: mocks.getRemoteControlStatus,
  getMcpServers: mocks.getMcpServers,
  getMovesSnapshot: vi.fn().mockResolvedValue({
    settings: {
      enabled: false,
      instructions: '',
      autonomy: 'suggest',
      includeTasks: true,
      includeProjects: true,
      includeConversations: false,
      includeMemory: false,
      includeIntegrations: true,
      projectIds: [],
      dailyEvaluationLimit: 8,
      dailyMoveLimit: 6,
      minimumConfidence: 0.75,
      quietHoursEnabled: true,
      quietStartHour: 22,
      quietEndHour: 8,
      timezone: 'UTC',
      notifications: true,
      remindersEnabled: true,
      approvalReminderMinutes: 15,
      blockerReminderMinutes: 60,
      reminderDailyLimit: 4,
      projectIdeasEnabled: true,
      tipDailyLimit: 2,
      cloudAlwaysOnOptIn: false,
      revision: 0,
    },
    cloudAlwaysOnAvailable: false,
    telemetryToday: {
      day: '2026-03-16',
      quietEvaluations: 0,
      proposals: 0,
      tips: 0,
      digests: 0,
      silences: 0,
    },
  }),
  saveMovesSettings: vi.fn(),
  restartRemoteControl: vi.fn(),
  requestAccessibilityPermission: mocks.requestAccessibilityPermission,
  requestChromeAutomationPermission: mocks.requestChromeAutomationPermission,
  installBobShell: mocks.installBobShell,
  getBobInstallationStatus: mocks.getBobInstallationStatus,
  rollbackBobShell: mocks.rollbackBobShell,
  uninstallBobShell: mocks.uninstallBobShell,
  getAppInfo: vi.fn().mockResolvedValue({ appName: 'Bob Work', appVersion: '0.1.9', buildId: 'D-test-build', buildTimestampMs: 1798540200000, tauriVersion: '2.x', os: 'macos', arch: 'aarch64', dataDir: '/tmp', logDir: '/tmp' }),
  openDataDir: vi.fn(),
  exportDiagnostics: vi.fn(),
  purgeAppCache: vi.fn(),
  listDatabaseBackups: vi.fn().mockResolvedValue([]),
  createDatabaseBackup: vi.fn(),
  restoreDatabaseBackup: vi.fn(),
  getRuntimeStorage: mocks.getRuntimeStorage,
  getRuntimeInstallationPlan: vi.fn(),
  installExternalRuntime: vi.fn(),
  removeExternalRuntime: vi.fn(),
  cancelRuntimeProcess: vi.fn(),
  getMemories: mocks.getMemories,
  getProjects: mocks.getProjects,
  createMemory: mocks.createMemory,
  forgetMemory: mocks.forgetMemory,
  setSessionSecret: mocks.setSessionSecret,
  clearSessionSecret: mocks.clearSessionSecret,
  testIcaPrediction: mocks.testIcaPrediction,
  getIcaStatus: mocks.getIcaStatus,
  getIcaUsage: mocks.getIcaUsage,
}))

vi.mock('../services/BobAuthService', async () => {
  const actual = await vi.importActual<typeof import('../services/BobAuthService')>('../services/BobAuthService')
  return {
    ...actual,
    bobAuthService: {
      setSessionApiKey: vi.fn(),
      clearSessionApiKey: vi.fn(),
    },
  }
})

const settings: AppSettings = {
  theme: 'system',
  language: 'fr',
  defaultMode: 'agent',
  sidebarWidth: 260,
  inspectorWidth: 340,
  sidebarVisible: true,
  inspectorVisible: true,
  fontSize: 15,
  reducedMotion: false,
  permissionPolicy: 'ask_for_important',
  launchAtLogin: false,
  menuBarEnabled: true,
  globalInstructions: '',
  maxCost: 0,
  mcpEnabled: true,
  subagentsEnabled: true,
  webEnabled: true,
  notificationsEnabled: true,
  notifyTaskComplete: true,
  voiceOnDevice: true,
  retainAudioRecordings: false,
  taskRetentionDays: 30,
  telemetryEnabled: false,
  computerUseEnabled: false,
  chromeControlEnabled: false,
  sandboxMode: false,
  crossConversationContext: false,
  persistentMemoryEnabled: false,
  persistentMemoryEngine: 'local',
  remoteControlEnabled: false,
  autoCondenseEnabled: true,
  autoCondenseThreshold: 0.85,
  agentProvider: 'bob',
  icaApiUrl: 'https://api.servicesessentials.ibm.com/v1',
  icaEndpointKind: 'ica',
  icaProfiles: {},
  icaDefaultModel: '',
  icaReasoningEffort: 'medium',
  icaKnownModels: [],
  icaVerifiedUrl: '',
}

function renderSettings(state?: { tab?: string }) {
  return render(
    <I18nProvider>
      <AppDialogProvider>
        <MemoryRouter
          initialEntries={[{ pathname: '/settings', state }]}

        >
          <SettingsView />
        </MemoryRouter>
      </AppDialogProvider>
    </I18nProvider>,
  )
}

describe('SettingsView progressive loading', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    delete (globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__
    mocks.peekCachedSettings.mockReturnValue(null)
    mocks.getBobInstallationStatus.mockResolvedValue({
      packageName: '@ibm/bob', installedVersion: '2.0.0', availableVersion: '2.2.0',
      updateAvailable: true, rollbackAvailable: false, managed: true, canManage: true,
      previousVersion: null, checkedAt: '2026-12-29T10:00:00Z', error: null,
    })
    mocks.rollbackBobShell.mockResolvedValue(true)
    mocks.getSettings.mockResolvedValue(settings)
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: true,
      path: '/usr/local/bin/bob',
      version: '2.0.0',
      authenticated: true,
      authenticationMethod: 'sso_session_detected',
    })
    mocks.hasSessionSecret.mockResolvedValue(false)
    mocks.getIcaStatus.mockResolvedValue({
      ready: false,
      keyPresent: false,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: '',
      reasoningEffort: 'medium',
      models: [],
      verifiedUrl: '',
      modelWindows: {},
    })
    mocks.getIcaUsage.mockResolvedValue({
      available: false,
      promptTokens: 0,
      completionTokens: 0,
      totalTokens: 0,
      requests: 0,
      byModel: {},
      message: '',
    })
    mocks.getBobProfile.mockResolvedValue(null)
    mocks.getUsageStatus.mockResolvedValue({ available: false, message: 'Indisponible' })
    mocks.getRemoteControlStatus.mockResolvedValue({
      enabled: true,
      state: 'ready',
      publicUrl: 'https://bob.trycloudflare.com',
      connectionUrl: 'https://very-long-subdomain-for-overflow-regression.trycloudflare.com/#token=abcdefghijklmnopqrstuvwxyz0123456789-ABCDEFGHIJKLMNOPQRSTUVWXYZ',
    })
    mocks.getMcpServers.mockResolvedValue([])
    mocks.testMcpServer.mockResolvedValue({ id: 'mcp', name: 'mcp', ok: true, message: '', tools: [] })
    mocks.getBobalytics.mockResolvedValue({
      generatedAt: '',
      greetingName: 'Anis',
      scope: 'workspace',
      rangeDays: 30,
      source: 'local',
      seats: 1,
      today: {
        tasksToday: 3,
        streakDays: 2,
        momentum: 'Keep the rhythm.',
        weeklyRhythm: ['S', 'M', 'T', 'W', 'T', 'F', 'S'].map(day => ({ day, label: day, value: 0 })),
      },
      kpis: { avgDailyUsers: 1, seats: 1, adoptionPct: 100, bobcoins: 104.2 },
      patterns: {
        activityDays: 2,
        headline: '2 days with task activity',
        body: '',
        reachHeadline: 'Reach is ahead of habit.',
        reachBody: '',
        bobUsers: 1,
        bobUsersPct: 100,
        typicalDayActive: 1,
        typicalDayPct: 100,
        usageFrequency: { weekly: 1, light: 0, inactive: 0 },
        recordedSpend: 104.2,
        insight: 'Bob appears in 10% of committed lines this month',
        teams: [],
      },
    })
    mocks.getPermissionGrants.mockResolvedValue([])
    mocks.getNotificationAuthState.mockResolvedValue('authorized')
    mocks.getMicrophoneAuthorizationState.mockResolvedValue('authorized')
    mocks.getSpeechRecognitionAuthorizationState.mockResolvedValue('authorized')
    mocks.requestMicrophonePermission.mockResolvedValue('authorized')
    mocks.requestVoiceDictationPermission.mockResolvedValue({ microphone: 'authorized', speechRecognition: 'authorized' })
    mocks.requestAccessibilityPermission.mockResolvedValue(true)
    mocks.requestChromeAutomationPermission.mockResolvedValue('granted')
    mocks.updateSettings.mockResolvedValue(undefined)
    mocks.getOrcaCliStatus.mockResolvedValue({
      installed: false,
      path: null,
      supportsSkillsGet: false,
      message: 'Orca CLI not found.',
    })
    mocks.getRuntimeStorage.mockResolvedValue({
      coreBytes: 0,
      sharedBytes: 0,
      externalBytes: 0,
      privateBytes: 0,
      artifactBytes: 0,
      cacheBytes: 0,
      activeProcesses: [],
      runtimes: [],
    })
    mocks.getMemories.mockResolvedValue([])
    mocks.getProjects.mockResolvedValue([])
    mocks.createMemory.mockResolvedValue({})
    mocks.forgetMemory.mockResolvedValue(undefined)
    mocks.getArchivedConversations.mockResolvedValue([])
    mocks.getConversations.mockResolvedValue([])
    mocks.updateConversation.mockResolvedValue(undefined)
    mocks.deleteConversation.mockResolvedValue(undefined)
  })

  it('hides unsupported agent configuration tabs for a targeted release', async () => {
    ;(globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__ = 'custom'
    renderSettings()

    expect(screen.queryByRole('button', { name: 'IBM Bob Shell' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Modèles · ICA / Ollama / Custom' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'API LLM personnalisée' })).toBeVisible()
  })

  it('place Apparence et langue juste après Général', () => {
    renderSettings()
    const navigation = screen.getByRole('navigation')
    const labels = Array.from(navigation.querySelectorAll('button')).map(button => button.textContent)
    expect(labels.indexOf('Apparence et langue')).toBe(labels.indexOf('Général') + 1)
  })

  it('affiche les conversations archivées et permet de les restaurer', async () => {
    mocks.getArchivedConversations.mockResolvedValue([{
      id: 'archived-1',
      title: 'Conversation archivée',
      type: 'chat',
      businessMode: 'agent',
      bobMode: 'agent',
      date: '2026-09-08T10:30:00Z',
      pinned: false,
      localOnly: true,
      archived: true,
    }])
    renderSettings({ tab: 'data' })

    expect(await screen.findByRole('heading', { name: 'Conversations archivées' })).toBeVisible()
    expect(await screen.findByText('Conversation archivée')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Restaurer' }))

    await waitFor(() => expect(mocks.updateConversation).toHaveBeenCalledWith('archived-1', { archived: false }))
    expect(screen.queryByText('Conversation archivée')).not.toBeInTheDocument()
  })

  it('permet de supprimer définitivement une conversation archivée', async () => {
    mocks.getArchivedConversations.mockResolvedValue([{
      id: 'archived-1',
      title: 'Conversation archivée',
      type: 'chat',
      businessMode: 'agent',
      bobMode: 'agent',
      date: '2026-09-08T10:30:00Z',
      pinned: false,
      localOnly: true,
      archived: true,
    }])
    renderSettings({ tab: 'data' })

    fireEvent.click(await screen.findByRole('button', { name: 'Supprimer définitivement Conversation archivée' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer' }))

    await waitFor(() => expect(mocks.deleteConversation).toHaveBeenCalledWith('archived-1'))
    expect(screen.queryByText('Conversation archivée')).not.toBeInTheDocument()
  })

  it('permet de supprimer définitivement toutes les conversations avec confirmation', async () => {
    mocks.getConversations.mockResolvedValue([{
      id: 'active-1',
      title: 'Conversation active',
      type: 'chat',
      businessMode: 'agent',
      bobMode: 'agent',
      date: '2026-09-08T10:30:00Z',
      pinned: false,
      localOnly: true,
      archived: false,
    }])
    mocks.getArchivedConversations.mockResolvedValue([{
      id: 'archived-1',
      title: 'Conversation archivée',
      type: 'chat',
      businessMode: 'agent',
      bobMode: 'agent',
      date: '2026-09-08T10:30:00Z',
      pinned: false,
      localOnly: true,
      archived: true,
    }])
    renderSettings({ tab: 'data' })

    expect(await screen.findByRole('heading', { name: 'Supprimer toutes les conversations' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Supprimer toutes les conversations' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Supprimer toutes les conversations' }))

    await waitFor(() => {
      expect(mocks.getConversations).toHaveBeenCalled()
      expect(mocks.deleteConversation).toHaveBeenCalledWith('active-1')
      expect(mocks.deleteConversation).toHaveBeenCalledWith('archived-1')
    })
  })

  it('manages native persistent memory from its own settings section', async () => {
    mocks.getProjects.mockResolvedValue([{ id: 'p1', name: 'Projet Alpha' }])
    mocks.getMemories.mockResolvedValue([{
      id: 'm1', scope: 'user', content: 'Répondre en français', createdAt: '2026-09-05', updatedAt: '2026-09-05',
    }])
    renderSettings({ tab: 'memory' })

    expect(await screen.findByRole('heading', { name: 'Mémoire persistante', level: 1 })).toBeVisible()
    expect(screen.getByText('Répondre en français')).toBeVisible()
    expect(screen.getByText('Local · intégré')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Oublier' }))
    await waitFor(() => expect(mocks.forgetMemory).toHaveBeenCalledWith('m1'))
    await waitFor(() => expect(screen.queryByText('Répondre en français')).not.toBeInTheDocument())
  })

  it('opens runtimes in a dedicated settings section', async () => {
    renderSettings({ tab: 'runtimes' })

    expect(await screen.findByRole('heading', { name: 'Runtimes', level: 1 })).toBeVisible()
    expect(screen.getByText('Runtimes externes à Bob Work')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Runtimes' })).toHaveClass('active')
    expect(mocks.getRuntimeStorage).toHaveBeenCalledTimes(1)
  })

  it('does not probe Orca when opening settings on the default tab', async () => {
    renderSettings()
    expect(await screen.findByRole('heading', { name: 'Général', level: 1 })).toBeVisible()
    expect(mocks.getOrcaCliStatus).not.toHaveBeenCalled()
  })

  it('shows the current app version prominently in General settings', async () => {
    renderSettings({ tab: 'general' })
    expect(await screen.findByTestId('settings-app-version')).toHaveTextContent('0.1.9')
    expect(screen.getByText('Version actuelle')).toBeVisible()
    expect(screen.getByTestId('settings-build-info')).toHaveTextContent('D-test-build')
    expect(screen.getByTestId('settings-build-info')).toHaveTextContent('Compilé le')
    expect(screen.queryByRole('heading', { name: 'Proactivité de Bot' })).not.toBeInTheDocument()
    expect(screen.queryByText('Activer la proactivité de Bot')).not.toBeInTheDocument()
  })

  it('detects the Orca CLI from the permissions tab without treating it as opening the app', async () => {
    mocks.getOrcaCliStatus.mockResolvedValue({
      installed: true,
      path: '/opt/homebrew/bin/orca',
      supportsSkillsGet: true,
      message: 'Orca CLI detected.',
    })
    renderSettings({ tab: 'permissions' })

    expect(await screen.findByText('/opt/homebrew/bin/orca')).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Orca CLI (skills intégrés)' })).toBeVisible()
    expect(mocks.getOrcaCliStatus).toHaveBeenCalled()
  })

  it('redirects the legacy Access & control tab to Access & permissions', async () => {
    renderSettings({ tab: 'extensions' })
    expect(await screen.findByRole('heading', { name: 'Accès & permissions', level: 1 })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Accès & permissions' })).toHaveClass('active')
    expect(screen.queryByRole('button', { name: 'Accès et contrôle' })).not.toBeInTheDocument()
  })

  it('shows the copyable Cloudflare link when remote control is enabled', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, remoteControlEnabled: true })
    renderSettings({ tab: 'remote' })

    expect(await screen.findByText('https://very-long-subdomain-for-overflow-regression.trycloudflare.com/#token=abcdefghijklmnopqrstuvwxyz0123456789-ABCDEFGHIJKLMNOPQRSTUVWXYZ')).toBeVisible()
    expect(screen.getByLabelText('Lien sécurisé Bob Mobile')).toHaveAttribute('tabindex', '0')
    expect(screen.getByRole('button', { name: 'Copier le lien' })).toBeVisible()
    const pairingQr = screen.getByLabelText(/ QR$/)
    expect(pairingQr.tagName.toLowerCase()).toBe('svg')
    expect(pairingQr.querySelector('path')).not.toBeNull()
    expect(pairingQr.querySelector('image')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Arrêter' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Recréer le lien' })).not.toBeInTheDocument()
    expect(screen.queryByText('API accessible depuis Internet')).not.toBeInTheDocument()
  })

  it('does not expose the link before Cloudflare has published a URL', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, remoteControlEnabled: true })
    mocks.getRemoteControlStatus.mockResolvedValue({
      enabled: true,
      state: 'verifying',
      publicUrl: 'https://bob.trycloudflare.com',
      connectionUrl: null,
    })
    renderSettings({ tab: 'remote' })

    expect(await screen.findByRole('status')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Arrêter' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Copier le lien' })).not.toBeInTheDocument()
    expect(screen.queryByText('Vérification de l’API via Cloudflare…')).not.toBeInTheDocument()
    expect(screen.queryByText(/15\s*s/)).not.toBeInTheDocument()
  })

  it('keeps the link hidden while the public API is still being verified', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, remoteControlEnabled: true })
    mocks.getRemoteControlStatus.mockResolvedValue({
      enabled: true,
      state: 'verifying',
      publicUrl: 'https://bob.trycloudflare.com',
      connectionUrl: 'https://bob.trycloudflare.com/#token=pending-verification-token',
    })
    renderSettings({ tab: 'remote' })

    expect(await screen.findByRole('status')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Copier le lien' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Arrêter' })).not.toBeInTheDocument()
  })

  it('does not call the remote control disabled while the toggle is on', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, remoteControlEnabled: true })
    mocks.getRemoteControlStatus.mockResolvedValue({
      enabled: false,
      state: 'disabled',
      publicUrl: null,
      connectionUrl: null,
    })
    renderSettings({ tab: 'remote' })

    expect(await screen.findByRole('status')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Arrêter' })).not.toBeInTheDocument()
    expect(screen.queryByText('Télécommande désactivée')).not.toBeInTheDocument()
    expect(screen.queryByText(/Création du lien sécurisé/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Recréer le lien' })).not.toBeInTheDocument()
  })

  it('shows a loader again after disabling then enabling remote control', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, remoteControlEnabled: true })
    mocks.updateSettings.mockImplementation(async (next: AppSettings) => {
      mocks.getSettings.mockResolvedValue(next)
    })
    renderSettings({ tab: 'remote' })
    expect(await screen.findByRole('button', { name: 'Copier le lien' })).toBeVisible()

    fireEvent.click(screen.getByRole('checkbox', { name: /Activer la télécommande/ }))
    expect(screen.queryByRole('button', { name: 'Copier le lien' })).not.toBeInTheDocument()

    mocks.getRemoteControlStatus.mockResolvedValue({
      enabled: false,
      state: 'disabled',
      publicUrl: null,
      connectionUrl: null,
    })
    fireEvent.click(screen.getByRole('checkbox', { name: /Activer la télécommande/ }))

    expect(await screen.findByRole('status')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Copier le lien' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Arrêter' })).not.toBeInTheDocument()
  })

  it('hides the remote MCP gateway until that surface is ready', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, mcpGatewayEnabled: true, mcpGatewayTools: [] })
    mocks.getMcpServers.mockResolvedValue([{
      name: 'local-files', transport: 'stdio', commandOrUrl: '/usr/bin/node', args: [], enabled: true, status: 'configured', raw: {},
    }])
    mocks.testMcpServer.mockResolvedValue({ id: 'local-files', name: 'local-files', ok: true, message: '', tools: ['read_file', 'write_file'] })
    renderSettings({ tab: 'remote' })

    expect(await screen.findByRole('heading', { name: 'Télécommande', level: 1 })).toBeVisible()
    expect(screen.queryByRole('heading', { name: 'Passerelle MCP distante' })).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: 'read_file' })).not.toBeInTheDocument()
  })

  it('hides the SSH servers settings tab', async () => {
    renderSettings()
    expect(await screen.findByRole('heading', { name: 'Général', level: 1 })).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Serveurs SSH' })).not.toBeInTheDocument()
  })

  it('shows preference toggles immediately even before settings IPC resolves', async () => {
    const pending = deferred<AppSettings>()
    mocks.getSettings.mockReturnValue(pending.promise)

    renderSettings()

    expect(screen.getByRole('heading', { name: 'Réglages' })).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Général' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'IBM Bob Shell' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Modèles · ICA / Ollama / Custom' })).toBeVisible()
    expect(screen.getByText('Lancer à l’ouverture de session')).toBeVisible()
    expect(screen.getByText('Icône de barre des menus')).toBeVisible()
    expect(screen.queryByText('Chargement des réglages…')).not.toBeInTheDocument()

    pending.resolve(settings)
    await waitFor(() => {
      expect(mocks.getSettings).toHaveBeenCalled()
    })
  })

  it('paints preference toggles immediately when settings are already cached', async () => {
    mocks.peekCachedSettings.mockReturnValue(settings)
    const pending = deferred<AppSettings>()
    mocks.getSettings.mockReturnValue(pending.promise)

    renderSettings()

    expect(screen.getByText('Lancer à l’ouverture de session')).toBeVisible()
    expect(screen.getByText('Icône de barre des menus')).toBeVisible()
    expect(screen.queryByText('Chargement…')).not.toBeInTheDocument()

    pending.resolve(settings)
    await waitFor(() => {
      expect(mocks.getSettings).toHaveBeenCalled()
    })
  })

  it('hides Bobcoins usage when Bob is not authenticated', async () => {
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: true,
      path: '/usr/local/bin/bob',
      version: '2.0.0',
      authenticated: false,
      authenticationMethod: 'required',
    })
    mocks.getBobProfile.mockResolvedValue({
      detection: { found: true, authenticated: false, path: '/usr/local/bin/bob', version: '2.0.0' },
      authenticationMethod: 'required',
    })

    renderSettings({ tab: 'bob' })

    expect(await screen.findByRole('heading', { name: 'IBM Bob Shell' })).toBeVisible()
    expect(screen.queryByText('Consommation Bobcoins')).not.toBeInTheDocument()
  })

  it('opens the ICA settings tab with API URL and prediction test', async () => {
    mocks.hasSessionSecret.mockResolvedValue(false)
    renderSettings({ tab: 'ica' })
    expect(await screen.findByRole('heading', { name: 'Modèles LLM · ICA / Ollama / API personnalisée', level: 1 })).toBeVisible()
    expect(screen.getByLabelText('URL de l’API')).toHaveValue('https://api.servicesessentials.ibm.com/v1')
    expect(screen.getByRole('button', { name: 'Lancer le test de prédiction' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'IBM ICA' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Utiliser Ollama local' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'API personnalisée' })).toBeVisible()
    expect(screen.getByText('low, medium ou high — les libellés restent en anglais.')).toBeVisible()
    expect(screen.queryByText('Usage des modèles')).not.toBeInTheDocument()
    expect(mocks.getIcaUsage).not.toHaveBeenCalled()
  })

  it('configures the safe local Ollama endpoint without requiring an API key', async () => {
    mocks.hasSessionSecret.mockResolvedValue(false)
    renderSettings({ tab: 'ica' })

    fireEvent.click(await screen.findByRole('button', { name: 'Utiliser Ollama local' }))

    expect(screen.getByLabelText('URL de l’API')).toHaveValue('http://127.0.0.1:11434/v1')
    expect(screen.getByText('Aucune clé API requise · test de prédiction obligatoire')).toBeVisible()
    expect(screen.queryByLabelText('Clé API')).not.toBeInTheDocument()
  })

  it('uses an exclusive custom preset combobox with a separate vault secret per choice', async () => {
    mocks.hasSessionSecret.mockResolvedValue(false)
    renderSettings({ tab: 'ica' })

    fireEvent.click(await screen.findByRole('button', { name: 'API personnalisée' }))

    await waitFor(() => expect(mocks.hasSessionSecret).toHaveBeenCalledWith('openai_api_key'))
    expect(screen.getByLabelText('URL de l’API')).toHaveValue('https://api.openai.com/v1')
    const preset = screen.getByLabelText('Fournisseur personnalisé')
    expect(preset).toHaveValue('openai')
    expect(screen.getByLabelText('Clé API')).toBeVisible()
    expect(screen.getByText('Aucune clé enregistrée')).toBeVisible()

    fireEvent.change(preset, { target: { value: 'anthropic' } })
    expect(screen.getByLabelText('URL de l’API')).toHaveValue('https://api.anthropic.com/v1')
    await waitFor(() => expect(mocks.hasSessionSecret).toHaveBeenCalledWith('anthropic_api_key'))

    fireEvent.change(screen.getByLabelText('Fournisseur personnalisé'), { target: { value: 'other' } })
    await waitFor(() => expect(mocks.hasSessionSecret).toHaveBeenCalledWith('custom_llm_api_key'))

    fireEvent.change(screen.getByLabelText('Identifiant de modèle personnalisé'), {
      target: { value: 'claude-sonnet-4-5' },
    })
    expect(screen.getByLabelText('Identifiant de modèle personnalisé')).toHaveValue('claude-sonnet-4-5')
  })

  it('keeps the Bob tab usable while usage is still loading', async () => {
    const pendingUsage = deferred<{ available: boolean; message: string; usedAmount?: number; totalAmount?: number }>()
    mocks.getUsageStatus.mockReturnValue(pendingUsage.promise)

    renderSettings({ tab: 'bob' })

    expect(await screen.findByRole('heading', { name: 'IBM Bob Shell' })).toBeVisible()
    expect(screen.getByText('Installation')).toBeVisible()
    expect(screen.getByText('Clé pour les tâches automatiques')).toBeVisible()
    expect(screen.getByText('Consommation Bobcoins')).toBeVisible()
    expect(screen.queryByText('Indisponible')).not.toBeInTheDocument()

    pendingUsage.resolve({ available: true, message: '', usedAmount: 104.2, totalAmount: 500 })

    await waitFor(() => {
      expect(screen.getByText('104.2 / 500')).toBeVisible()
    })
  })

  it('lets the user switch tabs before settings finish loading', async () => {
    const pending = deferred<AppSettings>()
    mocks.getSettings.mockReturnValue(pending.promise)

    renderSettings()

    fireEvent.click(screen.getByRole('button', { name: 'Apparence et langue' }))
    expect(screen.getByRole('heading', { name: 'Apparence et langue' })).toBeVisible()
    expect(screen.getByText('Thème')).toBeVisible()

    pending.resolve(settings)
    await waitFor(() => {
      expect(mocks.getSettings).toHaveBeenCalled()
    })
  })

  it('aligne la recherche et la clé IBM Bob sur les libellés i18n', async () => {
    renderSettings({ tab: 'bob' })
    expect(screen.getByPlaceholderText('Rechercher dans les réglages…')).toBeVisible()
    expect(await screen.findByLabelText('Clé d’inférence IBM Bob')).toBeVisible()
  })

  it('propose auto, français, anglais et espagnol, avec repli anglais hors des 3 langues', async () => {
    renderSettings({ tab: 'appearance' })
    expect(await screen.findByRole('option', { name: 'Détecter automatiquement' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Français' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'English' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Español' })).toBeInTheDocument()
    expect(screen.getByText('Automatique suit la langue du système', { exact: false })).toBeVisible()
    expect(screen.queryByText('Interface en français uniquement', { exact: false })).not.toBeInTheDocument()
  })

  it('demande explicitement les autorisations vocales depuis les permissions', async () => {
    renderSettings({ tab: 'permissions' })

    expect(await screen.findByRole('heading', { name: 'Accès & permissions', level: 1 })).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Permissions de notifications' })).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Voix et enregistrement' })).toBeVisible()
    expect(screen.queryByRole('heading', { name: 'Accessibilité' })).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Automatisation Chrome' })).not.toBeInTheDocument()
    expect((await screen.findAllByText('Accordée')).length).toBeGreaterThanOrEqual(2)

    const request = await screen.findByRole('button', { name: 'Autoriser microphone et dictée' })
    fireEvent.click(request)

    await waitFor(() => expect(mocks.requestVoiceDictationPermission).toHaveBeenCalledOnce())
    expect(await screen.findByText('Le Microphone et la Reconnaissance vocale sont autorisés pour Bob Work.')).toBeVisible()
  })

  it('ne montre plus la politique par défaut ni les grants techniques, seulement les permissions de tâche', async () => {
    mocks.getPermissionGrants.mockResolvedValue(Array.from({ length: 5 }, (_, index) => ({
      id: `grant-${index}`,
      actionType: 'bob.run.full_disk',
      resource: `/private/internal/${index}`,
      scope: 'always',
      decision: 'allow',
      createdAt: '2026-09-04T10:00:00Z',
    })))
    renderSettings({ tab: 'permissions' })

    expect(await screen.findByRole('heading', { name: 'Auto-approve', level: 2 })).toBeVisible()
    expect(screen.queryByText('Politique par défaut')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Réinitialiser les choix d’autorisation' })).not.toBeInTheDocument()
    expect(screen.queryByText('Autorisations mémorisées (5)')).not.toBeInTheDocument()
    expect(screen.queryByText('bob.run.full_disk')).not.toBeInTheDocument()
    expect(screen.queryByText('/private/internal/0')).not.toBeInTheDocument()
  })

  it('permet de choisir et persiste le mode sandbox ou l’accès direct au disque', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, sandboxMode: false })
    renderSettings({ tab: 'permissions' })

    const sandbox = await screen.findByRole('radio', { name: /^Sandbox/ })
    const directDisk = screen.getByRole('radio', { name: /^Accès direct au disque/ })
    expect(directDisk).toBeChecked()
    expect(sandbox).not.toBeChecked()

    fireEvent.click(sandbox)
    expect(sandbox).toBeChecked()
    expect(screen.getAllByText(/limitation sandbox Bob Work/).length).toBeGreaterThan(0)
    expect(directDisk).not.toBeChecked()
    await waitFor(() => expect(mocks.updateSettings).toHaveBeenCalledWith(expect.objectContaining({ sandboxMode: true })))

    mocks.updateSettings.mockClear()
    fireEvent.click(directDisk)
    expect(directDisk).toBeChecked()
    expect(sandbox).not.toBeChecked()
    await waitFor(() => expect(mocks.updateSettings).toHaveBeenCalledWith(expect.objectContaining({ sandboxMode: false })))
  })

  it('keeps macOS isolation by default and persists a separate native Bob sandbox choice', async () => {
    mocks.getSettings.mockResolvedValue({ ...settings, sandboxMode: true })
    renderSettings({ tab: 'permissions' })
    const engine = await screen.findByRole('combobox', { name: 'Isolation pour Bob Shell' })
    expect(engine).toHaveValue('macos')
    fireEvent.change(engine, { target: { value: 'native' } })
    expect(engine).toHaveValue('native')
    expect(screen.getByText(/Ce mode ne confine pas tout le processus Bob/)).toBeVisible()
    await waitFor(() => expect(mocks.updateSettings).toHaveBeenCalledWith(expect.objectContaining({ sandboxMode: true, bobSandboxEngine: 'native' })))
  })

  it('shows a spinning install loader while Bob Shell downloads', async () => {
    const pendingInstall = deferred<boolean>()
    mocks.installBobShell.mockReturnValue(pendingInstall.promise)
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: false,
      path: null,
      version: null,
      authenticated: false,
      authenticationMethod: 'required',
    })
    mocks.getBobProfile.mockResolvedValue({
      detection: { found: false, authenticated: false, path: null, version: null },
      authenticationMethod: 'required',
    })

    renderSettings({ tab: 'bob' })

    const installButton = await screen.findByRole('button', { name: 'Installer la version officielle' })
    fireEvent.click(installButton)

    await waitFor(() => {
      expect(mocks.installBobShell).toHaveBeenCalled()
      expect(document.querySelector('.settings-install-busy .task-spinner')).not.toBeNull()
    })
    expect(screen.getAllByText(/Téléchargement et vérification du paquet officiel Bob Shell/).length).toBeGreaterThan(1)
    expect(screen.getByRole('button', { name: /Téléchargement et vérification du paquet officiel Bob Shell/ })).toBeDisabled()

    pendingInstall.resolve(true)
  })

  it('shows a remove Bob Shell CLI button when it is installed', async () => {
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: true,
      path: '/Users/me/.local/bin/bob',
      version: '2.0.0',
      authenticated: true,
      authenticationMethod: 'sso_session_detected',
    })
    mocks.getBobProfile.mockResolvedValue({
      detection: { found: true, authenticated: true, path: '/Users/me/.local/bin/bob', version: '2.0.0' },
      authenticationMethod: 'sso_session_detected',
    })
    mocks.uninstallBobShell.mockResolvedValue(true)

    renderSettings({ tab: 'bob' })

    const removeButton = await screen.findByRole('button', { name: 'Retirer la version gérée par Bob Work' })
    expect(screen.queryByRole('button', { name: 'Installer la version officielle' })).not.toBeInTheDocument()
    fireEvent.click(removeButton)
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Retirer la version gérée par Bob Work' }))

    await waitFor(() => expect(mocks.uninstallBobShell).toHaveBeenCalled())
  })
  it('shows installed and available versions and updates the exact displayed version', async () => {
    const pending = deferred<boolean>()
    mocks.installBobShell.mockReturnValue(pending.promise)
    mocks.getBobInstallationStatus.mockResolvedValue({
      packageName: '@ibm/bob', installedVersion: '2.0.9', availableVersion: '2.2.0',
      updateAvailable: true, rollbackAvailable: true, previousVersion: '2.0.7', managed: true, canManage: true,
    })
    mocks.getBobProfile.mockResolvedValue({
      detection: { found: true, authenticated: true, version: '2.0.9' },
      authenticationMethod: 'api_key', supportsStreamJson: true, supportsResume: true,
      supportsMcp: true, supportsSubagents: true, supportsLimits: true,
      supportsAcp: true, supportsSandbox: false, supportsCommandSecurity: false,
    })
    renderSettings({ tab: 'bob' })
    expect(await screen.findByText('Version officielle disponible')).toBeVisible()
    expect(await screen.findByText('2.2.0')).toBeVisible()
    const button = await screen.findByRole('button', { name: 'Mettre à jour vers 2.2.0' })
    expect(screen.getByText('Capacités détectées')).toBeVisible()
    expect(screen.getByText('Connexion interactive ACP')).toBeVisible()
    fireEvent.click(button)
    await waitFor(() => expect(mocks.installBobShell).toHaveBeenCalledWith('2.2.0'))
    expect(screen.getByRole('button', { name: 'Revenir à la version 2.0.7' })).toBeDisabled()
    pending.resolve(true)
    await waitFor(() => expect(mocks.getBobInstallationStatus.mock.calls.length).toBeGreaterThan(1))
  })

  it('reactivates the previous version and refreshes the installation information', async () => {
    mocks.getBobInstallationStatus.mockResolvedValue({
      packageName: '@ibm/bob', installedVersion: '2.2.0', availableVersion: '2.2.0',
      updateAvailable: false, rollbackAvailable: true, previousVersion: '2.0.9', managed: true, canManage: true,
    })
    renderSettings({ tab: 'bob' })
    const button = await screen.findByRole('button', { name: 'Revenir à la version 2.0.9' })
    const calls = mocks.getBobInstallationStatus.mock.calls.length
    fireEvent.click(button)
    await waitFor(() => expect(mocks.rollbackBobShell).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(mocks.getBobInstallationStatus.mock.calls.length).toBeGreaterThan(calls))
  })

  it('keeps the installed version visible when the registry is unreachable', async () => {
    mocks.getBobInstallationStatus.mockResolvedValue({
      packageName: '@ibm/bob', installedVersion: '2.0.9', availableVersion: null,
      updateAvailable: false, rollbackAvailable: false, managed: false, canManage: true,
      error: 'Le registre est inaccessible.',
    })
    renderSettings({ tab: 'bob' })
    expect(await screen.findByText('Le registre est inaccessible.')).toBeVisible()
    expect(screen.getByText('2.0.9')).toBeVisible()
    expect(screen.queryByRole('button', { name: /Mettre à jour vers/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Retirer la version gérée par Bob Work' })).not.toBeInTheDocument()
  })

})
