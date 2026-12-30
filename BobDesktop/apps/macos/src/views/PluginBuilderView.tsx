import { useMemo, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { useAppStore } from '../stores/appStore'
import {
  EMPTY_PLUGIN_DRAFT,
  PLUGIN_BUILDER_STEPS,
  PLUGIN_PERMISSION_OPTIONS,
  PLUGIN_TOOL_OPTIONS,
  PLUGIN_CONVERSATION_PROMPT,
  buildPluginGenerationPrompt,
  canAdvancePluginBuilder,
  pluginBuilderStepIndex,
  toggleList,
  type PluginBuilderDraft,
  type PluginBuilderStep,
  type PluginTrigger,
  type PluginToolId,
  type PluginPermissionId,
} from '../lib/pluginBuilder'
import { useT } from '../i18n'

const STEP_KEY: Record<PluginBuilderStep, string> = {
  objectif: 'pluginBuilder.stepObjectif',
  declencheur: 'pluginBuilder.stepDeclencheur',
  outils: 'pluginBuilder.stepOutils',
  permissions: 'pluginBuilder.stepPermissions',
  apercu: 'pluginBuilder.stepApercu',
}

const TOOL_LABEL_KEY: Record<PluginToolId, string> = {
  mcp: 'pluginBuilder.toolMcp',
  cli: 'pluginBuilder.toolCli',
  shell: 'pluginBuilder.toolShell',
  'bundled-bin': 'pluginBuilder.toolBundledBin',
  api: 'pluginBuilder.toolApi',
  oauth: 'pluginBuilder.toolOauth',
  web: 'pluginBuilder.toolWeb',
  'computer-use': 'pluginBuilder.toolComputerUse',
  chrome: 'pluginBuilder.toolChrome',
}

const TOOL_HINT_KEY: Record<PluginToolId, string> = {
  mcp: 'pluginBuilder.toolHintMcp',
  cli: 'pluginBuilder.toolHintCli',
  shell: 'pluginBuilder.toolHintShell',
  'bundled-bin': 'pluginBuilder.toolHintBundledBin',
  api: 'pluginBuilder.toolHintApi',
  oauth: 'pluginBuilder.toolHintOauth',
  web: 'pluginBuilder.toolHintWeb',
  'computer-use': 'pluginBuilder.toolHintComputerUse',
  chrome: 'pluginBuilder.toolHintChrome',
}

const PERM_LABEL_KEY: Record<PluginPermissionId, string> = {
  'file.read': 'pluginBuilder.permFileRead',
  'file.write': 'pluginBuilder.permFileWrite',
  'network.request': 'pluginBuilder.permNetwork',
  'command.execute': 'pluginBuilder.permCommand',
  'mcp.connect': 'pluginBuilder.permMcp',
  'browser.control': 'pluginBuilder.permBrowser',
}

export default function PluginBuilderView() {
  const t = useT()
  const navigate = useNavigate()
  const setBuilderSession = useAppStore(s => s.setBuilderSession)
  const [step, setStep] = useState<PluginBuilderStep>('objectif')
  const [draft, setDraft] = useState<PluginBuilderDraft>(EMPTY_PLUGIN_DRAFT)
  const index = pluginBuilderStepIndex(step)
  const preview = useMemo(() => {
    const trigger = draft.trigger === 'manual'
      ? t('pluginBuilder.previewTriggerManual')
      : draft.trigger === 'event'
        ? t('pluginBuilder.previewTriggerEvent')
        : t('pluginBuilder.previewTriggerSchedule', {
            schedule: draft.schedule.trim() || t('pluginBuilder.previewScheduleFallback'),
          })
    return {
      name: draft.name.trim() || t('pluginBuilder.previewUntitled'),
      description: draft.description.trim() || '—',
      trigger,
      tools: draft.tools.map(id => t(TOOL_LABEL_KEY[id])),
      permissions: draft.permissions.map(id => t(PERM_LABEL_KEY[id])),
      io: [
        draft.inputs.trim() && t('pluginBuilder.previewInputs', { value: draft.inputs.trim() }),
        draft.outputs.trim() && t('pluginBuilder.previewOutputs', { value: draft.outputs.trim() }),
      ].filter(Boolean).join('\n') || t('pluginBuilder.previewIoEmpty'),
    }
  }, [draft, t])
  const canNext = canAdvancePluginBuilder(step, draft)

  const goNext = () => {
    if (!canNext) return
    const next = PLUGIN_BUILDER_STEPS[index + 1]
    if (next) setStep(next)
  }

  const goBack = () => {
    const prev = PLUGIN_BUILDER_STEPS[index - 1]
    if (prev) setStep(prev)
    else navigate('/plugins')
  }

  const generate = () => {
    const brief = buildPluginGenerationPrompt(draft)
    setBuilderSession({ kind: 'plugin_builder', brief, guided: true })
    navigate('/chat', {
      state: {
        mode: 'plugin_builder',
        initialPrompt: brief,
      },
    })
  }

  const triggers: Array<[PluginTrigger, string]> = [
    ['manual', t('pluginBuilder.triggerManual')],
    ['schedule', t('pluginBuilder.triggerSchedule')],
    ['event', t('pluginBuilder.triggerEvent')],
  ]

  return (
    <div className="plugin-builder">
      <div className="topbar titlebar-drag" data-tauri-drag-region>
        <span className="topbar-title">{t('pluginBuilder.title')}</span>
      </div>
      <div className="plugin-builder-body">
        <ol className="plugin-builder-steps" aria-label={t('pluginBuilder.stepsAria')}>
          {PLUGIN_BUILDER_STEPS.map((item, itemIndex) => (
            <li key={item} className={itemIndex === index ? 'active' : itemIndex < index ? 'done' : ''}>
              <button type="button" disabled={itemIndex > index} onClick={() => setStep(item)}>
                {itemIndex + 1}. {t(STEP_KEY[item])}
              </button>
            </li>
          ))}
        </ol>

        {step === 'objectif' && (
          <section className="plugin-builder-panel">
            <h1>{t('pluginBuilder.goalTitle')}</h1>
            <p>{t('pluginBuilder.goalDesc')}</p>
            <p className="settings-note">
              {t('pluginBuilder.goalChatLead')}
              <button
                type="button"
                className="link-btn"
                onClick={() => {
                  const brief = PLUGIN_CONVERSATION_PROMPT
                  setBuilderSession({ kind: 'plugin_builder', brief, guided: false })
                  navigate('/chat', { state: { mode: 'plugin_builder', initialPrompt: brief } })
                }}
              >
                {t('pluginBuilder.goalChatLink')}
              </button>
              {t('pluginBuilder.goalChatTrail')}
            </p>
            <label>
              {t('pluginBuilder.name')}
              <input
                value={draft.name}
                onChange={event => setDraft(current => ({ ...current, name: event.target.value }))}
                placeholder={t('pluginBuilder.namePlaceholder')}
              />
            </label>
            <label>
              {t('pluginBuilder.benefit')}
              <textarea
                rows={3}
                value={draft.description}
                onChange={event => setDraft(current => ({ ...current, description: event.target.value }))}
                placeholder={t('pluginBuilder.benefitPlaceholder')}
              />
            </label>
            <label>
              {t('pluginBuilder.audience')}
              <input
                value={draft.audience}
                onChange={event => setDraft(current => ({ ...current, audience: event.target.value }))}
                placeholder={t('pluginBuilder.audiencePlaceholder')}
              />
            </label>
          </section>
        )}

        {step === 'declencheur' && (
          <section className="plugin-builder-panel">
            <h1>{t('pluginBuilder.triggerTitle')}</h1>
            {triggers.map(([value, label]) => (
              <label key={value} className="plugin-builder-choice">
                <input
                  type="radio"
                  name="trigger"
                  checked={draft.trigger === value}
                  onChange={() => setDraft(current => ({ ...current, trigger: value }))}
                />
                {label}
              </label>
            ))}
            {draft.trigger === 'schedule' && (
              <label>
                {t('pluginBuilder.schedule')}
                <input
                  value={draft.schedule}
                  onChange={event => setDraft(current => ({ ...current, schedule: event.target.value }))}
                  placeholder={t('pluginBuilder.schedulePlaceholder')}
                />
              </label>
            )}
            <label>
              {t('pluginBuilder.inputs')}
              <input
                value={draft.inputs}
                onChange={event => setDraft(current => ({ ...current, inputs: event.target.value }))}
                placeholder={t('pluginBuilder.inputsPlaceholder')}
              />
            </label>
            <label>
              {t('pluginBuilder.outputs')}
              <input
                value={draft.outputs}
                onChange={event => setDraft(current => ({ ...current, outputs: event.target.value }))}
                placeholder={t('pluginBuilder.outputsPlaceholder')}
              />
            </label>
          </section>
        )}

        {step === 'outils' && (
          <section className="plugin-builder-panel">
            <h1>{t('pluginBuilder.toolsTitle')}</h1>
            <p>{t('pluginBuilder.toolsDesc')}</p>
            {PLUGIN_TOOL_OPTIONS.map(option => (
              <label key={option.id} className="plugin-builder-choice">
                <input
                  type="checkbox"
                  checked={draft.tools.includes(option.id)}
                  onChange={() => setDraft(current => {
                    const tools = toggleList(current.tools, option.id)
                    const needsExec = tools.some(id => id === 'cli' || id === 'shell' || id === 'bundled-bin')
                    const permissions: PluginBuilderDraft['permissions'] =
                      needsExec && !current.permissions.includes('command.execute')
                        ? [...current.permissions, 'command.execute']
                        : current.permissions
                    return { ...current, tools, permissions }
                  })}
                />
                <span>
                  <strong>{t(TOOL_LABEL_KEY[option.id])}</strong>
                  <small>{t(TOOL_HINT_KEY[option.id])}</small>
                </span>
              </label>
            ))}
          </section>
        )}

        {step === 'permissions' && (
          <section className="plugin-builder-panel">
            <h1>{t('pluginBuilder.permsTitle')}</h1>
            <p>{t('pluginBuilder.permsDesc')}</p>
            {PLUGIN_PERMISSION_OPTIONS.map(option => (
              <label key={option.id} className="plugin-builder-choice">
                <input
                  type="checkbox"
                  checked={draft.permissions.includes(option.id)}
                  onChange={() => setDraft(current => ({
                    ...current,
                    permissions: toggleList(current.permissions, option.id),
                  }))}
                />
                {t(PERM_LABEL_KEY[option.id])}
              </label>
            ))}
          </section>
        )}

        {step === 'apercu' && (
          <section className="plugin-builder-panel" aria-label={t('pluginBuilder.previewAria')}>
            <h1>{t('pluginBuilder.previewTitle')}</h1>
            <dl className="plugin-builder-preview">
              <div><dt>{t('pluginBuilder.previewName')}</dt><dd>{preview.name}</dd></div>
              <div><dt>{t('pluginBuilder.previewBenefit')}</dt><dd>{preview.description}</dd></div>
              <div><dt>{t('pluginBuilder.previewTrigger')}</dt><dd>{preview.trigger}</dd></div>
              <div><dt>{t('pluginBuilder.previewTools')}</dt><dd>{preview.tools.join(' · ')}</dd></div>
              <div><dt>{t('pluginBuilder.previewPermissions')}</dt><dd>{preview.permissions.join(' · ')}</dd></div>
              <div><dt>{t('pluginBuilder.previewFlow')}</dt><dd style={{ whiteSpace: 'pre-wrap' }}>{preview.io}</dd></div>
            </dl>
            <p className="settings-note">
              {t('pluginBuilder.previewNote')}
            </p>
          </section>
        )}

        <div className="plugin-builder-actions">
          <button type="button" className="secondary-btn" onClick={goBack}>
            {index === 0 ? t('common.cancel') : t('pluginBuilder.back')}
          </button>
          {step !== 'apercu' ? (
            <button type="button" className="btn-primary" disabled={!canNext} onClick={goNext}>
              {t('pluginBuilder.continue')}
            </button>
          ) : (
            <button type="button" className="btn-primary" onClick={generate}>
              {t('pluginBuilder.generate')}
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
