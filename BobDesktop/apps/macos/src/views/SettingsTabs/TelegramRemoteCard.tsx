import './TelegramRemoteCard.css'
import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { openUrl } from '@tauri-apps/plugin-opener'
import { createTelegramRemotePairing, disconnectTelegramRemote, getTelegramRemoteStatus, saveTelegramRemoteToken, setTelegramRemoteEnabled, setTelegramRemoteLogo, type TelegramRemoteStatus } from '../../lib/ipc'
import { errorMessage } from '../../lib/errorMessage'
import { Card, ToggleRow } from './SettingsShared'

export default function TelegramRemoteCard({ t }: { t: (key: string) => string }) {
  const [status, setStatus] = useState<TelegramRemoteStatus | null>(null)
  const [token, setToken] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [logoNote, setLogoNote] = useState('')
  const [pairing, setPairing] = useState<{ code: string; url: string; expiresAt: number } | null>(null)
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const apply = (next: TelegramRemoteStatus) => { if (!disposed) { setStatus(next); if (next.pairedUser || !next.enabled) setPairing(null) } }
    const refresh = () => void getTelegramRemoteStatus().then(apply).catch(e => { if (!disposed) setError(errorMessage(e)) })
    refresh()
    void listen<TelegramRemoteStatus>('telegram-remote-status', event => apply(event.payload)).then(stop => { if (disposed) stop(); else unlisten = stop }).catch(() => undefined)
    const timer = window.setInterval(() => { refresh(); setNow(Date.now()) }, 3000)
    return () => { disposed = true; unlisten?.(); window.clearInterval(timer) }
  }, [])
  const perform = async (action: () => Promise<TelegramRemoteStatus>) => {
    setBusy(true); setError('')
    try { const next = await action(); setStatus(next); if (next.pairedUser || !next.enabled) setPairing(null) }
    catch (e) { setError(errorMessage(e)) }
    finally { setBusy(false) }
  }
  const save = () => perform(async () => { const result = await saveTelegramRemoteToken(token); setToken(''); return result })
  const applyLogo = async () => {
    setBusy(true); setError(''); setLogoNote('')
    try { await setTelegramRemoteLogo(); setLogoNote(t('settings.telegramLogoDone')) }
    catch (e) { setError(errorMessage(e)) }
    finally { setBusy(false) }
  }
  const pair = async () => {
    setBusy(true); setError('')
    try { const next = await createTelegramRemotePairing(); setPairing({ ...next, expiresAt: Date.now() + next.expiresInSeconds * 1000 }) }
    catch (e) { setError(errorMessage(e)) }
    finally { setBusy(false) }
  }
  const expired = Boolean(pairing && pairing.expiresAt <= now)
  return <Card title={t('settings.telegramHeading')}>
    <p className="settings-note">{t('settings.telegramDesc')}</p>
    <div className="telegram-token-row">
      <input aria-label={t('settings.telegramToken')} type="password" autoComplete="off" value={token} onChange={e => setToken(e.target.value)} placeholder={status?.tokenConfigured ? t('settings.telegramTokenSaved') : t('settings.telegramToken')} disabled={busy} />
      <button className="btn btn-secondary" disabled={busy || !token.trim()} onClick={() => void save()}>{t('settings.telegramSave')}</button>
    </div>
    <p className="settings-note">{t('settings.telegramTokenHint')}</p>
    <ToggleRow title={t('settings.telegramEnable')} description={t('settings.telegramEnableDesc')} value={Boolean(status?.enabled)} disabled={busy || !status?.tokenConfigured} onChange={enabled => void perform(() => setTelegramRemoteEnabled(enabled))} />
    {status?.tokenConfigured && <div className="telegram-token-row">
      <button className="btn btn-secondary" disabled={busy} onClick={() => void applyLogo()}>{t('settings.telegramLogo')}</button>
      {logoNote && <span className="settings-note" role="status">{logoNote}</span>}
    </div>}
    {status?.enabled && <div className="telegram-status" role="status">
      <strong>{status.botUsername ? `@${status.botUsername}` : t('settings.telegramHeading')}</strong>
      <span>{status.pairedUser ? `${t('settings.telegramPaired')} ${status.pairedUser}` : t('settings.telegramWaiting')}</span>
      <span>{status.state === 'error' ? t('settings.telegramUnavailable') : status.state === 'ready' ? t('settings.telegramConnected') : status.state === 'connecting' ? t('settings.remoteStarting') : ''}</span>
      {status.pairedUser
        ? <button className="btn btn-secondary" disabled={busy} onClick={() => void perform(disconnectTelegramRemote)}>{t('settings.telegramDisconnect')}</button>
        : <button className="btn btn-primary" disabled={busy} onClick={() => void pair()}>{t('settings.telegramPair')}</button>}
      {pairing && <div className="telegram-pairing">
        <p>{expired ? t('settings.telegramExpired') : t('settings.telegramPairHint')}</p>
        {!expired && <><code>{`/start ${pairing.code}`}</code><button className="btn btn-secondary" onClick={() => void openUrl(pairing.url).catch(e => setError(errorMessage(e)))}>{t('settings.telegramOpen')}</button></>}
      </div>}
    </div>}
    {(error || status?.error) && <p className="settings-note" role="alert">{error || status?.error}</p>}
    <p className="settings-note">{t('settings.telegramPrivacy')}</p>
  </Card>
}
