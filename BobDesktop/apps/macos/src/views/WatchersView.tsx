import { useCallback, useEffect, useState } from 'react'
import { Eye, Plus, Pause, Play, Pencil, Copy, Trash2, History, ExternalLink } from 'lucide-react'
import { listen } from '@tauri-apps/api/event'
import { useNavigate } from 'react-router-dom'
import type { Project } from '@bob-work/shared-types'
import { createWatcher, deleteWatcher, duplicateWatcher, getProjects, getWatcherRuns, getWatchers, getWatcherStatus, setWatcherState, testWatcher, updateWatcher } from '../lib/ipc'
import { newWatcherInput, type Watcher, type WatcherInput, type WatcherRun, type WatcherStatus } from '../lib/watchers'
import { getVisibleTaskPermissions, taskPermissionIdsForMode } from '../lib/taskPermissions'
import { AGNO_MODES } from '../lib/agnoModes'
import { useT } from '../i18n'
import { useAppDialog } from '../components/AppDialog'
import { ModalOverlay, ModalPanel } from '../components/ModalOverlay'
import { errorMessage } from '../lib/errorMessage'
import './watchers.css'

export function WatcherEditor({ watcher, onClose, onSaved }: { watcher?: Watcher; onClose: () => void; onSaved: () => void }) {
  const t = useT()
  const [form, setForm] = useState<WatcherInput>(() => watcher ? { ...watcher, taskApproval: { ...watcher.taskApproval, allowedPermissions: [...watcher.taskApproval.allowedPermissions] } } : newWatcherInput())
  const [projects, setProjects] = useState<Project[]>([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  useEffect(() => { void getProjects().then(setProjects).catch(e => setError(errorMessage(e))) }, [])
  const set = <K extends keyof WatcherInput>(key: K, value: WatcherInput[K]) => setForm(current => ({ ...current, [key]: value }))
  const permissions = getVisibleTaskPermissions(AGNO_MODES.find(mode => mode.slug === form.mode))
  const submit = async (event: React.FormEvent) => {
    event.preventDefault(); setBusy(true); setError('')
    // Send only the input contract, never persisted id/state/timestamps.
    const input: WatcherInput = {
      name: form.name.trim(), prompt: form.prompt.trim(), triggerKind: 'system.wake',
      projectId: form.projectId || null, mode: form.mode,
      minSleepSeconds: form.minSleepSeconds, cooldownSeconds: form.cooldownSeconds,
      once: form.once, timezone: form.timezone, taskApproval: form.taskApproval,
    }
    try { if (watcher) await updateWatcher(watcher.id, input); else await createWatcher(input); onSaved() }
    catch (e) { setError(errorMessage(e)) } finally { setBusy(false) }
  }
  return <ModalOverlay onClose={onClose} closeOnBackdrop={!busy}>
    <ModalPanel className="watcher-editor" aria-label={t(watcher ? 'watchers.edit' : 'watchers.create')}>
      <form onSubmit={event => void submit(event)}>
        <h2>{t(watcher ? 'watchers.edit' : 'watchers.create')}</h2>
        <label>{t('watchers.name')}<input required maxLength={100} value={form.name} onChange={e => set('name', e.target.value)} autoFocus /></label>
        <label>{t('watchers.trigger')}<select value={form.triggerKind} onChange={() => {}}><option value="system.wake">{t('watchers.wake')}</option></select></label>
        <p className="watcher-hint">{t('watchers.wakeHint')}</p>
        <label>{t('watchers.prompt')}<textarea required maxLength={32000} rows={5} value={form.prompt} onChange={e => set('prompt', e.target.value)} placeholder={t('watchers.promptPlaceholder')} /></label>
        <div className="watcher-fields">
          <label>{t('watchers.project')}<select value={form.projectId || ''} onChange={e => set('projectId', e.target.value || null)}><option value="">{t('watchers.noProject')}</option>{projects.filter(p => !p.archived).map(p => <option value={p.id} key={p.id}>{p.name}</option>)}</select></label>
          <label>{t('watchers.mode')}<select value={form.mode} onChange={e => {
            const mode = e.target.value as WatcherInput['mode']
            setForm(current => ({ ...current, mode, taskApproval: { ...current.taskApproval, allowedPermissions: current.taskApproval.allowedPermissions.filter(id => taskPermissionIdsForMode(mode).includes(id)) } }))
          }}><option value="ask">Ask</option><option value="plan">Plan</option><option value="agent">Agent</option><option value="orchestrator">Orchestrate</option></select></label>
        </div>
        <div className="watcher-fields">
          <label>{t('watchers.minSleep')}<input type="number" min={0} max={604800} required value={form.minSleepSeconds} onChange={e => set('minSleepSeconds', e.target.valueAsNumber)} /></label>
          <label>{t('watchers.cooldown')}<input type="number" min={0} max={604800} required value={form.cooldownSeconds} onChange={e => set('cooldownSeconds', e.target.valueAsNumber)} /></label>
        </div>
        <p className="watcher-hint">{t('watchers.zeroDuration')}</p>
        <label className="watcher-check"><input type="checkbox" checked={form.once} onChange={e => set('once', e.target.checked)} />{t('watchers.once')}</label>
        <details><summary>{t('watchers.permissions')}</summary>
          <label className="watcher-check"><input type="checkbox" checked={form.taskApproval.autoApprovalEnabled} onChange={e => set('taskApproval', { ...form.taskApproval, autoApprovalEnabled: e.target.checked })} />{t('watchers.autoApprove')}</label>
          {permissions.map(permission => <label className="watcher-check" key={permission.id}><input type="checkbox" checked={form.taskApproval.allowedPermissions.includes(permission.id)} onChange={e => set('taskApproval', { ...form.taskApproval, allowedPermissions: e.target.checked ? [...form.taskApproval.allowedPermissions, permission.id] : form.taskApproval.allowedPermissions.filter(id => id !== permission.id) })} />{t(permission.labelKey)}</label>)}
          <p className="watcher-hint">{t('watchers.permissionHint')}</p>
        </details>
        {error && <p role="alert" className="watcher-error">{error}</p>}
        <div className="watcher-actions"><button type="button" className="btn-ghost" disabled={busy} onClick={onClose}>{t('watchers.cancel')}</button><button type="submit" className="btn-primary" disabled={busy || !form.name.trim() || !form.prompt.trim()}>{busy ? '…' : t('watchers.save')}</button></div>
      </form>
    </ModalPanel>
  </ModalOverlay>
}

export default function WatchersView() {
  const t = useT(); const navigate = useNavigate(); const { confirm } = useAppDialog()
  const [watchers, setWatchers] = useState<Watcher[]>([])
  const [status, setStatus] = useState<WatcherStatus | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState<string | null>(null)
  const [editing, setEditing] = useState<Watcher | null | undefined>(undefined)
  const [history, setHistory] = useState<Watcher | null>(null)
  const [runs, setRuns] = useState<WatcherRun[]>([])
  const [historyError, setHistoryError] = useState('')
  const [historyLoading, setHistoryLoading] = useState(false)
  const refresh = useCallback(async () => {
    try { const [items, source] = await Promise.all([getWatchers(), getWatcherStatus()]); setWatchers(items); setStatus(source); setError('') }
    catch (e) { setError(errorMessage(e)) } finally { setLoading(false) }
  }, [])
  useEffect(() => {
    void refresh(); const interval = setInterval(() => void refresh(), 5000)
    const unlisten = listen('watchers-updated', () => void refresh())
    return () => { clearInterval(interval); void unlisten.then(fn => fn()).catch(() => {}) }
  }, [refresh])
  useEffect(() => {
    if (!history) return
    let active = true; setHistoryLoading(true); setRuns([]); setHistoryError('')
    const load = () => getWatcherRuns(history.id).then(items => { if (active) { setRuns(items); setHistoryError('') } }).catch(e => { if (active) setHistoryError(errorMessage(e)) }).finally(() => { if (active) setHistoryLoading(false) })
    void load(); const interval = setInterval(() => void load(), 3000)
    return () => { active = false; clearInterval(interval) }
  }, [history])
  const act = async (id: string, action: () => Promise<unknown>) => {
    setBusy(id); setError(''); try { await action(); await refresh() } catch (e) { setError(errorMessage(e)) } finally { setBusy(null) }
  }
  const fmt = (date?: string | null) => date ? new Date(date).toLocaleString() : '—'
  return <div className="watchers-view">
    <header className="topbar titlebar-drag"><h1><Eye size={20} />Watchers</h1><button type="button" className="btn-primary titlebar-no-drag" onClick={() => setEditing(null)}><Plus size={15} />{t('watchers.create')}</button></header>
    <main className="watchers-content">
      <p>{t('watchers.description')}</p>
      <p className="watcher-hint">{t(status?.available === false ? 'watchers.unavailable' : 'watchers.backgroundHint')}</p>
      {error && <div role="alert" className="watcher-error">{error}<button type="button" onClick={() => void refresh()}>{t('watchers.retry')}</button></div>}
      {loading ? <p role="status">{t('watchers.loading')}</p> : watchers.length === 0 ? <div className="watchers-empty"><Eye size={36} /><h2>{t('watchers.empty')}</h2><p>{t('watchers.emptyHint')}</p><button type="button" className="btn-primary" onClick={() => setEditing(null)}>{t('watchers.create')}</button></div> : <div className="watchers-list">{watchers.map(w => <article className="watcher-card" key={w.id}>
        <div className="watcher-card-head"><h2>{w.name}</h2><span className={`watcher-state ${w.state}`}>{t(w.state === 'active' ? 'watchers.active' : 'watchers.paused')}</span><button role="switch" aria-label={`${t('watchers.enabled')} ${w.name}`} aria-checked={w.state === 'active'} disabled={busy === w.id} onClick={() => void act(w.id, () => setWatcherState(w.id, w.state === 'active' ? 'paused' : 'active'))}>{w.state === 'active' ? <Pause size={16} /> : <Play size={16} />}</button></div>
        <p className="watcher-meta">{t('watchers.wake')} · {w.mode} · {w.once ? t('watchers.once') : t('watchers.recurring')}</p>
        <p className="watcher-prompt">{w.prompt}</p><p className="watcher-meta">{t('watchers.lastEvent')} {fmt(w.lastEventAt)} · {t('watchers.lastRun')} {fmt(w.lastTriggeredAt)}</p>
        <div className="watcher-actions">
          <button type="button" disabled={busy === w.id} onClick={() => setEditing(w)}><Pencil size={14} />{t('watchers.edit')}</button>
          <button type="button" disabled={busy === w.id} onClick={() => void act(w.id, () => duplicateWatcher(w.id, `${w.name.slice(0, 80)} ${t('watchers.copySuffix')}`))}><Copy size={14} />{t('watchers.duplicate')}</button>
          <button type="button" onClick={() => setHistory(w)}><History size={14} />{t('watchers.history')}</button>
          <button type="button" disabled={busy === w.id} onClick={async () => { if (await confirm({ message: t('watchers.testConfirm'), title: t('watchers.test'), confirmLabel: t('watchers.test') })) void act(w.id, async () => { await testWatcher(w.id); setHistory(w) }) }}><Play size={14} />{t('watchers.test')}</button>
          <button type="button" disabled={busy === w.id} onClick={async () => { if (await confirm({ message: t('watchers.deleteConfirm'), title: t('watchers.delete'), confirmLabel: t('watchers.delete'), destructive: true })) void act(w.id, () => deleteWatcher(w.id)) }}><Trash2 size={14} />{t('watchers.delete')}</button>
        </div>
      </article>)}</div>}
    </main>
    {editing !== undefined && <WatcherEditor watcher={editing || undefined} onClose={() => setEditing(undefined)} onSaved={() => { setEditing(undefined); void refresh() }} />}
    {history && <ModalOverlay onClose={() => setHistory(null)}><ModalPanel className="watcher-editor watcher-history" aria-label={t('watchers.history')}><h2>{t('watchers.history')} · {history.name}</h2>
      {historyError && <p role="alert" className="watcher-error">{historyError}</p>}{historyLoading ? <p>{t('watchers.loading')}</p> : runs.length === 0 && <p>{t('watchers.noRuns')}</p>}
      {runs.map(run => <article key={run.id} className="watcher-run"><strong>{t(`watchers.states.${run.state}`)}</strong> · {fmt(run.createdAt)}{run.isTest && <span className="watcher-state">{t('watchers.simulated')}</span>}{run.reason && <p>{run.reason}</p>}{run.conversationId && <button type="button" onClick={() => navigate(`/chat/${run.conversationId}`)}><ExternalLink size={14} />{t('watchers.openConversation')}</button>}</article>)}
      <button type="button" className="btn-ghost" onClick={() => setHistory(null)}>{t('watchers.close')}</button>
    </ModalPanel></ModalOverlay>}
  </div>
}
