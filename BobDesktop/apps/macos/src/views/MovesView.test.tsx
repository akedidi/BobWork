import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import { invoke } from '@tauri-apps/api/core'
import { MemoryRouter } from 'react-router-dom'
import { setTestLocale } from '../i18n'
import MovesView from './MovesView'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('./ChatView', () => ({
  default: ({ conversationId, moves }: { conversationId: string; moves: boolean }) => (
    <div role="log" aria-label="Conversation Bot">
      {conversationId}
      {moves && <textarea aria-label="Message Bot" />}
    </div>
  ),
}))

beforeEach(() => {
  vi.clearAllMocks()
  setTestLocale('fr')
})

it('opens the durable Bot chat directly without a subject management panel', async () => {
  vi.mocked(invoke).mockResolvedValue({ conversationId: 'moves-chat-primary' })
  render(
    <MemoryRouter>
      <MovesView />
    </MemoryRouter>,
  )
  expect(await screen.findByRole('log')).toHaveTextContent('moves-chat-primary')
  expect(screen.getByRole('textbox')).toBeVisible()
  expect(screen.queryByRole('complementary')).not.toBeInTheDocument()
  expect(screen.queryByLabelText('Espace Bot')).not.toBeInTheDocument()
  expect(invoke).toHaveBeenCalledExactlyOnceWith('ensure_moves_chat')
})

it('retries opening the existing chat after a database failure', async () => {
  vi.mocked(invoke)
    .mockRejectedValueOnce(new Error('Stockage indisponible'))
    .mockResolvedValue({ conversationId: 'saved-chat' })
  const user = userEvent.setup()
  render(
    <MemoryRouter>
      <MovesView />
    </MemoryRouter>,
  )
  expect(await screen.findByRole('alert')).toHaveTextContent('Stockage indisponible')
  await user.click(screen.getByRole('button', { name: 'Réessayer' }))
  expect(await screen.findByRole('log')).toHaveTextContent('saved-chat')
})

it('ignores a pending chat lookup after navigating away', async () => {
  let resolve!: (value: unknown) => void
  vi.mocked(invoke).mockImplementation(() => new Promise(done => { resolve = done }))
  const view = render(
    <MemoryRouter>
      <MovesView />
    </MemoryRouter>,
  )
  view.unmount()
  await act(async () => resolve({ conversationId: 'late-chat' }))
  expect(screen.queryByRole('log')).not.toBeInTheDocument()
})
