import { beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { invoke } from '@tauri-apps/api/core'
import { setTestLocale } from '../../i18n'
import { McpAppCard } from './McpAppCard'
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }))
const ipc = vi.mocked(invoke)
const reference = { id: 'host-generated', title: 'Test app', server: 'fixture' }
const data = { token: 'view', url: 'http://127.0.0.1:4321/view/sandbox', html: '<p>app</p>', csp: {}, instance: { id: reference.id, tool: { name: 'search' }, arguments: {}, result: { content: [] } } }
beforeEach(() => {
  cleanup(); ipc.mockReset(); setTestLocale('fr')
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value() { this.open = true } })
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value() { this.open = false } })
  ipc.mockImplementation(async command => {
    if (command === 'open_mcp_app') return data
    if (command === 'prepare_mcp_app_call') return { requiresApproval: true, approvalId: 'one-use', title: 'Search new location', arguments: { query: 'Louvre' } }
    return {}
  })
})
async function ready() {
  const iframe = await waitFor(() => { const element = screen.getByTitle('Test app'); expect(element).toBeInstanceOf(HTMLIFrameElement); return element as HTMLIFrameElement })
  const receive = async (method: string, params = {}, id?: number) => act(async () => { window.dispatchEvent(new MessageEvent('message', { source: iframe.contentWindow, origin: 'http://127.0.0.1:4321', data: { jsonrpc: '2.0', method, params, id } })); await Promise.resolve() })
  await receive('ui/initialize', { protocolVersion: '2026-01-26' }, 1)
  await receive('ui/notifications/initialized')
  return { iframe, receive }
}
describe('MCP App card', () => {
  it('keeps the same iframe and host session when expanding and reducing', async () => {
    render(<McpAppCard app={reference} />); const { iframe } = await ready()
    const parent = iframe.parentNode
    fireEvent.click(screen.getByRole('button', { name: 'Agrandir' }))
    expect(screen.getByRole('dialog')).toHaveAttribute('aria-modal', 'true')
    expect(screen.getByTitle('Test app')).toBe(iframe); expect(iframe.parentNode).toBe(parent)
    fireEvent.click(screen.getByRole('button', { name: 'Réduire' }))
    expect(screen.getByTitle('Test app')).toBe(iframe)
    expect(ipc.mock.calls.filter(([name]) => name === 'open_mcp_app')).toHaveLength(1)
  })
  it('refuses a changed action without dispatch and executes only after approval', async () => {
    render(<McpAppCard app={reference} />); const { receive } = await ready()
    await receive('tools/call', { name: 'search', arguments: { query: 'Louvre' } }, 2)
    await screen.findByRole('alertdialog')
    expect(ipc.mock.calls.some(([name]) => name === 'call_mcp_app')).toBe(false)
    fireEvent.click(screen.getByRole('button', { name: 'Refuser' }))
    await waitFor(() => expect(ipc).toHaveBeenCalledWith('cancel_mcp_app_call', { approvalId: 'one-use' }))
    expect(ipc.mock.calls.some(([name]) => name === 'call_mcp_app')).toBe(false)
    await receive('tools/call', { name: 'search', arguments: { query: 'Louvre' } }, 3)
    fireEvent.click(await screen.findByRole('button', { name: 'Autoriser une fois' }))
    await waitFor(() => expect(ipc).toHaveBeenCalledWith('call_mcp_app', { id: reference.id, token: 'view', method: 'tools/call', params: { name: 'search', arguments: { query: 'Louvre' } }, approvalId: 'one-use' }))
  })
  it('revokes the session on hide and opens a fresh view on show', async () => {
    render(<McpAppCard app={reference} />); await ready()
    fireEvent.click(screen.getByRole('button', { name: 'Masquer' }))
    await waitFor(() => expect(ipc).toHaveBeenCalledWith('close_mcp_app', { token: 'view' }))
    expect(screen.queryByTitle('Test app')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Afficher' }))
    await waitFor(() => expect(ipc.mock.calls.filter(([name]) => name === 'open_mcp_app')).toHaveLength(2))
  })
})
