import { useState, useEffect } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { open } from '@tauri-apps/plugin-dialog'
import { deletePlugin, importPluginZip, togglePlugin, updatePlugin } from '../lib/ipc'
import { errorMessage } from '../lib/errorMessage'
import { LoadErrorBanner } from '../components/LoadErrorBanner'
import { PluginIcon, resolvePluginIcon } from '../components/PluginIcon'
import { useT } from '../i18n'
import type { Plugin } from '@bob-work/shared-types'
import { isEnabled, isProtectedBuiltin, metadataOf, nextPatchVersion, pluginKindLabel } from '../lib/pluginUtils'
import { usePluginsData, usePluginFilter, usePluginEditor } from '../hooks/usePlugins'
import { useTransientStatus } from '../hooks/useTransientStatus'
import { PluginEditorModal } from '../components/Plugins/PluginEditorModal'
import PluginDetail from '../components/Plugins/PluginDetail'
import { useAppDialog } from '../components/AppDialog'
import CapabilityPacksPanel from '../components/Plugins/CapabilityPacksPanel'

type PluginsLocationState = { selectPluginId?: string; catalogView?: 'plugins' | 'packs' }
type OpenIntegrationsOpts = { tab?: string; highlight?: string; provider?: string }

function Empty({ text }: { text: string }) {
  return <div className="skills-empty">{text}</div>
}

function PluginListRow({
  plugin,
  selected,
  toggling,
  onSelect,
  onDelete,
  onToggle,
}: {
  plugin: Plugin
  selected: boolean
  toggling: boolean
  onSelect: () => void
  onDelete: () => void
  onToggle: (enable: boolean) => void
}) {
  const enabled = isEnabled(plugin)
  const canDelete = !isProtectedBuiltin(plugin)
  return (
    <div className={`skill-list-row ${selected ? 'selected' : ''} ${enabled ? '' : 'disabled'}`}>
      <button className="skill-row-main" onClick={onSelect}>
        <PluginIcon icon={resolvePluginIcon(plugin)} size="md" className="skill-row-icon" />
        <span className="skill-row-copy"><strong>{plugin.name}</strong><small>{plugin.description || 'Aucune description'}</small></span>
        <span className="skill-row-badges">
          <span className="skill-version-badge">v{plugin.version}</span>
          <span className="skill-scope-badge">{pluginKindLabel(plugin)}</span>
        </span>
      </button>
      {canDelete && (
        <button
          type="button"
          className="skill-row-delete-btn"
          title={`Supprimer ${plugin.name}`}
          aria-label={`Supprimer le plugin ${plugin.name}`}
          onClick={event => {
            event.stopPropagation()
            onDelete()
          }}
        >
          Supprimer
        </button>
      )}
      <label className="skill-switch" title={enabled ? 'Désactiver' : 'Activer'}>
        <input type="checkbox" checked={enabled} disabled={toggling} aria-label={`${enabled ? 'Désactiver' : 'Activer'} le plugin ${plugin.name}`} onChange={event => onToggle(event.target.checked)} />
        <span aria-hidden="true" />
      </label>
    </div>
  )
}

export default function PluginsView() {
  const t = useT()
  const dialog = useAppDialog()
  const navigate = useNavigate()
  const location = useLocation()
  const locationState = (location.state ?? null) as PluginsLocationState | null

  const { plugins, loading, loadError, mcpRevision, incrementMcpRevision, reload } = usePluginsData()
  const { filter, setFilter, search, setSearch, visiblePlugins, visibleSections } = usePluginFilter(plugins)
  
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [togglingId, setTogglingId] = useState<string | null>(null)
  const [formOpen, setFormOpen] = useState(false)
  const [editing, setEditing] = useState<Plugin | null>(null)
  const [status, setStatus] = useTransientStatus(3000)
  const [catalogView, setCatalogView] = useState<'plugins' | 'packs'>(locationState?.catalogView ?? 'plugins')
  
  const { form, setForm, resetForm, startPluginChat, startPluginWizard } = usePluginEditor(setFormOpen, setEditing, setStatus)

  useEffect(() => {
    if (!locationState?.selectPluginId) return
    setSelectedId(locationState.selectPluginId)
  }, [locationState?.selectPluginId])

  useEffect(() => {
    if (locationState?.catalogView) setCatalogView(locationState.catalogView)
  }, [locationState?.catalogView])

  const selected = plugins.find(plugin => plugin.id === selectedId) ?? null

  const openInstructionsEditor = (plugin?: Plugin) => {
    setEditing(plugin ?? null)
    setFormOpen(true)
    setStatus('')
    if (!plugin) { resetForm(); return }
    const manifest = metadataOf(plugin)
    setForm({
      name: plugin.name,
      description: plugin.description ?? '',
      instructions: manifest.instructions ?? manifest.content ?? '',
      category: plugin.category,
    })
  }

  const openEditor = (plugin?: Plugin) => {
    if (!plugin) {
      startPluginChat()
      return
    }
    const manifest = metadataOf(plugin)
    if (isProtectedBuiltin(plugin) || manifest.agentic) {
      setStatus(
        manifest.agentic
          ? `${plugin.name} est un plugin agentique : pour le faire évoluer, utilisez « Créer avec Bob » ou demandez à Bob de le mettre à jour.`
          : `${plugin.name} est un plugin intégré : seules l’activation et la version se gèrent ici.`,
      )
      return
    }
    openInstructionsEditor(plugin)
  }

  const save = async () => {
    const version = editing ? nextPatchVersion(editing.version) : '1.0.0'
    const existing = editing ? metadataOf(editing) : null
    const slug = existing?.slug ?? form.name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '')
    const manifest = {
      ...(editing?.manifest as unknown as Record<string, unknown> | undefined),
      name: form.name,
      slug,
      version,
      description: form.description,
      category: form.category,
      instructions: form.instructions,
      permissions: existing?.permissions ?? [],
      capabilities: existing?.capabilities ?? ['prompt'],
    }

    try {
      if (editing) {
        await updatePlugin(editing.id, {
          name: form.name, version, description: form.description,
          author: editing.author, scope: editing.scope,
          category: form.category, manifest,
        })
      }
      setFormOpen(false)
      await reload()
      setStatus(editing ? `${form.name} a été mis à jour.` : `${form.name} a été créé.`)
    } catch (error) {
      setStatus(errorMessage(error))
    }
  }

  const changeEnabled = async (plugin: Plugin, enable: boolean) => {
    setTogglingId(plugin.id)
    try {
      await togglePlugin(plugin.id, enable)
      await reload()
    } catch (error) {
      setStatus(errorMessage(error))
    } finally {
      setTogglingId(null)
    }
  }

  const removePlugin = async (plugin: Plugin) => {
    if (!await dialog.confirm({
      message: t('plugins.deleteConfirm', { name: plugin.name }),
      confirmLabel: t('common.delete'),
      destructive: true,
    })) return
    try {
      await deletePlugin(plugin.id)
      setSelectedId(null)
      await reload()
      setStatus(`${plugin.name} a été supprimé.`)
    } catch (error) {
      setStatus(errorMessage(error))
    }
  }

  const importZip = async () => {
    setStatus('')
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        title: 'Importer un plugin (.zip)',
        filters: [{ name: 'ZIP', extensions: ['zip'] }],
      })
      const path = typeof selected === 'string' ? selected : Array.isArray(selected) ? selected[0] : null
      if (!path) return
      const imported = await importPluginZip(path)
      await reload()
      setSelectedId(imported.id)
      setStatus(`${imported.name} a été importé.`)
    } catch (error) {
      setStatus(errorMessage(error))
    }
  }

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100%' }}>
      <div className="topbar titlebar-drag" data-tauri-drag-region>
        <strong>{t('plugins.title')}</strong>
        <div className="titlebar-no-drag" style={{ marginLeft: 'auto', display: 'flex', gap: 7 }}>
          <button type="button" className={catalogView === 'plugins' ? 'btn-primary' : 'secondary-btn'} onClick={() => setCatalogView('plugins')}>{t('plugins.title')}</button>
          <button type="button" className={catalogView === 'packs' ? 'btn-primary' : 'secondary-btn'} onClick={() => setCatalogView('packs')}>{t('plugins.agenticPacks')}</button>
          {catalogView === 'plugins' && <>
            <button type="button" className="secondary-btn" onClick={() => void importZip()}>Importer .zip</button>
            <button type="button" className="secondary-btn" onClick={startPluginWizard}>{t('plugins.guidedAssistant')}</button>
            <button className="btn-primary" onClick={startPluginChat}>+ Nouveau plugin</button>
          </>}
        </div>
      </div>

      <div className="extensions-content">
        {catalogView === 'packs' ? <CapabilityPacksPanel /> : <>
        <LoadErrorBanner error={loadError} onRetry={() => { void reload() }} fallback={t('plugins.loadFailed')} />
        <div className={`skills-workspace ${selected ? 'has-panel' : ''}`}>
          <section className="skills-browser">
            <div className="skills-toolbar">
              <div><h2>Vos plugins</h2><small>{plugins.filter(isEnabled).length} activés sur {plugins.length}</small></div>
              <div className="skills-filter-pills">
                {([
                  ['all', 'plugins.filterAll'],
                  ['business', 'plugins.filterBusiness'],
                  ['ibm', 'plugins.filterIbm'],
                  ['enabled', 'plugins.filterEnabled'],
                  ['disabled', 'plugins.filterDisabled'],
                ] as const).map(([value, labelKey]) => (
                  <button className={`filter-pill ${filter === value ? 'active' : ''}`} key={value} onClick={() => setFilter(value)}>
                    {t(labelKey)}
                  </button>
                ))}
              </div>
            </div>
            <div className="skill-search-wrap"><span aria-hidden="true">⌕</span><input value={search} onChange={event => setSearch(event.target.value)} placeholder="Rechercher un plugin" aria-label="Rechercher un plugin" /></div>
            <p className="skills-help">« + Nouveau plugin » ouvre le chat : décrivez l’idée, Bob génère le bundle. L’assistant guidé et l’import .zip restent optionnels. Le badge <strong>Intégré</strong> marque les plugins natifs — ils ne peuvent pas être supprimés.</p>
            <div className="skills-list">
              {loadError ? null : loading ? <Empty text="Chargement…" /> : visiblePlugins.length === 0 ? <Empty text={plugins.length ? t('plugins.noneFound') : t('plugins.empty')} /> : visibleSections.map(section => (
                <div className="skills-list-section" key={section.id} data-testid={`plugin-section-${section.id}`}>
                  <h3 className="skills-list-section-title">{t(section.titleKey)}</h3>
                  {section.plugins.map(plugin => (
                    <PluginListRow
                      key={plugin.id}
                      plugin={plugin}
                      selected={selectedId === plugin.id}
                      toggling={togglingId === plugin.id}
                      onSelect={() => setSelectedId(plugin.id)}
                      onDelete={() => void removePlugin(plugin)}
                      onToggle={enable => void changeEnabled(plugin, enable)}
                    />
                  ))}
                </div>
              ))}
            </div>
          </section>

          {selected && (
            <PluginDetail
              plugin={selected}
              mcpRevision={mcpRevision}
              toggling={togglingId === selected.id}
              onClose={() => setSelectedId(null)}
              onToggle={enabled => void changeEnabled(selected, enabled)}
              onEdit={() => openEditor(selected)}
              onDelete={() => void removePlugin(selected)}
              onStatus={setStatus}
              onOpenIntegrations={(opts?: OpenIntegrationsOpts) => navigate('/integrations', { state: { tab: opts?.tab ?? 'integrations', highlight: opts?.highlight ?? opts?.provider } })}
              onUseSchedule={(template: any) => navigate('/schedules', { state: { pluginTemplate: { ...template, pluginId: selected.id, pluginName: selected.name } } })}
            />
          )}
        </div>
        </>}
      </div>

      <PluginEditorModal
        formOpen={formOpen}
        editing={editing}
        form={form}
        setFormOpen={setFormOpen}
        setForm={setForm}
        onSave={save}
      />
      {status && <div className="settings-status">{status}</div>}
    </div>
  )
}
