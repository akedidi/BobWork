import { useCallback, useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import {
  getMovesSnapshot,
  saveMovesSettings,
  type MovesSettings,
} from '../../lib/ipc'
import { errorMessage } from '../../lib/errorMessage'
import { Card, ToggleRow } from './SettingsShared'

type Props = { t: (key: string) => string }

export default function BotProactivityCard({ t }: Props) {
  const [settings, setSettings] = useState<MovesSettings | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  const refresh = useCallback(() => {
    void getMovesSnapshot()
      .then(snapshot => {
        setSettings(snapshot.settings)
        setError('')
      })
      .catch(err => setError(errorMessage(err)))
  }, [])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    refresh()
    void listen('moves-updated', () => {
      if (!disposed) refresh()
    })
      .then(stop => {
        if (disposed) stop()
        else unlisten = stop
      })
      .catch(() => undefined)
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [refresh])

  const patch = async (next: Partial<MovesSettings>) => {
    if (!settings || busy) return
    setBusy(true)
    setError('')
    const previous = settings
    const draft = { ...settings, ...next }
    setSettings(draft)
    try {
      const saved = await saveMovesSettings(draft)
      setSettings(saved)
    } catch (err) {
      setSettings(previous)
      setError(errorMessage(err))
      refresh()
    } finally {
      setBusy(false)
    }
  }

  const enabled = Boolean(settings?.enabled)

  return (
    <Card>
      <p className="settings-note">{t('settings.botProactivityDesc')}</p>
      <p className="settings-note">{t('settings.botProactivityOnboarding')}</p>
      <ToggleRow
        title={t('settings.botProactivityEnable')}
        description={t('settings.botProactivityEnableDesc')}
        value={enabled}
        disabled={busy || !settings}
        onChange={value =>
          void patch(
            value
              ? {
                  enabled: true,
                  includeConversations: true,
                  projectIdeasEnabled: true,
                  includeIntegrations: true,
                  includeProjects: true,
                  includeTasks: true,
                }
              : { enabled: false },
          )
        }
      />
      {enabled && settings && (
        <>
          <ToggleRow
            title={t('settings.botProactivityHistory')}
            description={t('settings.botProactivityHistoryDesc')}
            value={Boolean(settings.includeConversations && settings.projectIdeasEnabled)}
            disabled={busy}
            onChange={value =>
              void patch({
                includeConversations: value,
                projectIdeasEnabled: value,
              })
            }
          />
          <ToggleRow
            title={t('settings.botProactivityIntegrations')}
            description={t('settings.botProactivityIntegrationsDesc')}
            value={Boolean(settings.includeIntegrations)}
            disabled={busy}
            onChange={value => void patch({ includeIntegrations: value })}
          />
          <ToggleRow
            title={t('settings.botProactivityJobWatch')}
            description={t('settings.botProactivityJobWatchDesc')}
            value={Boolean(settings.jobWatchEnabled)}
            disabled={busy}
            onChange={value => void patch({ jobWatchEnabled: value, enabled: value ? true : settings.enabled })}
          />
          <p className="settings-note">{t('settings.botProactivityCloud')}</p>
          <ToggleRow
            title={t('settings.botProactivityCloudOptIn')}
            description={t('settings.botProactivityCloudOptInDesc')}
            value={Boolean(settings.cloudAlwaysOnOptIn)}
            disabled={busy}
            onChange={value => void patch({ cloudAlwaysOnOptIn: value })}
          />
        </>
      )}
      {error && (
        <p className="settings-note" role="alert">
          {error}
        </p>
      )}
    </Card>
  )
}
