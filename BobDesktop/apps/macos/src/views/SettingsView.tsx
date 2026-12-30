import { useEffect, useMemo, useRef } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { useT } from '../i18n'
import { useSettingsData } from '../hooks/useSettingsData'
import { useBobProfile } from '../hooks/useBobProfile'
import { normalizeSettingsSearch } from './SettingsTabs/SettingsShared'

import GeneralSettingsTab from './SettingsTabs/GeneralSettingsTab'
import BobSettingsTab from './SettingsTabs/BobSettingsTab'
import IcaSettingsTab from './SettingsTabs/IcaSettingsTab'
import InstructionsSettingsTab from './SettingsTabs/InstructionsSettingsTab'
import PermissionsSettingsTab from './SettingsTabs/PermissionsSettingsTab'
import TasksSettingsTab from './SettingsTabs/TasksSettingsTab'
import RuntimesSettingsTab from './SettingsTabs/RuntimesSettingsTab'
import RemoteSettingsTab from './SettingsTabs/RemoteSettingsTab'
import ModesSettingsTab from './SettingsTabs/ModesSettingsTab'
import AppearanceSettingsTab from './SettingsTabs/AppearanceSettingsTab'
import DataSettingsTab from './SettingsTabs/DataSettingsTab'
import MemorySettingsTab from './SettingsTabs/MemorySettingsTab'
import { releaseInferenceSources, releaseSupportsAgent } from '../lib/releaseAgentSupport'

/** Hidden from Settings until these surfaces are ready to ship, or folded into another tab. */
const HIDDEN_SETTINGS_TABS = new Set(['ssh', 'extensions'])

export default function SettingsView() {
  const t = useT()
  const contentRef = useRef<HTMLElement>(null)
  const bobSupported = releaseSupportsAgent('bob')
  const inferenceSources = releaseInferenceSources()
  const inferenceTabLabel = inferenceSources.length === 1
    ? t(inferenceSources[0] === 'ica'
      ? 'composer.providerIca'
      : inferenceSources[0] === 'ollama'
        ? 'composer.providerOllama'
        : 'composer.providerCustom')
    : t('settings.tabIca')

  const {
    tab, setTab,
    settings, setSettings, settingsError, settingsHydrated,
    databaseBackups, setDatabaseBackups,
    settingsSearch, setSettingsSearch,
    exportFormat, setExportFormat,
    chromeStatus, chromeLoading, chromeError,
    computerUseStatus, computerUseLoading, computerUseError,
    computerUseTools, chromeTools,
    notificationBundleHint, updateInfo, appVersion, appBuildInfo, appName, updateBusy,
    status, setStatus, showTransientStatus,
    checkUpdate, installUpdate, refreshChromeStatus, refreshComputerUseStatus,
    orcaCliStatus, orcaCliLoading, orcaCliError, refreshOrcaCliStatus, change, changeMany
  } = useSettingsData()

  const {
    profile, authSnapshot, profileLoading,
    usage, usageLoading,
    grants, grantsLoading, grantsError,
    apiKey, setApiKey, sessionKeyStatus,
    bobExtrasReady, refreshProfile, install, installingBob, uninstall, uninstallingBob, saveKey, revokeGrant,
    installation, installationError, checkingBobUpdate, refreshInstallation, rollback, rollingBackBob,
  } = useBobProfile(tab, setStatus, showTransientStatus)

  const tabs = useMemo(() => [
    { id: 'general' as const, label: t('settings.tabGeneral'), keywords: 'mode démarrage ouverture session barre menus notifications système position actuelle localisation itinéraire gps enable disable activer désactiver mcp intégrations historique conversation' },
    { id: 'appearance' as const, label: t('settings.tabAppearance'), keywords: 'thème clair sombre dark light français english español taille texte dictée enregistrement audio micro système conserver animations' },
    ...(bobSupported ? [{ id: 'bob' as const, label: t('settings.tabBob'), keywords: 'clé api inférence session temporaire consommation crédits installation authentification connexion déconnexion reconnexion login logout sso bobalytics bobcoins adoption' }] : []),
    ...(inferenceSources.length > 0 ? [{ id: 'ica' as const, label: inferenceTabLabel, keywords: 'ica ibm consulting advantage api url clé modèle prediction reasoning effort low medium high granite claude gpt ollama local llm custom personnalisé agno openai compatible' }] : []),
    { id: 'instructions' as const, label: t('settings.tabInstructions'), keywords: 'prompt défaut personnalisées consignes projet réponse contexte conversations mémoire cross chatgpt' },
    { id: 'memory' as const, label: t('settings.tabMemory'), keywords: 'mémoire persistante souvenir continuité sessions recall projet utilisateur hindsight everos mnemon' },
    { id: 'permissions' as const, label: t('settings.tabPermissions'), keywords: 'autorisations approbation fichiers terminal réseau applications révoquer sandbox bac à sable accès contrôle mcp sous-agents web ordinateur chrome accessibilité automatisation orca' },
    { id: 'tasks' as const, label: t('settings.tabTasks'), keywords: 'planification historique coût limites rétention réveil' },
    { id: 'extensions' as const, label: t('settings.tabExtensions'), keywords: 'extensions accès contrôle mcp intégrations plugins skills sous-agents subagents orchestrateur web ordinateur chrome accessibilité automatisation' },
    { id: 'runtimes' as const, label: t('settings.tabRuntimes'), keywords: 'runtimes environnements dépendances externes installation suppression stockage python qiskit plugins' },
    { id: 'remote' as const, label: t('settings.tabRemote'), keywords: 'mobile télécommande remote control cloudflare tunnel lien copier téléphone' },
    { id: 'ssh' as const, label: t('settings.tabSsh'), keywords: 'ssh serveur distant terminal xterm workspace miroir fichiers remote rsync' },
    { id: 'modes' as const, label: t('settings.tabModes'), keywords: 'modes bob shell catalogue custom_modes yaml agent plan ask télécharger installer importer' },
    { id: 'data' as const, label: t('settings.tabData'), keywords: 'import export conversations chatgpt claude cowork télémétrie diagnostic dossier cache purge nettoyer supprimer delete all' },
  ].filter(item => !HIDDEN_SETTINGS_TABS.has(item.id)), [t, bobSupported, inferenceSources.join(','), inferenceTabLabel])

  const visibleTabs = useMemo(() => {
    const query = normalizeSettingsSearch(settingsSearch)
    if (!query) return tabs
    return tabs.filter(item => normalizeSettingsSearch(`${item.label} ${item.keywords}`).includes(query))
  }, [settingsSearch, tabs])

  const installationFound = profile?.detection.found ?? authSnapshot?.found ?? false
  const installationLabel = installationFound
    ? `Bob Shell ${profile?.detection.version ?? authSnapshot?.version ?? ''}`.trim()
    : profileLoading ? t('settings.checking') : t('settings.statusNotInstalled')
  const authReady = sessionKeyStatus.active
    || profile?.detection.authenticated
    || authSnapshot?.authenticated
    || false
  const authMethod = profile?.authenticationMethod
    ?? authSnapshot?.authenticationMethod
    ?? (sessionKeyStatus.source === 'environment'
      ? 'api_key_environment'
      : sessionKeyStatus.source === 'sso'
        ? 'sso_session_detected'
        : sessionKeyStatus.source === 'session'
          ? 'api_key_session'
          : 'required')

  useEffect(() => {
    if (contentRef.current) contentRef.current.scrollTop = 0
  }, [tab])

  useEffect(() => {
    if (tab === 'ssh') setTab('general')
    else if (tab === 'extensions') setTab('permissions')
    else if (!tabs.some(item => item.id === tab)) setTab('general')
  }, [tab, setTab, tabs])

  const tabProps = {
    t, settings, change, changeMany, settingsError, updateInfo, appVersion, appBuildInfo, appName, updateBusy, checkUpdate, installUpdate,
    notificationBundleHint, usageLoading, usage, profileLoading, installationFound, installationLabel,
    authReady, authMethod, profile, authSnapshot, sessionKeyStatus, install, installingBob, uninstall, uninstallingBob, refreshProfile,
    installation, installationError, checkingBobUpdate, refreshInstallation, rollback, rollingBackBob,
    apiKey, setApiKey, saveKey, bobExtrasReady, grantsLoading, grants, grantsError, revokeGrant,
    chromeLoading, chromeStatus, chromeError, refreshChromeStatus, chromeTools,
    computerUseLoading, computerUseStatus, computerUseError, refreshComputerUseStatus, computerUseTools,
    orcaCliStatus, orcaCliLoading, orcaCliError, refreshOrcaCliStatus,
    mcpEnabled: settings?.mcpEnabled, subagentsEnabled: settings?.subagentsEnabled,
    exportFormat, setExportFormat, databaseBackups, setStatus, setDatabaseBackups, showTransientStatus
  }

  return (
    <div className="settings-shell">
      <div
        className="titlebar-drag"
        data-tauri-drag-region
        aria-hidden="true"
        style={{ position: 'absolute', top: 0, left: 0, right: 0, height: 52, zIndex: 1 }}
      />
      <nav className="settings-nav">
        <h2>{t('settings.title')}</h2>
        <div className="settings-search">
          <span aria-hidden="true">⌕</span>
          <input autoComplete="off" aria-label={t('settings.searchPlaceholder')} placeholder={t('settings.searchPlaceholder')} value={settingsSearch} onChange={event => setSettingsSearch(event.target.value)} />
          {settingsSearch && <button aria-label={t('settings.clearSearch')} onClick={() => setSettingsSearch('')}>×</button>}
        </div>
        {visibleTabs.map(item => <button key={item.id} className={tab === item.id ? 'active' : ''} onClick={() => setTab(item.id)}>{item.label}</button>)}
        {visibleTabs.length === 0 && <p className="settings-search-empty">{t('settings.searchEmpty')}</p>}
      </nav>
      <main ref={contentRef} className="settings-content">
        {settingsError && <p className="settings-note" role="alert">{settingsError}</p>}
        <div style={{ display: visibleTabs.length > 0 ? 'contents' : 'none' }}>
          {tab === 'general' && <GeneralSettingsTab {...tabProps} />}
          {tab === 'bob' && bobSupported && <BobSettingsTab {...tabProps} />}
          {tab === 'ica' && inferenceSources.length > 0 && <IcaSettingsTab {...tabProps} />}
          {tab === 'instructions' && <InstructionsSettingsTab {...tabProps} />}
          {tab === 'memory' && <MemorySettingsTab {...tabProps} />}
          {(tab === 'permissions' || tab === 'extensions') && <PermissionsSettingsTab {...tabProps} />}
          {tab === 'tasks' && <TasksSettingsTab {...tabProps} />}
          {tab === 'runtimes' && <RuntimesSettingsTab setStatus={setStatus} />}
          {tab === 'remote' && <RemoteSettingsTab {...tabProps} />}
          {tab === 'modes' && <ModesSettingsTab {...tabProps} />}
          {tab === 'appearance' && <AppearanceSettingsTab {...tabProps} />}
          {tab === 'data' && <DataSettingsTab {...tabProps} />}
          {status && <div className="settings-status" role="status" aria-live="polite">{status}</div>}
        </div>
        {visibleTabs.length === 0 && <div className="settings-no-results"><span>⌕</span><h1>{t('settings.searchEmptyTitle')}</h1><p>{t('settings.searchEmptyHint')}</p></div>}
      </main>
    </div>
  )
}
