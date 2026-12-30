import { sessionExecutionStatus } from '@bob-work/chat-display'
import * as SecureStore from 'expo-secure-store'
import * as Notifications from 'expo-notifications'
import Constants from 'expo-constants'
import * as Device from 'expo-device'
import React, { createContext, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { AppState } from 'react-native'
import EventSource, { type EventSourceListener } from 'react-native-sse'
import { ApiError, BobApi, CONNECTION_TIMEOUT_MS, isConnectionFailure, mergeConnectionFromRemote, parseConnectionLink, refreshConnectionFromServer } from '../api'
import { deviceLanguage, Language, translate, TranslationKey } from '../i18n'
import { desktopStore } from '../remote/device'
import type { DesktopLibrary, DesktopProfile } from '../remote/desktops'
import type { Approval, Bootstrap, Connection, LiveEnvelope, SyncSnapshot, UsageStatus } from '../types'

Notifications.setNotificationHandler({
  handleNotification: async () => ({ shouldPlaySound: true, shouldSetBadge: false, shouldShowBanner: true, shouldShowList: true }),
})

const LANGUAGE_KEY = 'bob_mobile_language_v1'
const UNREAD_KEY = 'bob_mobile_unread_conversations_v1'
const DEV_CONNECTION_LINK = __DEV__ ? process.env.EXPO_PUBLIC_BOB_MOBILE_DEV_LINK : undefined
const DEV_FORCE_CONNECTION = __DEV__ && process.env.EXPO_PUBLIC_BOB_MOBILE_DEV_FORCE_LINK === '1'
export const USAGE_REFRESH_INTERVAL_MS = 60_000

interface AppContextValue {
  openRemoteResult: (desktopId: string, conversationId: string) => Promise<void>
  ready: boolean
  connection: Connection | null
  api: BobApi | null
  bootstrap: Bootstrap | null
  usage: UsageStatus | null
  history: SyncSnapshot | null
  historyLoading: boolean
  historyError: boolean
  connected: boolean
  liveConnected: boolean
  liveEvents: LiveEnvelope[]
  approvals: Approval[]
  notificationConversationId: string | null
  unreadConversationIds: string[]
  language: Language
  t: (key: TranslationKey, params?: Record<string, string | number>) => string
  desktops: DesktopProfile[]
  activeDesktopId: string | null
  switchingDesktop: boolean
  desktopLibraryError: boolean
  retryDesktops: () => void
  selectDesktop: (id: string) => Promise<void>
  renameDesktop: (id: string, name: string) => Promise<void>
  removeDesktop: (id: string) => Promise<void>
  connect: (link: string, name?: string) => Promise<void>
  disconnect: () => Promise<void>
  setLanguage: (language: Language) => Promise<void>
  refreshBootstrap: () => Promise<void>
  refreshUsage: () => Promise<void>
  refreshHistory: () => Promise<void>
  refreshApprovals: () => Promise<void>
  clearNotificationTarget: () => void
  markConversationRead: (id: string) => void
  setActiveConversationId: (id: string | null) => void
}

export const AppContext = createContext<AppContextValue>(null as never)

async function verifyConnection(api: BobApi) {
  const [health, bootstrap, history, usage] = await Promise.all([
    api.health(CONNECTION_TIMEOUT_MS),
    api.bootstrap(CONNECTION_TIMEOUT_MS),
    api.sync(CONNECTION_TIMEOUT_MS),
    api.usage(CONNECTION_TIMEOUT_MS).catch(() => null),
  ])
  if (health.status !== 'ok' || health.apiVersion !== bootstrap.apiVersion) {
    throw new ApiError('api-unavailable')
  }
  return { bootstrap, history, usage }
}

export function AppProvider({ children, active = true }: { children: React.ReactNode; active?: boolean }) {
  const [ready, setReady] = useState(false)
  const [connection, setConnection] = useState<Connection | null>(null)
  const [bootstrap, setBootstrap] = useState<Bootstrap | null>(null)
  const [usage, setUsage] = useState<UsageStatus | null>(null)
  const [history, setHistory] = useState<SyncSnapshot | null>(null)
  const [historyLoading, setHistoryLoading] = useState(false)
  const [historyError, setHistoryError] = useState(false)
  const [apiConnected, setApiConnected] = useState(false)
  const [liveConnected, setLiveConnected] = useState(false)
  const [liveEvents, setLiveEvents] = useState<LiveEnvelope[]>([])
  const [approvals, setApprovals] = useState<Approval[]>([])
  const [notificationConversationId, setNotificationConversationId] = useState<string | null>(null)
  const [unreadConversationIds, setUnreadConversationIds] = useState<string[]>([])
  const [language, setLanguageState] = useState<Language>(deviceLanguage())
  const [desktopLibraryError, setDesktopLibraryError] = useState(false)
  const [restoreAttempt, setRestoreAttempt] = useState(0)
  const retryDesktops = useCallback(() => { setReady(false); setDesktopLibraryError(false); setRestoreAttempt(n => n + 1) }, [])
  const [desktops, setDesktops] = useState<DesktopProfile[]>([])
  const [activeDesktopId, setActiveDesktopId] = useState<string | null>(null)
  const [switchingDesktop, setSwitchingDesktop] = useState(false)
  const activeDesktopRef = useRef<string | null>(null)
  const desktopOperation = useRef(false)
  const syncing = useRef<Connection | null>(null)
  const pushToken = useRef<string | null>(null)
  const pushQueue = useRef<Promise<unknown>>(Promise.resolve())
  const desktopProfilesRef = useRef(desktops)
  desktopProfilesRef.current = desktops
  const activeConversationId = useRef<string | null>(null)
  const connectionRef = useRef<Connection | null>(null)
  const refreshInFlight = useRef(false)
  connectionRef.current = connection

  const applyLibrary = useCallback((library: DesktopLibrary) => {
    setDesktops(library.profiles); activeDesktopRef.current = library.activeId; setActiveDesktopId(library.activeId)
  }, [])
  const resetRemote = useCallback((next: Connection | null) => {
    connectionRef.current = next; setConnection(next)
    setBootstrap(null); setUsage(null); setHistory(null); setHistoryError(false); setApiConnected(false)
    setLiveConnected(false); setLiveEvents([]); setApprovals([]); setNotificationConversationId(null); setUnreadConversationIds([])
    activeConversationId.current = null; syncing.current = null
  }, [])
  const loadSelected = useCallback(async (initial: Connection, id: string) => {
    const isCurrent = () => connectionRef.current === initial && activeDesktopRef.current === id
    setHistoryLoading(true)
    try {
      let next = initial, snapshot
      try { snapshot = await verifyConnection(new BobApi(next)) }
      catch {
        next = await refreshConnectionFromServer(initial, CONNECTION_TIMEOUT_MS)
        snapshot = await verifyConnection(new BobApi(next))
      }
      if (!isCurrent()) return
      if (next.serverUrl !== initial.serverUrl) {
        const library = await desktopStore.update(id, next)
        if (!isCurrent()) return
        setDesktops(library.profiles); connectionRef.current = next; setConnection(next)
      }
      setBootstrap(snapshot.bootstrap); setUsage(snapshot.usage); setHistory(snapshot.history); setApiConnected(true); setHistoryError(false)
    } catch { if (isCurrent()) { setHistory(null); setApiConnected(false); setHistoryError(true) } }
    finally { if (activeDesktopRef.current === id) setHistoryLoading(false) }
  }, [])

  useEffect(() => {
    let cancelled = false
    void (async () => {
      const [storedLanguage, library] = await Promise.all([SecureStore.getItemAsync(LANGUAGE_KEY), desktopStore.load()])
      if (cancelled) return
      applyLibrary(library)
      if (storedLanguage === 'fr' || storedLanguage === 'en' || storedLanguage === 'es') setLanguageState(storedLanguage)
      if (DEV_CONNECTION_LINK && (DEV_FORCE_CONNECTION || !library.activeId)) {
        const next = parseConnectionLink(DEV_CONNECTION_LINK)
        const saved = await desktopStore.save(next)
        if (cancelled) return
        applyLibrary(saved); resetRemote(next); void loadSelected(next, saved.activeId!)
      } else if (library.activeId) {
        const next = await desktopStore.get(library.activeId)
        if (cancelled) return
        resetRemote(next); void loadSelected(next, library.activeId)
        const unread = await SecureStore.getItemAsync(`${UNREAD_KEY}_${library.activeId}`)
        if (cancelled || activeDesktopRef.current !== library.activeId) return
        try { const ids = JSON.parse(unread ?? '[]'); if (Array.isArray(ids)) setUnreadConversationIds(ids.filter(v => typeof v === 'string')) } catch { /* Stale unread badges are optional. */ }
      }
    })().catch(() => { if (!cancelled) { setHistoryError(true); setDesktopLibraryError(true) } }).finally(() => { if (!cancelled) setReady(true) })
    return () => { cancelled = true }
  }, [applyLibrary, loadSelected, resetRemote, restoreAttempt])

  useEffect(() => {
    if (ready && activeDesktopId) void SecureStore.setItemAsync(`${UNREAD_KEY}_${activeDesktopId}`, JSON.stringify(unreadConversationIds)).catch(() => {})
  }, [ready, activeDesktopId, unreadConversationIds])

  const applyConnectionUpdate = useCallback(async (next: Connection) => {
    const current = connectionRef.current, id = activeDesktopRef.current
    if (!current || !id || next.accessToken !== current.accessToken || next.serverUrl === current.serverUrl) return
    const library = await desktopStore.update(id, next)
    if (connectionRef.current !== current || activeDesktopRef.current !== id) return
    setDesktops(library.profiles); connectionRef.current = next; setConnection(next)
    setApiConnected(true); setHistoryError(false)
  }, [])

  const attemptConnectionRefresh = useCallback(async (current: Connection) => {
    if (refreshInFlight.current) return null
    refreshInFlight.current = true
    try {
      const refreshed = await refreshConnectionFromServer(current, CONNECTION_TIMEOUT_MS)
      if (connectionRef.current !== current) return null
      if (refreshed.serverUrl !== current.serverUrl) await applyConnectionUpdate(refreshed)
      return refreshed
    } catch {
      return null
    } finally {
      refreshInFlight.current = false
    }
  }, [applyConnectionUpdate])

  const api = useMemo(() => {
    if (!connection) return null
    return new BobApi(connection, error => {
      if (isConnectionFailure(error) && connectionRef.current === connection) {
        void attemptConnectionRefresh(connection)
      }
    })
  }, [connection, attemptConnectionRefresh])
  const t = useCallback((key: TranslationKey, params?: Record<string, string | number>) => translate(language, key, params), [language])

  const refreshHistory = useCallback(async () => {
    if (!api || connection !== connectionRef.current || syncing.current === connection) return
    const requestedConnection = connection
    syncing.current = requestedConnection
    setHistoryLoading(true)
    try {
      const [health, snapshot] = await Promise.all([api.health(), api.sync()])
      if (requestedConnection !== connectionRef.current) return
      if (health.status !== 'ok') throw new ApiError('api-unavailable')
      if (health.remoteControl && connectionRef.current) {
        const merged = mergeConnectionFromRemote(connectionRef.current, health.remoteControl)
        if (merged.serverUrl !== connectionRef.current.serverUrl) { await applyConnectionUpdate(merged); return }
      }
      setHistory(snapshot)
      setHistoryError(false)
      setApiConnected(true)
    } catch {
      if (requestedConnection !== connectionRef.current) return
      // Bob Work/SQLite is the only source of truth. Keeping an older list on
      // screen while the Mac is unreachable made stale conversations look like
      // a second mobile history.
      setHistory(null)
      setHistoryError(true)
      setApiConnected(false)
      setLiveConnected(false)
    } finally {
      if (syncing.current === requestedConnection) { syncing.current = null; setHistoryLoading(false) }
    }
  }, [api, applyConnectionUpdate])

  useEffect(() => {
    if (!active || !connection || apiConnected) return
    let cancelled = false
    let delay = 2000
    let timer: ReturnType<typeof setTimeout> | undefined
    const tick = async () => {
      if (cancelled || !connectionRef.current) return
      await attemptConnectionRefresh(connectionRef.current).catch(() => null)
      if (cancelled) return
      delay = Math.min(Math.round(delay * 1.5), 15000)
      timer = setTimeout(tick, delay)
    }
    timer = setTimeout(tick, delay)
    return () => {
      cancelled = true
      if (timer) clearTimeout(timer)
    }
  }, [active, connection, apiConnected, attemptConnectionRefresh])

  useEffect(() => {
    if (!api || !active) return
    void refreshHistory()
    const timer = setInterval(() => void refreshHistory(), 4000)
    const subscription = AppState.addEventListener('change', state => {
      if (state === 'active') void refreshHistory()
    })
    return () => {
      clearInterval(timer)
      subscription.remove()
    }
  }, [active, api, refreshHistory])

  const refreshBootstrap = useCallback(async () => {
    if (!api || connection !== connectionRef.current) return
    const requestedConnection = connection
    try { const value = await api.bootstrap(); if (requestedConnection === connectionRef.current) setBootstrap(value) }
    catch {
      if (requestedConnection !== connectionRef.current) return
      setApiConnected(false)
      setLiveConnected(false)
      setHistory(null)
      setHistoryError(true)
    }
  }, [api])

  const refreshUsage = useCallback(async () => {
    if (!api || connection !== connectionRef.current) return
    const requestedConnection = connection
    try { const value = await api.usage(); if (requestedConnection === connectionRef.current) setUsage(value) }
    catch { /* Keep the last timestamped snapshot during a transient tunnel error. */ }
  }, [api])

  useEffect(() => {
    if (!api || !active) return
    void refreshBootstrap()
    const timer = setInterval(() => void refreshBootstrap(), 15_000)
    const subscription = AppState.addEventListener('change', state => {
      if (state === 'active') void refreshBootstrap()
    })
    return () => {
      clearInterval(timer)
      subscription.remove()
    }
  }, [active, api, refreshBootstrap])

  useEffect(() => {
    if (!api || !active) return
    void refreshUsage()
    const timer = setInterval(() => void refreshUsage(), USAGE_REFRESH_INTERVAL_MS)
    const subscription = AppState.addEventListener('change', state => {
      if (state === 'active') void refreshUsage()
    })
    return () => {
      clearInterval(timer)
      subscription.remove()
    }
  }, [active, api, refreshUsage])

  const refreshApprovals = useCallback(async () => {
    if (!api || connection !== connectionRef.current) return
    const requestedConnection = connection
    try { const value = await api.approvals(); if (requestedConnection === connectionRef.current) setApprovals(value) } catch { /* the live stream will retry */ }
  }, [api])

  useEffect(() => {
    if (!api || !active) {
      setLiveConnected(false)
      setLiveEvents([])
      setApprovals([])
      return
    }
    const requestedConnection = connection
    const desktopId = activeDesktopRef.current
    let disposed = false
    const isCurrent = () => !disposed && connectionRef.current === requestedConnection && activeDesktopRef.current === desktopId
    if (Device.isDevice) void Notifications.getPermissionsAsync().then(permission => {
      if (!permission.granted && permission.canAskAgain) return Notifications.requestPermissionsAsync()
      return permission
    }).then(async permission => {
      if (!permission?.granted || !Device.isDevice || !isCurrent()) return
      const projectId = Constants.easConfig?.projectId ?? Constants.expoConfig?.extra?.eas?.projectId
      if (typeof projectId !== 'string' || !projectId) return
      const token = (await Notifications.getExpoPushTokenAsync({ projectId })).data
      if (!isCurrent()) return
      pushQueue.current = pushQueue.current.catch(() => {}).then(async () => {
        if (!isCurrent()) return
        pushToken.current = token
        await api.registerPushToken({ token, platform: Device.osName ?? undefined, deviceName: Device.modelName ?? undefined, language })
      }).catch(() => {})
      await pushQueue.current
    }).catch(() => undefined)
    void refreshApprovals()

    const events = new EventSource(api.eventsUrl(), {
      headers: { Authorization: `Bearer ${connection?.accessToken ?? ''}` },
      pollingInterval: 2000,
      // The server emits a keep-alive every 10 seconds. A bounded timeout makes
      // a dead tunnel observable while still allowing normal quiet periods.
      timeout: 25_000,
    })
    const onOpen: EventSourceListener<never, 'open'> = () => { if (isCurrent()) setLiveConnected(true) }
    const onError: EventSourceListener<never, 'error'> = () => { if (isCurrent()) setLiveConnected(false) }
    const onMessage: EventSourceListener<never, 'message'> = event => {
      if (!event.data || !isCurrent()) return
      try {
        const envelope = JSON.parse(event.data) as LiveEnvelope
        setLiveEvents(current => [envelope, ...current].slice(0, 160))
        const payload = envelope.payload && typeof envelope.payload === 'object' ? envelope.payload as Record<string, unknown> : {}
        if (envelope.type === 'connected') setLiveConnected(true)
        if (envelope.type === 'connection-url-changed' && connectionRef.current) {
          const connectionUrl = typeof payload.connectionUrl === 'string' ? payload.connectionUrl : null
          if (connectionUrl) {
            try {
              const parsed = parseConnectionLink(connectionUrl)
              if (parsed.accessToken === connectionRef.current.accessToken) void applyConnectionUpdate(parsed)
            } catch { /* ignore malformed tunnel updates */ }
          }
        }
        if (['task-updated', 'bob-session-done', 'conversation-updated', 'conversation-messages-changed', 'project-updated', 'artifacts-updated', 'schedule-updated'].includes(envelope.type)) {
          void refreshHistory()
        }
        if (['settings-updated', 'ica-usage-updated', 'bob-shell-changed', 'bob-auth-changed'].includes(envelope.type)) {
          void api.bootstrap().then(value => { if (isCurrent()) setBootstrap(value) }).catch(() => undefined)
        }
        if (envelope.type === 'approval-required' || envelope.type === 'approval-resolved') {
          void refreshApprovals()
        }
        if (envelope.type === 'approval-required' && !pushToken.current) {
          const body = typeof payload.humanDescription === 'string' ? payload.humanDescription : translate(language, 'notificationApproval')
          void Notifications.scheduleNotificationAsync({
            content: { title: translate(language, 'notificationApproval'), body: body.slice(0, 180), data: { taskId: payload.taskId, desktopId } },
            trigger: null,
          }).catch(() => undefined)
        }
        if (envelope.type === 'bob-session-done' && !['cancelled', 'awaiting_approval'].includes(sessionExecutionStatus(payload))) {
          const success = payload.success === true
          const content = typeof payload.fullOutput === 'string' ? payload.fullOutput : typeof payload.error === 'string' ? payload.error : ''
          if (!pushToken.current) {
            void Notifications.scheduleNotificationAsync({
              content: {
                title: translate(language, success ? 'notificationTaskDone' : 'notificationTaskFailed'),
                body: content.trim().slice(0, 180) || translate(language, success ? 'taskCompleted' : 'taskFailed'),
                data: { conversationId: payload.conversationId, taskId: payload.taskId, desktopId },
              },
              trigger: null,
            }).catch(() => undefined)
          }
          if (typeof payload.conversationId === 'string' && payload.conversationId !== activeConversationId.current) {
            setUnreadConversationIds(current => current.includes(payload.conversationId as string) ? current : [...current, payload.conversationId as string])
          }
        }
      } catch { /* ignore malformed live envelopes and keep the stream open */ }
    }
    events.addEventListener('open', onOpen)
    events.addEventListener('message', onMessage)
    events.addEventListener('error', onError)
    return () => {
      disposed = true
      events.removeAllEventListeners()
      events.close()
      setLiveConnected(false)
    }
  }, [active, api, connection?.accessToken, language, refreshApprovals, refreshHistory, applyConnectionUpdate])

  useEffect(() => {
    const response = Notifications.addNotificationResponseReceivedListener(event => {
      const data = event.notification.request.content.data
      const value = data?.conversationId
      if ((data?.desktopId === activeDesktopRef.current || (!data?.desktopId && desktopProfilesRef.current.length === 1)) && typeof value === 'string') setNotificationConversationId(value)
    })
    void Notifications.getLastNotificationResponseAsync().then(event => {
      const data = event?.notification.request.content.data
      const value = data?.conversationId
      if ((data?.desktopId === activeDesktopRef.current || (!data?.desktopId && desktopProfilesRef.current.length === 1)) && typeof value === 'string') setNotificationConversationId(value)
    }).catch(() => undefined)
    return () => response.remove()
  }, [])

  const unregisterPreviousPush = useCallback(() => {
    const previous = connectionRef.current, token = pushToken.current
    pushToken.current = null
    if (previous && token) pushQueue.current = pushQueue.current.catch(() => {}).then(() => new BobApi(previous).unregisterPushToken({ token })).catch(() => {})
  }, [])
  const connect = useCallback(async (link: string, name = '') => {
    if (desktopOperation.current) throw new Error('desktop-busy')
    desktopOperation.current = true; setSwitchingDesktop(true)
    try {
      const next = parseConnectionLink(link)
      const snapshot = await verifyConnection(new BobApi(next))
      const library = await desktopStore.save(next, name)
      unregisterPreviousPush(); applyLibrary(library); resetRemote(next)
      setBootstrap(snapshot.bootstrap); setUsage(snapshot.usage); setHistory(snapshot.history); setApiConnected(true); setHistoryLoading(false)
    } finally { desktopOperation.current = false; setSwitchingDesktop(false) }
  }, [applyLibrary, resetRemote, unregisterPreviousPush])

  const selectDesktop = useCallback(async (id: string) => {
    if (desktopOperation.current) throw new Error('desktop-busy')
    desktopOperation.current = true; setSwitchingDesktop(true)
    try {
      const next = await desktopStore.get(id)
      const library = await desktopStore.select(id)
      const unread = await SecureStore.getItemAsync(`${UNREAD_KEY}_${id}`).catch(() => null)
      unregisterPreviousPush(); applyLibrary(library); resetRemote(next)
      try { const ids = JSON.parse(unread ?? '[]'); if (Array.isArray(ids)) setUnreadConversationIds(ids.filter(v => typeof v === 'string')) } catch { /* Optional badges. */ }
      void loadSelected(next, id)
    } finally { desktopOperation.current = false; setSwitchingDesktop(false) }
  }, [applyLibrary, loadSelected, resetRemote, unregisterPreviousPush])
  const renameDesktop = useCallback(async (id: string, name: string) => {
    const library = await desktopStore.rename(id, name); setDesktops(library.profiles)
  }, [])
  const openRemoteResult = useCallback(async (desktopId: string, conversationId: string) => {
    if (activeDesktopRef.current !== desktopId) await selectDesktop(desktopId)
    setNotificationConversationId(conversationId)
  }, [selectDesktop])
  const removeDesktop = useCallback(async (id: string) => {
    if (desktopOperation.current) throw new Error('desktop-busy')
    desktopOperation.current = true; setSwitchingDesktop(true)
    try {
      const library = await desktopStore.remove(id)
      if (activeDesktopRef.current === id) { unregisterPreviousPush(); resetRemote(null) }
      applyLibrary(library)
      await SecureStore.deleteItemAsync(`${UNREAD_KEY}_${id}`).catch(() => {})
    } finally { desktopOperation.current = false; setSwitchingDesktop(false) }
  }, [applyLibrary, resetRemote, unregisterPreviousPush])
  // Disconnect retains the saved desktop, so returning never needs another QR scan.
  const disconnect = useCallback(async () => {
    if (desktopOperation.current) throw new Error('desktop-busy')
    desktopOperation.current = true; setSwitchingDesktop(true)
    try { const library = await desktopStore.select(null); unregisterPreviousPush(); resetRemote(null); applyLibrary(library) }
    finally { desktopOperation.current = false; setSwitchingDesktop(false) }
  }, [applyLibrary, resetRemote, unregisterPreviousPush])

  const setLanguage = useCallback(async (next: Language) => {
    await SecureStore.setItemAsync(LANGUAGE_KEY, next)
    setLanguageState(next)
  }, [])

  const clearNotificationTarget = useCallback(() => setNotificationConversationId(null), [])
  const markConversationRead = useCallback((id: string) => setUnreadConversationIds(current => current.filter(value => value !== id)), [])
  const setActiveConversationId = useCallback((id: string | null) => {
    activeConversationId.current = id
    if (id) setUnreadConversationIds(current => current.filter(value => value !== id))
  }, [])

  // The status shown in the main UI represents access to Bob Work's API and
  // SQLite snapshot. The SSE state remains separate for live task streaming.
  const connected = Boolean(connection && apiConnected)

  return (
    <AppContext.Provider value={{ openRemoteResult, ready, connection, api, bootstrap, usage, history, historyLoading, historyError, connected, liveConnected, liveEvents, approvals, notificationConversationId, unreadConversationIds, language, t, desktops, activeDesktopId, switchingDesktop, desktopLibraryError, retryDesktops, selectDesktop, renameDesktop, removeDesktop, connect, disconnect, setLanguage, refreshBootstrap, refreshUsage, refreshHistory, refreshApprovals, clearNotificationTarget, markConversationRead, setActiveConversationId }}>
      {children}
    </AppContext.Provider>
  )
}
