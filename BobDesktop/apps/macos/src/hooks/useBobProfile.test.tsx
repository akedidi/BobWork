import { act, render, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useBobProfile } from './useBobProfile'

const mocks = vi.hoisted(() => ({
  getBobProfile: vi.fn(),
  getPermissionGrants: vi.fn(),
  getUsageStatus: vi.fn(),
  getBobAuthSnapshot: vi.fn(),
  hasSessionSecret: vi.fn(),
  setBobStatus: vi.fn(),
  setBobInfo: vi.fn(),
  installBobShell: vi.fn(),
  getBobInstallationStatus: vi.fn(),
  rollbackBobShell: vi.fn(),
}))

vi.mock('../lib/ipc', () => ({
  getBobProfile: mocks.getBobProfile,
  getPermissionGrants: mocks.getPermissionGrants,
  getUsageStatus: mocks.getUsageStatus,
  getBobAuthSnapshot: mocks.getBobAuthSnapshot,
  hasSessionSecret: mocks.hasSessionSecret,
  installBobShell: mocks.installBobShell,
  getBobInstallationStatus: mocks.getBobInstallationStatus,
  rollbackBobShell: mocks.rollbackBobShell,
  uninstallBobShell: vi.fn(),
  revokePermissionGrant: vi.fn(),
}))

vi.mock('../stores/appStore', () => {
  const useAppStore = Object.assign(
    () => ({ setBobStatus: mocks.setBobStatus, setBobInfo: mocks.setBobInfo }),
    { getState: () => ({ bobInfo: null }) },
  )
  return { useAppStore }
})

vi.mock('./useTauriEvents', () => ({ useUsageUpdated: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(vi.fn()) }))

const setStatus = vi.fn()
const showTransientStatus = vi.fn()

function Harness() {
  useBobProfile('remote', setStatus, showTransientStatus)
  return null
}

describe('useBobProfile', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mocks.getBobAuthSnapshot.mockResolvedValue({
      found: true,
      authenticated: true,
      authenticationMethod: 'sso_session_detected',
    })
    mocks.hasSessionSecret.mockResolvedValue(false)
    mocks.getUsageStatus.mockResolvedValue({ used: 1, limit: 100 })
    mocks.getPermissionGrants.mockResolvedValue([])
    mocks.getBobProfile.mockResolvedValue({
      detection: { found: true, authenticated: true },
      authenticationMethod: 'sso_session_detected',
    })
  })

  it('ne relance pas le profil lorsque ses propres résultats mettent à jour le state', async () => {
    render(<Harness />)

    await waitFor(() => expect(mocks.getBobProfile).toHaveBeenCalledTimes(1))
    await act(async () => { await new Promise(resolve => window.setTimeout(resolve, 25)) })

    expect(mocks.getBobAuthSnapshot).toHaveBeenCalledTimes(1)
    expect(mocks.getUsageStatus).toHaveBeenCalledTimes(1)
    expect(mocks.getPermissionGrants).toHaveBeenCalledTimes(1)
    expect(mocks.getBobProfile).toHaveBeenCalledTimes(1)
  })
  it('refreshes the installed version after an update that overlaps a registry check', async () => {
    let resolveCheck!: (value: unknown) => void
    const pending = new Promise(resolve => { resolveCheck = resolve })
    mocks.getBobInstallationStatus.mockReturnValueOnce(pending).mockResolvedValue({
      packageName: '@ibm/bob', installedVersion: '2.2.0', availableVersion: '2.2.0',
      updateAvailable: false, rollbackAvailable: true, previousVersion: '2.0.9', managed: true, canManage: true,
    })
    mocks.installBobShell.mockResolvedValue(true)
    const { result } = renderHook(() => useBobProfile('bob', setStatus, showTransientStatus))
    await waitFor(() => expect(mocks.getBobInstallationStatus).toHaveBeenCalledWith(true))
    let install!: Promise<void>
    await act(async () => { install = result.current.install() })
    await waitFor(() => expect(mocks.installBobShell).toHaveBeenCalled())
    await act(async () => {
      resolveCheck({ installedVersion: '2.0.9', availableVersion: '2.2.0', updateAvailable: true })
      await install
    })
    expect(result.current.installation?.installedVersion).toBe('2.2.0')
    expect(result.current.installation?.updateAvailable).toBe(false)
    expect(result.current.installation?.previousVersion).toBe('2.0.9')
  })

})
