import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BobNativeConnectionCard } from './BobNativeConnectionCard'
import { AppDialogProvider } from '../../components/AppDialog'
import { setTestLocale } from '../../i18n'
import type { BobConnectionStatus } from '../../lib/ipc'

const mocks = vi.hoisted(() => ({ get: vi.fn(), login: vi.fn(), logout: vi.fn(), cancel: vi.fn() }))
vi.mock('../../lib/ipc', () => ({ getBobConnectionStatus: mocks.get, connectBobNative: mocks.login, disconnectBobNative: mocks.logout, cancelBobNativeLogin: mocks.cancel }))
const expired: BobConnectionStatus = { native: { state: 'reconnect_required', sharedStorage: 'ibm_encrypted_shared', loginSupported: true, logoutTransport: 'native_terminal' }, automationReady: false, automationSource: 'none', automationIssue: 'BOB_AUTOMATION_API_KEY_MISSING' }
const connected: BobConnectionStatus = { ...expired, native: { ...expired.native, state: 'authenticated' } }

describe('IBM native connection', () => {
  beforeEach(() => {
    setTestLocale('fr'); vi.clearAllMocks()
    mocks.get.mockResolvedValue(expired); mocks.login.mockResolvedValue(connected); mocks.logout.mockResolvedValue('native_terminal_opened'); mocks.cancel.mockResolvedValue(undefined)
  })
  const show = () => render(<AppDialogProvider><BobNativeConnectionCard onChanged={vi.fn().mockResolvedValue(undefined)} /></AppDialogProvider>)
  it('reconnects an expired session without presenting SSO as an automation key', async () => {
    show()
    expect(await screen.findByText('Connexion absente ou à renouveler')).toBeVisible()
    expect(screen.getByText('Clé d’inférence manquante')).toBeVisible()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Reconnecter IBM' })).toBeEnabled())
    fireEvent.click(screen.getByRole('button', { name: 'Reconnecter IBM' }))
    expect(await screen.findByText('Session vérifiée par Bob')).toBeVisible()
    expect(screen.getByText('Clé d’inférence manquante')).toBeVisible()
    expect(mocks.login).toHaveBeenCalledTimes(1)
  })
  it('warns about shared clients and opens native logout without claiming it succeeded', async () => {
    mocks.get.mockResolvedValue(connected)
    show()
    const button = await screen.findByRole('button', { name: 'Déconnexion native…' })
    await waitFor(() => expect(button).toBeEnabled())
    fireEvent.click(button)
    const confirm = await screen.findByRole('alertdialog')
    expect(confirm).toHaveTextContent('les autres clients IBM')
    expect(confirm).toHaveTextContent('La clé du coffre BobWork restera conservée')
    expect(mocks.logout).not.toHaveBeenCalled()
    fireEvent.click(within(confirm).getByRole('button', { name: 'Déconnexion native…' }))
    expect(await screen.findByText(/Le parcours de déconnexion IBM est ouvert dans Terminal/)).toBeVisible()
    expect(screen.getByText('Session vérifiée par Bob')).toBeVisible()
    mocks.get.mockResolvedValue(expired)
    fireEvent.click(screen.getByRole('button', { name: 'Actualiser la connexion' }))
    expect(await screen.findByText('Connexion absente ou à renouveler')).toBeVisible()
  })
  it('cancels a pending browser login and keeps its error separate from credentials', async () => {
    let reject!: (error: Error) => void
    mocks.login.mockImplementation(() => new Promise((_, fail) => { reject = fail }))
    show()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Reconnecter IBM' })).toBeEnabled())
    fireEvent.click(screen.getByRole('button', { name: 'Reconnecter IBM' }))
    expect(await screen.findByText(/Terminez la connexion dans le navigateur/)).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Annuler' }))
    expect(mocks.cancel).toHaveBeenCalledTimes(1)
    reject(new Error('Connexion IBM annulée.'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Connexion IBM annulée')
    expect(screen.getByText('Clé d’inférence manquante')).toBeVisible()
  })
  it('never renders the saved inference key', async () => {
    mocks.get.mockResolvedValue({ ...expired, automationReady: true, automationSource: 'vault' })
    show()
    expect(await screen.findByText('Clé présente dans le coffre BobWork')).toBeVisible()
    expect(screen.getByText('Connexion absente ou à renouveler')).toBeVisible()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })
  it('distinguishes a connected shared session from its availability under macOS protections', async () => {
    mocks.get.mockResolvedValue({ ...connected, native: { ...connected.native, protectedAccess: false } })
    show()
    expect(await screen.findByText('Session vérifiée par Bob')).toBeVisible()
    expect(screen.getByText('Clé d’inférence nécessaire pour conserver ces protections')).toBeVisible()
    expect(screen.getByText('Clé d’inférence manquante')).toBeVisible()
  })
  it('updates automation readiness as soon as a key is saved in the other card', async () => {
    const onChanged = vi.fn().mockResolvedValue(undefined)
    const view = render(<AppDialogProvider><BobNativeConnectionCard onChanged={onChanged} credentialRevision="none:false" /></AppDialogProvider>)
    expect(await screen.findByText('Clé d’inférence manquante')).toBeVisible()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Actualiser la connexion' })).toBeEnabled())
    mocks.get.mockResolvedValue({ ...expired, automationReady: true, automationSource: 'vault' })
    view.rerender(<AppDialogProvider><BobNativeConnectionCard onChanged={onChanged} credentialRevision="session:true" /></AppDialogProvider>)
    expect(await screen.findByText('Clé présente dans le coffre BobWork')).toBeVisible()
  })
})
