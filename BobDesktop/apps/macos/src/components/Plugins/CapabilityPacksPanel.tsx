import { useCallback, useEffect, useMemo, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import type { WorkflowGraph, WorkflowRun } from '@bob-work/shared-types'
import {
  activateCapabilityPackMcp,
  deactivateCapabilityPackMcp,
  doctorCapabilityPack,
  getCapabilityPacks,
  getCapabilityWorkflowGraph,
  runCapabilityWorkflow,
  resumeCapabilityWorkflow,
  cancelCapabilityWorkflow,
  installCapabilityPack,
  planCapabilityPack,
  planCapabilityPackUpgrade,
  removeCapabilityPack,
  toggleCapabilityPack,
  upgradeCapabilityPack,
  type CapabilityPackHealth,
  type CapabilityPackPlan,
  type InstalledCapabilityPack,
} from '../../lib/ipc'
import { errorMessage } from '../../lib/errorMessage'
import { useAppDialog } from '../AppDialog'
import { useT } from '../../i18n'

function componentSummary(pack: InstalledCapabilityPack) {
  const counts = new Map<string, number>()
  for (const component of pack.components) counts.set(component.kind, (counts.get(component.kind) ?? 0) + 1)
  return [...counts.entries()].sort().map(([kind, count]) => `${count} ${kind}`).join(' · ')
}

function PackCard({
  pack,
  busy,
  health,
  onToggle,
  onDoctor,
  onUpgrade,
  onActivateMcp,
  onDeactivateMcp,
  onRemove,
  onGraph,
}: {
  pack: InstalledCapabilityPack
  busy: boolean
  health?: CapabilityPackHealth
  onToggle: (enabled: boolean) => void
  onDoctor: () => void
  onUpgrade: () => void
  onActivateMcp: () => void
  onDeactivateMcp: () => void
  onRemove: () => void
  onGraph: (componentId: string) => void
}) {
  const t = useT()
  const [expanded, setExpanded] = useState(false)
  const [query, setQuery] = useState('')
  const filteredComponents = useMemo(() => {
    const normalize = (text: string) => text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLocaleLowerCase()
    const needle = normalize(query.trim())
    return pack.components.filter(component => !needle || normalize([component.id, component.name, component.kind, component.description, JSON.stringify(component.metadata ?? {})].join(' ')).includes(needle))
  }, [pack.components, query])
  const compatibility = useMemo(() => {
    const levels = new Set(pack.components.map(component => component.compatibility.level))
    return [...levels].join(', ')
  }, [pack.components])
  const mcpCount = pack.components.filter(component => component.kind === 'mcp').length
  const componentGroups = useMemo(() => {
    const ordered = [
      ['agent', t('packs.agents')],
      ['team', t('packs.teams')],
      ['skill', t('packs.skills')],
      ['workflow', t('packs.workflows')],
    ] as const
    const primaryKinds = new Set(ordered.map(([kind]) => kind))
    const groups: Array<{ kind: string; label: string; components: typeof pack.components }> = ordered
      .map(([kind, label]) => ({ kind, label, components: filteredComponents.filter(component => component.kind === kind) }))
      .filter(group => group.components.length > 0)
    const other = filteredComponents.filter(component => !primaryKinds.has(component.kind as typeof ordered[number][0]))
    if (other.length > 0) groups.push({ kind: 'other', label: t('packs.otherComponents'), components: other })
    return groups
  }, [filteredComponents, t])
  const enableLabel = pack.enabled ? t('common.disable') : t('common.enable')
  return (
    <article className={`skill-list-row ${pack.enabled ? '' : 'disabled'}`} style={{ alignItems: 'flex-start', padding: 14 }}>
      <div className="skill-row-copy" style={{ flex: 1, gap: 4 }}>
        <strong>{pack.packId} <span className="skill-scope-badge">v{pack.packVersion}</span></strong>
        <small>{componentSummary(pack) || t('packs.noComponents')} · {t('packs.profileLabel', { profile: pack.profile })}</small>
        <small>{t('packs.adapterCompat', { adapter: pack.adapter, compat: compatibility || t('packs.compatUnknown') })}</small>
        <small title={pack.resolvedRef}>{t('packs.verifiedSource')}{pack.commit ? ` · ${pack.commit.slice(0, 10)}` : t('packs.sourceLocal')}</small>
        {health && <small style={{ color: health.healthy ? 'var(--success, #30a46c)' : 'var(--danger, #dc3e42)' }}>
          {health.healthy
            ? t('packs.integrityOk')
            : t('packs.integrityBad', {
                missing: String(health.missing.length),
                modified: String(health.modified.length),
                broken: String(health.brokenProjections?.length ?? 0),
              })}
        </small>}
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 7, marginTop: 5 }}>
          <button type="button" className="secondary-btn" aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>{expanded ? t('packs.hideDetails') : t('packs.showDetails')}</button>
          <button type="button" className="secondary-btn" disabled={busy} onClick={onDoctor}>{t('packs.doctor')}</button>
          <button type="button" className="secondary-btn" disabled={busy} onClick={onUpgrade}>{t('packs.upgrade')}</button>
          {mcpCount > 0 && <button type="button" className="secondary-btn" disabled={busy || !pack.enabled} onClick={onActivateMcp}>{t('packs.activateMcp', { count: mcpCount })}</button>}
          {mcpCount > 0 && <button type="button" className="secondary-btn" disabled={busy} onClick={onDeactivateMcp}>{t('packs.deactivateMcp')}</button>}
          <button type="button" className="secondary-btn" disabled={busy} onClick={onRemove}>{t('common.delete')}</button>
        </div>
        {expanded && <div style={{ marginTop: 10, display: 'grid', gap: 6 }}>
          <small><strong>{t('packs.components')}</strong></small>
          <input type="text" value={query} onChange={event => setQuery(event.target.value)} placeholder={t('packs.searchComponents')} aria-label={t('packs.searchComponents')} />
          {!filteredComponents.length && <small role="status">{t('packs.noMatchingComponents')}</small>}
          <div className="pack-component-catalog">
            {componentGroups.map(group => (
              <section className="pack-component-group" key={group.kind} aria-label={group.label}>
                <div className="pack-component-group-title">
                  <strong>{group.label}</strong>
                  <span>{group.components.length}</span>
                </div>
                {group.components.map(component => {
                  const capabilities = Array.isArray(component.metadata?.capabilities)
                    ? component.metadata.capabilities.filter((value): value is string => typeof value === 'string')
                    : []
                  const model = typeof component.metadata?.preferredModelClass === 'string'
                    ? component.metadata.preferredModelClass
                    : undefined
                  return (
                    <div key={`${component.kind}:${component.id}`} className="pack-component-card">
                      <div className="pack-component-card-heading">
                        <strong>{component.name}</strong>
                        <span className="skill-scope-badge">{component.compatibility.level}</span>
                      </div>
                      <code>@{component.kind}:{component.id}</code>
                      {component.description && <p>{component.description}</p>}
                      {(capabilities.length > 0 || model) && (
                        <small>
                          {capabilities.length > 0 ? t('packs.agentCapabilities', { list: capabilities.join(', ') }) : ''}
                          {capabilities.length > 0 && model ? ' · ' : ''}
                          {model ? t('packs.agentModelClass', { model }) : ''}
                        </small>
                      )}
                      <small>{t('packs.runtimeCompatibility', { runtime: component.compatibility.runtime, level: component.compatibility.level })}</small>
                      {component.kind === 'workflow' && component.compatibility.level !== 'unsupported' && <button type="button" className="secondary-btn" onClick={() => onGraph(component.id)}>{t('packs.viewGraph')}</button>}
                    </div>
                  )
                })}
              </section>
            ))}
          </div>
          <small><strong>{t('packs.permissions')}</strong> {pack.permissions?.length ? pack.permissions.join(', ') : t('packs.noneDeclared')}</small>
          <small><strong>{t('packs.dependencies')}</strong> {pack.dependencies?.length ? pack.dependencies.join(', ') : t('packs.noneDeclared')}</small>
          {Boolean(pack.warnings?.length) && <small><strong>{t('packs.warnings')}</strong> {pack.warnings!.slice(0, 8).join(' · ')}{pack.warnings!.length > 8 ? ` · +${pack.warnings!.length - 8}` : ''}</small>}
        </div>}
      </div>
      <label className="skill-switch" title={enableLabel}>
        <input type="checkbox" checked={pack.enabled} disabled={busy} aria-label={t('packs.togglePack', { action: enableLabel, id: pack.packId })} onChange={event => onToggle(event.target.checked)} />
        <span aria-hidden="true" />
      </label>
    </article>
  )
}

export default function CapabilityPacksPanel() {
  const t = useT()
  const dialog = useAppDialog()
  const [packs, setPacks] = useState<InstalledCapabilityPack[]>([])
  const [source, setSource] = useState('')
  const [profile, setProfile] = useState('core')
  const [preview, setPreview] = useState<CapabilityPackPlan | null>(null)
  const [health, setHealth] = useState<Record<string, CapabilityPackHealth>>({})
  const [busy, setBusy] = useState<string | null>('load')
  const [status, setStatus] = useState('')
  const [graph, setGraph] = useState<WorkflowGraph | null>(null)
  const [workflowRun, setWorkflowRun] = useState<WorkflowRun | null>(null)

  const reload = useCallback(async () => {
    setBusy('load')
    try { setPacks(await getCapabilityPacks()) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }, [])

  useEffect(() => {
    void reload()
    let unlisten: (() => void) | undefined
    void listen<string>('capability-packs-refreshed', () => { void reload() })
      .then(fn => { unlisten = fn })
      .catch(() => {})
    return () => { unlisten?.() }
  }, [reload])

  const inspect = async () => {
    if (!source.trim()) return
    setBusy('inspect'); setStatus('')
    try { setPreview(await planCapabilityPack(source.trim(), profile)) }
    catch (error) { setPreview(null); setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const install = async () => {
    if (!source.trim()) return
    setBusy('install'); setStatus('')
    try {
      const plan = preview ?? await planCapabilityPack(source.trim(), profile)
      setPreview(plan)
      const requiresApproval = plan.sensitivePermissions.length > 0 || plan.executableFiles.length > 0
      if (requiresApproval) {
        const details = [
          plan.sensitivePermissions.length ? t('packs.sensitivePerms', { list: plan.sensitivePermissions.join(', ') }) : '',
          plan.executableFiles.length ? t('packs.executableFiles', { count: plan.executableFiles.length }) : '',
        ].filter(Boolean).join('\n')
        const approved = await dialog.confirm({
          message: t('packs.installConfirm', { details }),
          confirmLabel: t('packs.installAndAllow'),
          destructive: true,
        })
        if (!approved) { setStatus(t('packs.installCancelled')); setBusy(null); return }
      }
      const installed = await installCapabilityPack(source.trim(), profile, requiresApproval)
      setStatus(t('packs.installed', { id: installed.packId, version: installed.packVersion }))
      setSource(''); setPreview(null); await reload()
    } catch (error) { setStatus(errorMessage(error)); setBusy(null) }
  }

  const toggle = async (pack: InstalledCapabilityPack, enabled: boolean) => {
    setBusy(pack.packId)
    try { await toggleCapabilityPack(pack.packId, enabled); await reload() }
    catch (error) { setStatus(errorMessage(error)); setBusy(null) }
  }

  const doctor = async (pack: InstalledCapabilityPack) => {
    setBusy(pack.packId)
    try {
      const result = await doctorCapabilityPack(pack.packId)
      setHealth(current => ({ ...current, [pack.packId]: result }))
    } catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const upgrade = async (pack: InstalledCapabilityPack) => {
    setBusy(pack.packId); setStatus('')
    try {
      const plan = await planCapabilityPackUpgrade(pack.packId)
      const changed = plan.pack.version !== pack.packVersion || plan.pack.source.commit !== pack.commit
      if (!changed) { setStatus(t('packs.alreadyUpToDate', { id: pack.packId })); return }
      const sensitive = plan.sensitivePermissions.length > 0 || plan.executableFiles.length > 0
      if (sensitive) {
        const approved = await dialog.confirm({
          message: t('packs.upgradeConfirm', {
            id: pack.packId,
            sensitive: String(plan.sensitivePermissions.length),
            executables: String(plan.executableFiles.length),
          }),
          confirmLabel: t('packs.upgradeAndAllow'),
          destructive: true,
        })
        if (!approved) { setStatus(t('packs.upgradeCancelled')); return }
      }
      const upgraded = await upgradeCapabilityPack(pack.packId, sensitive)
      setStatus(t('packs.upgraded', { id: upgraded.packId, version: upgraded.packVersion }))
      await reload()
    } catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const remove = async (pack: InstalledCapabilityPack) => {
    if (!await dialog.confirm({ message: t('packs.removeConfirm', { id: pack.packId }), confirmLabel: t('common.delete'), destructive: true })) return
    setBusy(pack.packId)
    try { await removeCapabilityPack(pack.packId); setStatus(t('packs.removed', { id: pack.packId })); await reload() }
    catch (error) { setStatus(errorMessage(error)); setBusy(null) }
  }

  const activateMcp = async (pack: InstalledCapabilityPack) => {
    const approved = await dialog.confirm({
      message: t('packs.activateMcpConfirm', { id: pack.packId }),
      confirmLabel: t('packs.activateMcpConfirmLabel'),
      destructive: true,
    })
    if (!approved) return
    setBusy(pack.packId); setStatus('')
    try {
      const servers = await activateCapabilityPackMcp(pack.packId, true)
      setStatus(t('packs.mcpActivated', { count: servers.filter(server => server.configured).length }))
    } catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const deactivateMcp = async (pack: InstalledCapabilityPack) => {
    setBusy(pack.packId); setStatus('')
    try { await deactivateCapabilityPackMcp(pack.packId); setStatus(t('packs.mcpDeactivated', { id: pack.packId })) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const openGraph = async (componentId: string) => {
    setBusy(componentId); setStatus('')
    try { setGraph(await getCapabilityWorkflowGraph(componentId)) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const runWorkflow = async () => {
    if (!graph) return
    setBusy(graph.id); setStatus('')
    try { setWorkflowRun(await runCapabilityWorkflow(graph.id, {})) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const resumeWorkflow = async () => {
    if (!workflowRun) return
    setBusy(workflowRun.id); setStatus('')
    try { setWorkflowRun(await resumeCapabilityWorkflow(workflowRun.id, true)) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  const cancelWorkflow = async () => {
    if (!workflowRun) return
    setBusy(workflowRun.id); setStatus('')
    try { setWorkflowRun(await cancelCapabilityWorkflow(workflowRun.id)) }
    catch (error) { setStatus(errorMessage(error)) }
    finally { setBusy(null) }
  }

  return (
    <section className="skills-browser" aria-label={t('packs.aria')}>
      <div className="skills-toolbar">
        <div><h2>{t('packs.heading')}</h2><small>{t('packs.enabledCount', { enabled: packs.filter(pack => pack.enabled).length, total: packs.length })}</small></div>
      </div>
      <p className="skills-help">{t('packs.help')}</p>
      <div style={{ display: 'grid', gridTemplateColumns: 'minmax(220px, 1fr) auto auto', gap: 8, marginBottom: 12 }}>
        <input value={source} onChange={event => { setSource(event.target.value); setPreview(null) }} placeholder={t('packs.sourcePlaceholder')} aria-label={t('packs.sourceAria')} />
        <button type="button" className="secondary-btn" disabled={!source.trim() || busy !== null} onClick={() => void inspect()}>{t('packs.preview')}</button>
        <button type="button" className="btn-primary" disabled={!source.trim() || busy !== null} onClick={() => void install()}>{t('packs.install')}</button>
      </div>
      {preview && <div className="skills-help" role="status">
        <strong>{preview.pack.name} {preview.pack.version}</strong> — {t('packs.previewSummary', { count: preview.selectedComponentCount, adapter: preview.pack.adapter })}
        {preview.pack.permissions.length > 0 && <> {t('packs.previewPermissions', { list: preview.pack.permissions.join(', ') })}</>}
        {preview.executableFiles.length > 0 && <><br />{t('packs.previewExecutables', { count: preview.executableFiles.length })}</>}
        {preview.pack.warnings.length > 0 && <><br />{t('packs.previewWarnings', { list: preview.pack.warnings.join(' · ') })}</>}
      </div>}
      {status && <div className="settings-status" role="status">{status}</div>}
      {graph && <section className="skills-help" aria-label={t('packs.graphAria', { id: graph.id })} style={{ marginBottom: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}><strong>{t('packs.graphTitle', { id: graph.id })}</strong><span>{t('packs.graphStats', { nodes: graph.nodes.length, edges: graph.edges.length })}</span><button type="button" className="btn-primary" style={{ marginLeft: 'auto' }} disabled={busy !== null} onClick={() => void runWorkflow()}>{t('packs.run')}</button><button type="button" className="secondary-btn" onClick={() => { setGraph(null); setWorkflowRun(null) }}>{t('common.close')}</button></div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 6, overflowX: 'auto', padding: '10px 0' }}>
          {graph.nodes.map((node, index) => <div key={node.id} style={{ display: 'contents' }}>
            {index > 0 && <span aria-hidden="true">→</span>}
            <div className="skill-scope-badge" title={JSON.stringify(node.config)}><strong>{node.id}</strong><br />{node.kind}</div>
          </div>)}
        </div>
        <small>{t('packs.graphMeta', { dsl: graph.dslVersion, validator: graph.validatorVersion })}</small>
        {workflowRun && <div role="status" style={{ marginTop: 10, display: 'grid', gap: 6 }}>
          <strong>{t('packs.runState', { state: workflowRun.state })}</strong>
          <small>{t('packs.runSteps', { count: workflowRun.steps.length, id: workflowRun.id })}</small>
          <div style={{ display: 'flex', gap: 7 }}>
            {workflowRun.state === 'waiting_approval' && <button type="button" className="btn-primary" disabled={busy !== null} onClick={() => void resumeWorkflow()}>{t('packs.approveResume')}</button>}
            {!['completed', 'cancelled', 'failed'].includes(workflowRun.state) && <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => void cancelWorkflow()}>{t('common.cancel')}</button>}
          </div>
        </div>}
      </section>}
      <div className="skills-list">
        {busy === 'load' ? <div className="skills-empty">{t('packs.loading')}</div> : packs.length === 0 ? <div className="skills-empty">{t('packs.empty')}</div> : packs.map(pack => (
          <PackCard key={pack.packId} pack={pack} busy={busy === pack.packId || busy?.startsWith(`${pack.packId}/`) === true} health={health[pack.packId]} onToggle={enabled => void toggle(pack, enabled)} onDoctor={() => void doctor(pack)} onUpgrade={() => void upgrade(pack)} onActivateMcp={() => void activateMcp(pack)} onDeactivateMcp={() => void deactivateMcp(pack)} onRemove={() => void remove(pack)} onGraph={componentId => void openGraph(componentId)} />
        ))}
      </div>
    </section>
  )
}
