import { useEffect, useMemo, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { FolderOpen } from 'lucide-react'
import {
  deleteSkill, getSkills, openPreviewResource, saveSkill, setSkillEnabled,
} from '../lib/ipc'
import { PluginIcon, resolveSkillIcon } from '../components/PluginIcon'
import { LoadErrorBanner } from '../components/LoadErrorBanner'
import { errorMessage } from '../lib/errorMessage'
import { groupSkillsForDisplay, isBuiltinSkill, isIcaSkill, sortSkillsForDisplay } from '../lib/builtinCatalog'
import { formatCatalogDate } from '../lib/formatDate'
import type { WorkspaceSkill } from '@bob-work/shared-types'
import { useT } from '../i18n'
import { useAppStore } from '../stores/appStore'
import { useAppDialog } from '../components/AppDialog'
import { useTransientStatus } from '../hooks/useTransientStatus'

type SkillPanel = 'closed' | 'detail' | 'editor'
type SkillFilter = 'all' | 'personal' | 'ica' | 'builtin'

const skillKey = (skill: WorkspaceSkill) => `${skill.scope}:${skill.slug}`
const scopeLabel = (scope: string, t: (key: any) => string) => ({
  'global-bob': 'Bob · Personal',
  'global-agents': 'Agents · Personal',
  'global-claude': 'SKILL.md · Personal',
  'global-ica': 'ICA',
  'workspace-bob': 'Bob · Project',
  'workspace-agents': 'Agents · Project',
  'workspace-claude': 'SKILL.md · Project',
}[scope] ?? scope)

const skillScopeLabel = (skill: WorkspaceSkill, t: (key: any) => string) =>
  isIcaSkill(skill) ? t('skills.scopeIca') : isBuiltinSkill(skill) ? t('skills.scopeBuiltin') : scopeLabel(skill.scope, t)

/** Personal Bob skills can be deleted from the list; built-ins and nested children cannot. */
const canDeleteSkill = (skill: WorkspaceSkill) =>
  !skill.parentSlug
  && !isBuiltinSkill(skill)
  && (skill.scope === 'global-bob' || skill.scope === 'workspace-bob')

function workspaceRootForSkill(skill: WorkspaceSkill): string | undefined {
  if (skill.scope !== 'workspace-bob') return undefined
  const marker = '/.bob/skills/'
  const index = skill.sourcePath.indexOf(marker)
  if (index <= 0) return undefined
  return skill.sourcePath.slice(0, index)
}

function childCount(skill: WorkspaceSkill) {
  return skill.childSkills?.length ?? 0
}

function skillPackagePath(skill: WorkspaceSkill): string {
  return skill.sourcePath.replace(/[\\/][^\\/]+$/, '') || skill.sourcePath
}


export default function ExtensionsView() {
  const t = useT()
  const dialog = useAppDialog()
  const navigate = useNavigate()
  const location = useLocation()
  const requestedSkillSlug = (location.state as { skillSlug?: string } | null)?.skillSlug
  const [skills, setSkills] = useState<WorkspaceSkill[]>([])
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState<unknown>(null)
  const [skillForm, setSkillForm] = useState({ slug: '', description: '', content: '' })
  const [editingSkill, setEditingSkill] = useState<string | null>(null)
  const [selectedSkillKey, setSelectedSkillKey] = useState<string | null>(null)
  const [skillPanel, setSkillPanel] = useState<SkillPanel>('closed')
  const [skillSearch, setSkillSearch] = useState('')
  const [skillFilter, setSkillFilter] = useState<SkillFilter>('all')
  const [togglingSkill, setTogglingSkill] = useState<string | null>(null)
  const [status, setStatus] = useTransientStatus(3000)

  const load = async () => {
    setLoadError(null)
    try {
      const nextSkills = await getSkills()
      setSkills(nextSkills)
      return nextSkills
    } catch (error) {
      setLoadError(error)
      return []
    } finally {
      setLoading(false)
    }
  }
  useEffect(() => { void load() }, [])

  useEffect(() => {
    if (!requestedSkillSlug || skills.length === 0) return
    const needle = requestedSkillSlug.toLocaleLowerCase()
    const match = skills.find(skill => skill.slug.toLocaleLowerCase() === needle)
      ?? skills.flatMap(skill => skill.childSkills ?? []).find(skill =>
        skill.slug.toLocaleLowerCase() === needle
        || skill.slug.toLocaleLowerCase().endsWith(`/${needle}`)
        || skill.name.toLocaleLowerCase() === needle)
      ?? skills.find(skill => skill.name.toLocaleLowerCase() === needle)
      ?? skills.find(skill => skill.slug.toLocaleLowerCase().endsWith(`-${needle}`))
    if (!match) return
    setSelectedSkillKey(skillKey(match))
    setSkillPanel('detail')
  }, [requestedSkillSlug, skills])

  const selectedSkill = useMemo(() => {
    if (!selectedSkillKey) return null
    for (const skill of skills) {
      if (skillKey(skill) === selectedSkillKey) return skill
      const child = skill.childSkills?.find(item => skillKey(item) === selectedSkillKey)
      if (child) return child
    }
    return null
  }, [selectedSkillKey, skills])
  const parentOfSelected = useMemo(() => {
    if (!selectedSkill?.parentSlug) return null
    return skills.find(skill => skill.slug === selectedSkill.parentSlug) ?? null
  }, [selectedSkill, skills])
  const skillFilterAvailability = useMemo(() => {
    const topLevel = skills.filter(skill => !skill.parentSlug)
    return {
      personal: topLevel.some(skill => !isIcaSkill(skill) && !isBuiltinSkill(skill)),
      ica: topLevel.some(skill => isIcaSkill(skill)),
      builtin: topLevel.some(skill => isBuiltinSkill(skill) && !isIcaSkill(skill)),
    }
  }, [skills])

  useEffect(() => {
    if (skillFilter === 'all') return
    if (!skillFilterAvailability[skillFilter]) setSkillFilter('all')
  }, [skillFilter, skillFilterAvailability])

  const visibleSkills = useMemo(() => {
    const query = skillSearch.trim().toLocaleLowerCase()
    const topLevel = skills.filter(skill => !skill.parentSlug)
    const byKind = topLevel.filter(skill => {
      if (skillFilter === 'personal') return !isIcaSkill(skill) && !isBuiltinSkill(skill)
      if (skillFilter === 'ica') return isIcaSkill(skill)
      if (skillFilter === 'builtin') return isBuiltinSkill(skill) && !isIcaSkill(skill)
      return true
    })
    const filtered = query
      ? byKind.filter(skill => {
          const haystack = [
            skill.name,
            skill.description,
            skill.slug,
            ...(skill.childSkills ?? []).flatMap(child => [child.name, child.description, child.slug]),
          ].join(' ').toLocaleLowerCase()
          return haystack.includes(query)
        })
      : byKind
    return sortSkillsForDisplay(filtered)
  }, [skillFilter, skillSearch, skills])
  const visibleSections = useMemo(() => groupSkillsForDisplay(visibleSkills), [visibleSkills])

  const openSkillDetail = (skill: WorkspaceSkill) => {
    setSelectedSkillKey(skillKey(skill))
    setSkillPanel('detail')
  }

  const startSkillChat = (initialPrompt?: string) => {
    setSkillPanel('closed')
    useAppStore.getState().setBuilderSession({
      kind: 'skill_builder',
      brief: initialPrompt || t('skills.createPrompt'),
      guided: false,
    })
    navigate('/chat', { state: { mode: 'skill_builder', ...(initialPrompt ? { initialPrompt } : {}) } })
  }

  const openCreateSkill = () => {
    setEditingSkill(null)
    setSelectedSkillKey(null)
    setSkillForm({ slug: '', description: '', content: '' })
    setSkillPanel('editor')
  }

  const editSkill = (skill: WorkspaceSkill) => {
    setEditingSkill(skill.slug)
    setSelectedSkillKey(skillKey(skill))
    setSkillForm({ slug: skill.slug, description: skill.description, content: skill.content })
    setSkillPanel('editor')
  }

  const closeSkillPanel = () => {
    setSkillPanel('closed')
    setEditingSkill(null)
    setSkillForm({ slug: '', description: '', content: '' })
  }

  const openSkillFolder = async (skill: WorkspaceSkill) => {
    try {
      await openPreviewResource(skillPackagePath(skill))
    } catch (error) {
      setStatus(errorMessage(error, t('skills.openFolderFailed')))
    }
  }

  const persistSkill = async () => {
    setStatus('')
    try {
      const saved = await saveSkill({ ...skillForm })
      await load()
      setSelectedSkillKey(skillKey(saved))
      setSkillForm({ slug: '', description: '', content: '' })
      setEditingSkill(null)
      setSkillPanel('detail')
      setStatus(t('skills.savedStatus'))
    } catch (error) { setStatus(errorMessage(error)) }
  }

  const toggleSkill = async (skill: WorkspaceSkill, enabled: boolean) => {
    const key = skillKey(skill)
    setTogglingSkill(key)
    setStatus('')
    const patchTree = (items: WorkspaceSkill[], value: boolean): WorkspaceSkill[] =>
      items.map(item => {
        if (skillKey(item) === key) return { ...item, enabled: value }
        if (!item.childSkills?.length) return item
        return {
          ...item,
          childSkills: item.childSkills.map(child =>
            skillKey(child) === key ? { ...child, enabled: value } : child,
          ),
        }
      })
    setSkills(current => patchTree(current, enabled))
    try {
      await setSkillEnabled(
        skill.slug,
        skill.scope,
        enabled,
        workspaceRootForSkill(skill),
      )
      setStatus(enabled ? t('skills.enabledStatus', { name: skill.name }) : t('skills.disabledStatus', { name: skill.name }))
    } catch (error) {
      setSkills(current => patchTree(current, !enabled))
      setStatus(errorMessage(error))
    } finally {
      setTogglingSkill(null)
    }
  }

  const removeSkill = async (skill: WorkspaceSkill) => {
    if (!await dialog.confirm({ message: t('skills.deleteConfirm', { name: skill.name }), confirmLabel: t('common.delete'), destructive: true })) return
    setStatus('')
    try {
      await deleteSkill(skill.slug, workspaceRootForSkill(skill))
      if (selectedSkillKey === skillKey(skill)) {
        setSelectedSkillKey(null)
        closeSkillPanel()
      }
      await load()
      setStatus(t('skills.deletedStatus', { name: skill.name }))
    } catch (error) {
      setStatus(errorMessage(error))
    }
  }

  return <div style={{ display: 'flex', flexDirection: 'column', height: '100%' }}>
    <div className="topbar titlebar-drag" data-tauri-drag-region>
      <strong>{t('skills.title')}</strong>
      <div className="titlebar-no-drag" style={{ marginLeft: 'auto', display: 'flex', gap: 7 }}>
        <button type="button" className="secondary-btn" onClick={() => startSkillChat(t('skills.importPrompt'))}>{t('skills.importSkill')}</button>
        <button type="button" className="secondary-btn" onClick={openCreateSkill}>{t('skills.formButton')}</button>
        <button className="btn-primary" onClick={() => startSkillChat()}>{t('skills.newSkill')}</button>
      </div>
    </div>
    <LoadErrorBanner error={loadError} onRetry={() => { setLoading(true); void load() }} fallback={t('skills.loadFailed')} />
    <div className="extensions-content">
      <div className={`skills-workspace ${skillPanel !== 'closed' ? 'has-panel' : ''}`}>
        <section className="skills-browser">
          <div className="skills-toolbar">
            <div><h2>{t('skills.title')}</h2><small>{t('skills.enabledCount', { enabled: skills.filter(skill => !skill.parentSlug && skill.enabled).length, total: skills.filter(skill => !skill.parentSlug).length })}</small></div>
            <div className="skills-filter-pills" role="toolbar" aria-label={t('skills.title')}>
              {([
                ['all', 'skills.filterAll', true],
                ['personal', 'skills.filterPersonal', skillFilterAvailability.personal],
                ['ica', 'skills.filterIca', skillFilterAvailability.ica],
                ['builtin', 'skills.filterBuiltin', skillFilterAvailability.builtin],
              ] as const).filter(([, , visible]) => visible).map(([value, labelKey]) => (
                <button
                  type="button"
                  className={`filter-pill ${skillFilter === value ? 'active' : ''}`}
                  key={value}
                  aria-pressed={skillFilter === value}
                  onClick={() => setSkillFilter(value)}
                >
                  {t(labelKey)}
                </button>
              ))}
            </div>
          </div>
          <div className="skill-search-wrap">
            <span aria-hidden="true">⌕</span>
            <input value={skillSearch} onChange={event => setSkillSearch(event.target.value)} placeholder={t('skills.searchPlaceholder')} aria-label={t('skills.searchPlaceholder')} />
          </div>
          <p className="skills-help">
            {t('skills.helpChat')}{' '}
            {t('skills.helpBuiltin')}
          </p>
          <div className="skills-list">
            {loadError ? null : loading ? <div className="task-empty">{t('common.loading')}</div> : visibleSkills.length === 0 ? <div className="task-empty">{skills.length === 0 ? t('skills.empty') : t('skills.noneFound')}</div> : visibleSections.map(section => (
              <div className="skills-list-section" key={section.id} data-testid={`skill-section-${section.id}`}>
                <h3 className="skills-list-section-title">{t(section.titleKey)}</h3>
                {section.skills.map(skill => {
              const key = skillKey(skill)
              const deletable = canDeleteSkill(skill)
              return <div className={`skill-list-row ${selectedSkillKey === key || selectedSkill?.parentSlug === skill.slug ? 'selected' : ''} ${skill.enabled ? '' : 'disabled'}`} key={key}>
                <button className="skill-row-main" onClick={() => openSkillDetail(skill)}>
                  <PluginIcon icon={resolveSkillIcon(skill)} size="md" className="skill-row-icon" />
                  <span className="skill-row-copy"><strong>{skill.name}</strong><small>{skill.description || 'Aucune description'}</small></span>
                  <span className="skill-row-badges">
                    {childCount(skill) > 0 ? <span className="skill-nested-badge">{t('skills.nestedCount', { count: childCount(skill) })}</span> : null}
                    {isBuiltinSkill(skill) && !isIcaSkill(skill) ? <span className="skill-builtin-badge">{t('skills.builtinBadge')}</span> : null}
                    <span className="skill-scope-badge">{skillScopeLabel(skill, t)}</span>
                  </span>
                </button>
                {deletable && (
                  <button
                    type="button"
                    className="skill-row-delete-btn"
                    title={`Supprimer ${skill.name}`}
                    aria-label={`Supprimer le skill ${skill.name}`}
                    onClick={event => {
                      event.stopPropagation()
                      void removeSkill(skill)
                    }}
                  >
                    Supprimer
                  </button>
                )}
                <label className="skill-switch" title={skill.enabled ? t('common.disable') : t('common.enable')}>
                  <input type="checkbox" checked={skill.enabled} disabled={togglingSkill === key} aria-label={t('skills.toggleSkill', { action: skill.enabled ? t('common.disable') : t('common.enable'), name: skill.name })} onChange={event => void toggleSkill(skill, event.target.checked)} />
                  <span aria-hidden="true" />
                </label>
              </div>
            })}
              </div>
            ))}
          </div>
        </section>

        {skillPanel === 'detail' && selectedSkill && <aside className="skill-detail-panel" aria-label={t('skills.detailAria', { name: selectedSkill.name })}>
          <div className="skill-panel-heading">
            <div className="skill-detail-title"><PluginIcon icon={resolveSkillIcon(selectedSkill)} size="lg" className="skill-row-icon" /><div><h2>{selectedSkill.name}{isIcaSkill(selectedSkill) ? <span className="skill-builtin-badge">ICA</span> : isBuiltinSkill(selectedSkill) ? <span className="skill-builtin-badge">{t('skills.builtinBadge')}</span> : null}</h2><small>{selectedSkill.slug}</small></div></div>
            <div className="skill-panel-heading-actions">
              <button className="icon-btn" title={t('skills.openFolder')} aria-label={t('skills.openFolder')} onClick={() => void openSkillFolder(selectedSkill)}><FolderOpen size={16} aria-hidden="true" /></button>
              <button className="icon-btn" aria-label={t('skills.closeDetails')} onClick={closeSkillPanel}>×</button>
            </div>
          </div>
          {parentOfSelected ? (
            <button type="button" className="skill-parent-link" onClick={() => openSkillDetail(parentOfSelected)}>
              ← {t('skills.backToParent', { name: parentOfSelected.name })}
            </button>
          ) : null}
          <div className="skill-detail-status">
            <div><strong>{selectedSkill.enabled ? t('skills.enabledLabel') : t('skills.disabledLabel')}</strong><small>{selectedSkill.enabled ? t('skills.enabledHint') : t('skills.disabledHint')}</small></div>
            <label className="skill-switch">
              <input type="checkbox" checked={selectedSkill.enabled} disabled={togglingSkill === skillKey(selectedSkill)} aria-label={t('skills.toggleSkill', { action: selectedSkill.enabled ? t('common.disable') : t('common.enable'), name: selectedSkill.name })} onChange={event => void toggleSkill(selectedSkill, event.target.checked)} />
              <span aria-hidden="true" />
            </label>
          </div>
          <section className="skill-detail-section"><h3>Description</h3><p>{selectedSkill.description || 'Aucune description.'}</p></section>
          <section className="skill-detail-section"><h3>Source</h3><dl>
            <div><dt>{t('skills.typeLabel')}</dt><dd>{selectedSkill.parentSlug ? t('skills.nestedType') : isIcaSkill(selectedSkill) ? t('skills.typeIca') : isBuiltinSkill(selectedSkill) ? t('skills.typeBuiltin') : t('skills.typePersonal')}</dd></div>
            {selectedSkill.parentSlug ? <div><dt>{t('skills.parent')}</dt><dd>{selectedSkill.parentSlug}</dd></div> : null}
            {selectedSkill.relativePath ? <div><dt>{t('skills.relativePath')}</dt><dd>{selectedSkill.relativePath}</dd></div> : null}
            <div><dt>{t('skills.scopeLabel')}</dt><dd>{skillScopeLabel(selectedSkill, t)}</dd></div>
            {selectedSkill.createdAt ? (
              <div>
                <dt>{isBuiltinSkill(selectedSkill) ? t('skills.availableSince') : t('skills.createdAt')}</dt>
                <dd>{formatCatalogDate(selectedSkill.createdAt)}</dd>
              </div>
            ) : null}
            {selectedSkill.updatedAt && selectedSkill.updatedAt !== selectedSkill.createdAt ? (
              <div><dt>{t('skills.updatedAt')}</dt><dd>{formatCatalogDate(selectedSkill.updatedAt)}</dd></div>
            ) : null}
            <div><dt>Fichier</dt><dd title={selectedSkill.sourcePath}>{selectedSkill.sourcePath}</dd></div>
          </dl></section>
          {(selectedSkill.childSkills?.length ?? 0) > 0 ? (
            <section className="skill-detail-section" aria-label={t('skills.nestedHeading')}>
              <h3>{t('skills.nestedHeading')}</h3>
              <p className="skill-nested-hint">{t('skills.nestedHint')}</p>
              <ul className="skill-nested-list">
                {selectedSkill.childSkills!.map(child => (
                  <li key={skillKey(child)}>
                    <button type="button" className="skill-nested-item" onClick={() => openSkillDetail(child)}>
                      <PluginIcon icon={resolveSkillIcon(child)} size="sm" className="skill-row-icon" />
                      <span className="skill-nested-copy">
                        <strong>{child.name}</strong>
                        <small>{child.description || child.slug}</small>
                      </span>
                      <span className="skill-nested-meta">{child.enabled ? t('skills.enabledShort') : t('skills.disabledShort')}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
          <section className="skill-detail-section skill-instructions"><h3>Instructions</h3><pre>{selectedSkill.content || 'Aucune instruction.'}</pre></section>
          {canDeleteSkill(selectedSkill) && <div className="skill-panel-actions"><button className="secondary-btn" onClick={() => editSkill(selectedSkill)}>Modifier</button><button className="danger-link" onClick={() => void removeSkill(selectedSkill)}>Supprimer</button></div>}
        </aside>}

        {skillPanel === 'editor' && <aside className="skill-detail-panel skill-editor-panel" aria-label={editingSkill ? t('skills.editSkill') : t('skills.createSkill')}>
          <div className="skill-panel-heading"><div><h2>{editingSkill ? t('skills.editSkill') : t('skills.formTitle')}</h2><small>{editingSkill ? t('skills.formEditHint') : t('skills.formCreateHint')}</small></div><button className="icon-btn" aria-label={t('skills.closeEditor')} onClick={closeSkillPanel}>×</button></div>
          <label>Identifiant<input value={skillForm.slug} disabled={!!editingSkill} onChange={event => setSkillForm(value => ({ ...value, slug: event.target.value.toLowerCase().replace(/[^a-z0-9-]/g, '-') }))} placeholder="analyse-contrats" /></label>
          <label>
            Description
            <small style={{ display: 'block', marginTop: 3, color: 'var(--text-muted)', fontWeight: 400 }}>
              En 1–2 phrases : ce que le skill fait pour l’utilisateur.
            </small>
            <input value={skillForm.description} onChange={event => setSkillForm(value => ({ ...value, description: event.target.value }))} placeholder={t('skills.descriptionPlaceholder')} />
          </label>
          <label>{t('skills.instructionsLabel')}<textarea rows={14} value={skillForm.content} onChange={event => setSkillForm(value => ({ ...value, content: event.target.value }))} placeholder={t('skills.instructionsPlaceholder')} /></label>
          <div className="skill-panel-actions"><button className="btn-primary" disabled={!skillForm.slug || !skillForm.description || !skillForm.content} onClick={() => void persistSkill()}>{t('common.save')}</button><button className="secondary-btn" onClick={closeSkillPanel}>{t('skills.back')}</button></div>
        </aside>}
      </div>
      {status && <div className="settings-status">{status}</div>}
    </div>

  </div>
}
