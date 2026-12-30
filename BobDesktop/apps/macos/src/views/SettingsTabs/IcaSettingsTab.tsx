import { useEffect, useState } from 'react'
import { errorMessage } from '../../lib/errorMessage'
import { clearSessionSecret, hasSessionSecret, setSessionSecret, testIcaPrediction } from '../../lib/ipc'
import { useAppDialog } from '../../components/AppDialog'
import { Heading, Card, SettingsFields, SelectRow, StatusRow } from './SettingsShared'
import { releaseDefaultAgentProvider, releaseInferenceSources } from '../../lib/releaseAgentSupport'

const ICA_SECRET = 'ica_api_key'
const OPENAI_SECRET = 'openai_api_key'
const ANTHROPIC_SECRET = 'anthropic_api_key'
const CUSTOM_LLM_SECRET = 'custom_llm_api_key'
const EFFORTS = ['low', 'medium', 'high'] as const
const OLLAMA_URL = 'http://127.0.0.1:11434/v1'
const ICA_URL = 'https://api.servicesessentials.ibm.com/v1'
const OPENAI_URL = 'https://api.openai.com/v1'
const ANTHROPIC_URL = 'https://api.anthropic.com/v1'

type CustomPresetId = 'openai' | 'anthropic' | 'other'

const CUSTOM_PRESETS: { id: CustomPresetId; url: string }[] = [
  { id: 'openai', url: OPENAI_URL },
  { id: 'anthropic', url: ANTHROPIC_URL },
]

function normalizePresetUrl(url: string): string {
  return url.trim().replace(/\/+$/, '')
}

function detectCustomPreset(url: string): CustomPresetId {
  const normalized = normalizePresetUrl(url)
  if (normalized === OPENAI_URL) return 'openai'
  if (normalized === ANTHROPIC_URL) return 'anthropic'
  return 'other'
}

function vaultSecretFor(kind: 'ica' | 'ollama' | 'custom' | string | undefined, preset: CustomPresetId): string {
  if (kind === 'custom') {
    if (preset === 'openai') return OPENAI_SECRET
    if (preset === 'anthropic') return ANTHROPIC_SECRET
    return CUSTOM_LLM_SECRET
  }
  return ICA_SECRET
}

function emptyProfile(apiUrl: string) {
  return {
    apiUrl,
    defaultModel: '',
    reasoningEffort: 'medium' as const,
    knownModels: [] as string[],
    verifiedUrl: '',
  }
}

function presetUrl(preset: CustomPresetId): string {
  if (preset === 'openai') return OPENAI_URL
  if (preset === 'anthropic') return ANTHROPIC_URL
  return ''
}

export default function IcaSettingsTab(props: any) {
  const {
    t, settings, change, changeMany, settingsError, showTransientStatus,
  } = props
  const dialog = useAppDialog()
  const loadingLabel = t('common.loading')
  const allowedKinds = releaseInferenceSources() as Array<'ica' | 'ollama' | 'custom'>
  const [apiKey, setApiKey] = useState('')
  const [keyPresent, setKeyPresent] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testMessage, setTestMessage] = useState<string | null>(null)
  const [testSample, setTestSample] = useState<string | null>(null)
  const [testOk, setTestOk] = useState<boolean | null>(null)
  const localOllama = settings?.icaEndpointKind === 'ollama' || (() => {
    try {
      const url = new URL(settings?.icaApiUrl ?? '')
      return url.protocol === 'http:' && (url.hostname === '127.0.0.1' || url.hostname === 'localhost' || url.hostname === '[::1]')
        && url.port === '11434' && url.pathname.replace(/\/$/, '') === '/v1'
    } catch { return false }
  })()
  const customPreset = detectCustomPreset(settings?.icaApiUrl ?? '')
  const endpointKind = settings?.icaEndpointKind === 'custom' ||
    (!localOllama && !!settings?.icaApiUrl && settings.icaApiUrl.replace(/\/$/, '') !== ICA_URL)
    ? 'custom'
    : (settings?.icaEndpointKind === 'ollama' || localOllama ? 'ollama' : 'ica')
  const credentialSecret = vaultSecretFor(endpointKind, customPreset)

  const apply = changeMany ?? ((patch: Record<string, unknown>) => {
    Object.entries(patch).forEach(([key, value]) => change(key, value))
  })

  const switchSource = (kind: 'ica' | 'ollama' | 'custom') => {
    if (!allowedKinds.includes(kind)) return
    if (!settings || settings.icaEndpointKind === kind) return
    // Only three independent profiles: ica | ollama | custom (one active Custom preset).
    const profiles = {
      ...settings.icaProfiles,
      [settings.icaEndpointKind]: {
        apiUrl: settings.icaApiUrl,
        defaultModel: settings.icaDefaultModel,
        reasoningEffort: settings.icaReasoningEffort,
        knownModels: settings.icaKnownModels,
        verifiedUrl: settings.icaVerifiedUrl,
      },
    }
    const next = profiles[kind] ?? emptyProfile(
      kind === 'ollama' ? OLLAMA_URL : kind === 'ica' ? ICA_URL : OPENAI_URL,
    )
    apply({
      icaProfiles: profiles,
      icaEndpointKind: kind,
      icaApiUrl: next.apiUrl,
      icaVerifiedUrl: next.verifiedUrl,
      icaKnownModels: next.knownModels,
      icaDefaultModel: next.defaultModel,
      icaReasoningEffort: next.reasoningEffort,
    })
    setTestMessage(null)
  }

  useEffect(() => {
    if (!settings || allowedKinds.length === 0 || allowedKinds.includes(settings.icaEndpointKind)) return
    switchSource(allowedKinds[0])
  }, [settings?.icaEndpointKind, allowedKinds.join(',')])

  /** Mutual exclusivity: switching preset replaces the single `custom` slot (URL + models + verified). Keys stay in separate vault slots so the status row stays honest. */
  const applyCustomPreset = (preset: CustomPresetId) => {
    if (!settings || settings.icaEndpointKind !== 'custom') return
    if (preset === customPreset) return
    apply({
      icaApiUrl: presetUrl(preset),
      icaVerifiedUrl: '',
      icaKnownModels: [],
      icaDefaultModel: '',
      icaProfiles: {
        ...settings.icaProfiles,
        custom: emptyProfile(presetUrl(preset)),
      },
    })
    setApiKey('')
    setKeyPresent(false)
    setTestMessage(null)
    setTestSample(null)
    setTestOk(null)
  }

  const refreshKey = () => {
    setKeyPresent(false)
    void hasSessionSecret(credentialSecret)
      .then(setKeyPresent)
      .catch(() => setKeyPresent(false))
  }

  useEffect(() => {
    refreshKey()
  }, [credentialSecret])

  const saveKey = async () => {
    const secret = apiKey.trim()
    if (!secret) return
    try {
      await setSessionSecret(credentialSecret, secret)
      setApiKey('')
      setKeyPresent(true)
      change('icaVerifiedUrl', '')
      change('agentProvider', releaseDefaultAgentProvider())
      showTransientStatus(t('settings.icaKeySaved'))
    } catch (error) {
      showTransientStatus(errorMessage(error, t('settings.icaTestFailed')))
    }
  }

  const clearKey = async () => {
    if (!await dialog.confirm({
      message: t('settings.icaClearKeyConfirm'),
      confirmLabel: t('settings.icaClearKey'),
      destructive: true,
    })) return
    try {
      await clearSessionSecret(credentialSecret)
      setKeyPresent(false)
      change('icaVerifiedUrl', '')
      change('agentProvider', releaseDefaultAgentProvider())
      showTransientStatus(t('settings.vaultKeyCleared'))
    } catch (error) {
      showTransientStatus(errorMessage(error))
    }
  }

  const runPrediction = async () => {
    setTesting(true)
    setTestMessage(null)
    setTestSample(null)
    try {
      const result = await testIcaPrediction({
        apiUrl: settings?.icaApiUrl,
        apiKey: localOllama ? undefined : apiKey.trim() || undefined,
        model: settings?.icaDefaultModel,
      })
      if (result.verifiedUrl) change('icaVerifiedUrl', result.verifiedUrl)
      change('icaKnownModels', result.models)
      if (result.defaultModel) {
        change('icaDefaultModel', result.defaultModel)
      }
      setTestOk(result.ok)
      setTestMessage(result.message)
      setTestSample(result.sample ?? null)
      if (apiKey.trim() && !localOllama) {
        await setSessionSecret(credentialSecret, apiKey.trim())
        setApiKey('')
        setKeyPresent(true)
      }
      showTransientStatus(t('settings.icaTestOk'))
    } catch (error) {
      setTestOk(false)
      setTestMessage(errorMessage(error, t('settings.icaTestFailed')))
      showTransientStatus(errorMessage(error, t('settings.icaTestFailed')))
    } finally {
      setTesting(false)
    }
  }

  return (
    <>
      <Heading
        title={allowedKinds.length === 1
          ? t(allowedKinds[0] === 'ica' ? 'composer.providerIca' : allowedKinds[0] === 'ollama' ? 'composer.providerOllama' : 'composer.providerCustom')
          : t('settings.icaHeading')}
        description={allowedKinds.length === 3
          ? t('settings.icaDesc')
          : t('settings.releaseSourcesDesc', {
              sources: allowedKinds.map(kind => t(kind === 'ica' ? 'composer.providerIca' : kind === 'ollama' ? 'composer.providerOllama' : 'composer.providerCustom')).join(', '),
            })}
      />
      <SettingsFields settings={settings} error={settingsError} loadingLabel={loadingLabel}>
        {s => (
          <>
            {allowedKinds.length > 1 && <Card title={t('settings.icaSourcesHeading')}>
              <p className="settings-note">{t('settings.releaseSourcesDesc', {
                sources: allowedKinds.map(kind => t(kind === 'ica' ? 'composer.providerIca' : kind === 'ollama' ? 'composer.providerOllama' : 'composer.providerCustom')).join(', '),
              })}</p>
              <div className="settings-actions">
                {allowedKinds.includes('ica') && <button type="button" className={s.icaEndpointKind === 'ica' ? 'btn-primary' : 'secondary-btn'} onClick={() => switchSource('ica')}>{t('settings.icaUseIbm')}</button>}
                {allowedKinds.includes('ollama') && <button type="button" className={s.icaEndpointKind === 'ollama' ? 'btn-primary' : 'secondary-btn'} onClick={() => switchSource('ollama')}>{t('settings.icaUseOllama')}</button>}
                {allowedKinds.includes('custom') && <button type="button" className={s.icaEndpointKind === 'custom' ? 'btn-primary' : 'secondary-btn'} onClick={() => switchSource('custom')}>{t('settings.icaUseCustom')}</button>}
              </div>
              {localOllama && <StatusRow title={t('settings.icaOllamaLocal')} value={t('settings.icaOllamaNoKey')} ok />}
            </Card>}
            <Card title={t('settings.icaApiHeading')}>
              {s.icaEndpointKind === 'custom' && (
                <>
                  <p className="settings-note">{t('settings.customPresetDesc')}</p>
                  <label className="settings-row">
                    <div>
                      <strong>{t('settings.customPresetHeading')}</strong>
                      <small>{t('settings.customPresetExclusive')}</small>
                    </div>
                    <select
                      aria-label={t('settings.customPresetHeading')}
                      value={customPreset}
                      onChange={event => applyCustomPreset(event.target.value as CustomPresetId)}
                    >
                      <option value="openai">{t('settings.customPresetOpenAI')}</option>
                      <option value="anthropic">{t('settings.customPresetAnthropic')}</option>
                      <option value="other">{t('settings.customPresetOther')}</option>
                    </select>
                  </label>
                </>
              )}
              <label className="settings-row">
                <div>
                  <strong>{t('settings.icaApiUrl')}</strong>
                  <small>{t('settings.icaApiUrlDesc')}</small>
                </div>
                <input
                  type="url"
                  aria-label={t('settings.icaApiUrl')}
                  value={s.icaApiUrl}
                  onChange={event => change('icaApiUrl', event.target.value)}
                  placeholder={
                    s.icaEndpointKind === 'custom'
                      ? (customPreset === 'anthropic' ? ANTHROPIC_URL : OPENAI_URL)
                      : ICA_URL
                  }
                />
              </label>
              <StatusRow
                title={t('settings.localVault')}
                value={keyPresent ? t('settings.inferenceKeyPresent') : t('settings.noSavedKey')}
                ok={keyPresent}
              />
              {keyPresent && !localOllama && (
                <div className="settings-actions">
                  <button className="danger-link" onClick={() => void clearKey()}>{t('settings.icaClearKey')}</button>
                </div>
              )}
              {!localOllama && <div className="vault-secret-fields">
                <strong>{keyPresent ? t('settings.replaceSavedKey') : t('settings.icaSaveKey')}</strong>
                <input
                  type="password"
                  aria-label={t('settings.icaApiKey')}
                  value={apiKey}
                  onChange={event => setApiKey(event.target.value)}
                  placeholder={t('settings.icaApiKey')}
                />
                <button className="btn-primary" disabled={!apiKey.trim()} onClick={() => void saveKey()}>
                  {t('settings.saveInVault')}
                </button>
              </div>}
              {!localOllama && <p className="settings-note">{t('settings.icaRemoteKeyNote')}</p>}
              <div className="settings-actions">
                <button
                  type="button"
                  className="btn-primary"
                  disabled={testing || (!localOllama && !keyPresent && !apiKey.trim())}
                  aria-busy={testing}
                  onClick={() => void runPrediction()}
                >
                  {testing
                    ? <><span className="task-spinner" aria-hidden="true" />{t('settings.icaTesting')}</>
                    : t('settings.icaTest')}
                </button>
              </div>
              {testMessage && (
                <StatusRow
                  title={t('settings.icaPrediction')}
                  value={testMessage}
                  ok={testOk === true}
                />
              )}
              {testSample && <p className="settings-note">{t('settings.icaPredictionSample')}: {testSample}</p>}
            </Card>
            <Card title={t('settings.icaModelsHeading')}>
              <SelectRow
                title={s.icaEndpointKind === 'ica' ? t('settings.icaDefaultModel') : t('settings.defaultModel')}
                description={t('settings.icaDefaultModelDesc')}
                value={s.icaKnownModels.includes(s.icaDefaultModel) ? s.icaDefaultModel : ''}
                onChange={value => change('icaDefaultModel', value)}
              >
                {(s.icaKnownModels.length === 0 || !s.icaKnownModels.includes(s.icaDefaultModel)) && (
                  <option value="">{t('settings.icaDefaultModelEmpty')}</option>
                )}
                {s.icaKnownModels.map((model: string) => (
                  <option key={model} value={model}>{model}</option>
                ))}
              </SelectRow>
              {s.icaEndpointKind === 'custom' && (
                <label className="settings-row">
                  <div>
                    <strong>{t('settings.customModelId')}</strong>
                    <small>{t('settings.customModelIdDesc')}</small>
                  </div>
                  <input
                    type="text"
                    aria-label={t('settings.customModelId')}
                    value={s.icaDefaultModel}
                    maxLength={200}
                    onChange={event => change('icaDefaultModel', event.target.value)}
                    placeholder="gpt-5.6-terra-cursor"
                  />
                </label>
              )}
              <SelectRow
                title={t('settings.icaReasoningEffort')}
                description={t('settings.icaReasoningEffortDesc')}
                value={s.icaReasoningEffort}
                onChange={value => change('icaReasoningEffort', value)}
              >
                {EFFORTS.map(effort => (
                  <option key={effort} value={effort}>{effort}</option>
                ))}
              </SelectRow>
            </Card>
            <div className="settings-warning">{t('settings.secretsPersistenceWarning')}</div>
          </>
        )}
      </SettingsFields>
    </>
  )
}
