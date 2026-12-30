import { useEffect, useRef, useState } from 'react'
import { cancelBobNativeLogin, connectBobNative, disconnectBobNative, getBobConnectionStatus, type BobConnectionStatus } from '../../lib/ipc'
import { useT } from '../../i18n'
import { errorMessage } from '../../lib/errorMessage'
import { useAppDialog } from '../../components/AppDialog'
import { Card, StatusRow } from './SettingsShared'

export function BobNativeConnectionCard({ onChanged, credentialRevision = '' }: { onChanged: () => Promise<unknown>; credentialRevision?: string }) {
  const t = useT()
  const dialog = useAppDialog()
  const [status, setStatus] = useState<BobConnectionStatus | null>(null)
  const [busy, setBusy] = useState<'login' | 'refresh' | 'logout' | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const mounted = useRef(true)
  const busyRef = useRef(busy)
  busyRef.current = busy
  const changed = useRef(onChanged)
  const lastCredentialRevision = useRef(credentialRevision)
  changed.current = onChanged
  const refresh = async (force = true) => {
    setBusy('refresh'); setError('')
    try {
      const next = await getBobConnectionStatus(force)
      if (mounted.current) setStatus(next)
      await changed.current()
    } catch (e) { if (mounted.current) setError(errorMessage(e)) }
    finally { if (mounted.current) setBusy(null) }
  }
  useEffect(() => {
    mounted.current = true
    void refresh(false)
    const interval = window.setInterval(() => { if (!busyRef.current) void refresh(false) }, 30_000)
    return () => {
      mounted.current = false; window.clearInterval(interval)
      if (busyRef.current === 'login') void cancelBobNativeLogin().catch(() => {})
    }
  }, [])
  useEffect(() => {
    if (!busy && lastCredentialRevision.current !== credentialRevision) {
      lastCredentialRevision.current = credentialRevision
      void refresh(false)
    }
  }, [credentialRevision, busy])
  const login = async () => {
    setBusy('login'); setError(''); setNotice('')
    try {
      const next = await connectBobNative()
      if (mounted.current) { setStatus(next); setNotice(t(next.native.protectedAccess === false && !next.automationReady ? 'bobConnection.protectedRequired' : 'bobConnection.connected')) }
      window.dispatchEvent(new Event('bob-shell-changed'))
      await changed.current()
    } catch (e) { if (mounted.current) setError(errorMessage(e)) }
    finally { if (mounted.current) setBusy(null) }
  }
  const logout = async () => {
    if (!await dialog.confirm({ message: t('bobConnection.logoutConfirm'), confirmLabel: t('bobConnection.logout'), destructive: true })) return
    setBusy('logout'); setError(''); setNotice('')
    try {
      const result = await disconnectBobNative()
      if (result === 'native_session_inactive') { await refresh(); if (mounted.current) setNotice(t('bobConnection.alreadyInactive')) }
      else if (mounted.current) setNotice(t('bobConnection.terminalOpened'))
    } catch (e) { if (mounted.current) setError(errorMessage(e)) }
    finally { if (mounted.current) setBusy(null) }
  }
  return <Card title={t('bobConnection.title')}>
    <p className="settings-note">{t('bobConnection.description')}</p>
    <StatusRow title={t('bobConnection.interactive')} value={status ? t(`bobConnection.state_${status.native.state}`) : t('common.loading')} ok={status ? status.native.state === 'authenticated' : undefined} loading={busy === 'refresh' && !status} />
    <StatusRow title={t('bobConnection.shared')} value={status ? t(`bobConnection.storage_${status.native.sharedStorage}`) : '—'} />
    <StatusRow title={t('bobConnection.protected')} value={t(status?.automationReady ? 'bobConnection.protectedKey' : status?.native.protectedAccess === true ? 'bobConnection.protectedReady' : status?.native.protectedAccess === false ? 'bobConnection.protectedRequired' : 'bobConnection.protectedUnknown')} />
    <StatusRow title={t('bobConnection.automation')} value={status ? t(`bobConnection.automation_${status.automationSource}`) : '—'} ok={status?.automationReady} />
    <p className="settings-note">{t('bobConnection.automationNote')}</p>
    <p className="settings-note">{t('bobConnection.priority')}</p>
    {error && <p role="alert" className="settings-warning">{error}</p>}
    {notice && <p role="status" className="settings-note">{notice}</p>}
    {busy === 'login' && <p role="status">{t('bobConnection.waiting')}</p>}
    <div className="settings-actions">
      <button className="btn-primary" disabled={!!busy || status?.native.state === 'unsupported'} onClick={() => void login()}>{t('bobConnection.login')}</button>
      {busy === 'login' && <button className="secondary-btn" onClick={() => void cancelBobNativeLogin().catch(e => setError(errorMessage(e)))}>{t('common.cancel')}</button>}
      <button className="secondary-btn" disabled={!!busy || status?.native.state !== 'authenticated'} onClick={() => void logout()}>{t('bobConnection.logout')}</button>
      <button className="secondary-btn" disabled={!!busy} onClick={() => void refresh()}>{t('bobConnection.refresh')}</button>
    </div>
  </Card>
}
