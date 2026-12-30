import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CodeLocation, CodeReviewDialog, RestoreConversationDialog } from './CodeWorkbench'
import { setTestLocale } from '../../i18n'
import type { CodeReview, RestorePreview } from '../../lib/ipc'

const mocks = vi.hoisted(() => ({ options: vi.fn(), review: vi.fn(), preview: vi.fn(), apply: vi.fn(), stop: vi.fn().mockResolvedValue(undefined) }))
vi.mock('../../lib/ipc', () => ({ getCodeReviewOptions: mocks.options, runCodeReview: mocks.review, previewConversationRestore: mocks.preview, applyConversationRestore: mocks.apply, stopTask: mocks.stop }))

const preview: RestorePreview = { id: 'plan', messageId: 'message', draft: 'Modifie le fichier', available: true, files: [{ path: 'src/app.ts', changeType: 'restore', conflict: false }], messagesToRemove: 2, recoveryDirectory: '/project/.bob-work/restore-recovery' }
const review: CodeReview = { id: 'review', reference: 'refs/heads/main', baseCommit: 'a'.repeat(40), headCommit: 'b'.repeat(40), includeUncommitted: true, skipped: [], rejectedFindings: 0,
  files: [{ path: 'src/app.ts', oldText: 'before\n', newText: 'one\ntwo\nconst broken = true\nfour', newRanges: [[1, 4]], oldRanges: [[1, 1]] }],
  findings: [{ path: 'src/app.ts', line: 3, severity: 'warning', side: 'new', title: 'Vérifier cette condition', body: 'Cette branche produit un résultat incorrect.' }],
}

describe('Code workbench', () => {
  beforeEach(() => {
    setTestLocale('fr'); vi.clearAllMocks()
    Element.prototype.scrollIntoView = vi.fn()
    mocks.options.mockResolvedValue({ references: ['refs/heads/main', 'refs/heads/release'], defaultReference: 'refs/heads/main', currentBranch: 'feature' })
    mocks.review.mockResolvedValue(review); mocks.preview.mockResolvedValue(preview)
    mocks.apply.mockResolvedValue({ draft: preview.draft, restoredFiles: 1, deletedMessages: 2, recoveryDirectory: '/backup' })
  })

  it('passes the selected reference and uncommitted option and opens the exact reviewed line', async () => {
    render(<CodeReviewDialog conversationId="chat" onClose={() => {}} />)
    const select = await screen.findByLabelText('Branche de référence')
    await waitFor(() => expect(select).toHaveValue('refs/heads/main'))
    fireEvent.change(select, { target: { value: 'refs/heads/release' } })
    fireEvent.click(screen.getByRole('checkbox'))
    fireEvent.click(screen.getByRole('button', { name: 'Lancer la revue' }))
    await waitFor(() => expect(mocks.review).toHaveBeenCalledWith('chat', 'refs/heads/release', false, expect.any(String)))
    fireEvent.click(await screen.findByRole('button', { name: /Vérifier cette condition/ }))
    const code = screen.getByRole('region', { name: 'src/app.ts:3' })
    expect(code.querySelector('[data-line="3"]')).toHaveAttribute('data-selected', 'true')
    expect(code).toHaveTextContent('const broken = true')
  })

  it('never interprets reviewed source as HTML', () => {
    const { container } = render(<CodeLocation path="test.ts" content={'<script>bad()</script>\nsecond'} line={1} />)
    expect(container.querySelector('script')).toBeNull()
    expect(screen.getByText('<script>bad()</script>')).toBeVisible()
  })

  it('shows affected files and external limits before requesting restoration', async () => {
    const restored = vi.fn()
    render(<RestoreConversationDialog conversationId="chat" messageId="message" onClose={() => {}} onRestored={restored} />)
    expect(await screen.findByText('src/app.ts')).toBeVisible()
    expect(screen.getByText(/e-mails, API, bases distantes/)).toBeVisible()
    expect(mocks.apply).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Restaurer les fichiers et la conversation' }))
    await waitFor(() => expect(mocks.apply).toHaveBeenCalledWith('chat', 'plan'))
    await waitFor(() => expect(restored).toHaveBeenCalledWith(expect.objectContaining({ draft: preview.draft })))
  })

  it('blocks conflicting personal edits and requires a refreshed preview after a late conflict', async () => {
    mocks.preview.mockResolvedValueOnce({ ...preview, available: false, files: [{ ...preview.files[0], conflict: true, reason: 'Modification personnelle détectée.' }] })
    mocks.apply.mockRejectedValue(new Error('Le fichier a changé. Actualisez l’aperçu.'))
    const restored = vi.fn()
    render(<RestoreConversationDialog conversationId="chat" messageId="message" onClose={() => {}} onRestored={restored} />)
    expect(await screen.findByText('Modification personnelle détectée.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Restaurer les fichiers et la conversation' })).toBeDisabled()
    expect(mocks.apply).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Actualiser l’aperçu' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Restaurer les fichiers et la conversation' })).toBeEnabled())
    fireEvent.click(screen.getByRole('button', { name: 'Restaurer les fichiers et la conversation' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Le fichier a changé')
    expect(restored).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Restaurer les fichiers et la conversation' })).toBeDisabled()
  })

  it('cancels a review when its dialog is closed', async () => {
    let complete!: (value: CodeReview) => void
    mocks.review.mockReturnValue(new Promise(resolve => { complete = resolve }))
    const view = render(<CodeReviewDialog conversationId="chat" onClose={() => {}} />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'Lancer la revue' })).toBeEnabled())
    fireEvent.click(screen.getByRole('button', { name: 'Lancer la revue' }))
    await waitFor(() => expect(mocks.review).toHaveBeenCalled())
    const id = mocks.review.mock.calls[0][3]
    view.unmount()
    expect(mocks.stop).toHaveBeenCalledWith(`review_${id}`)
    await act(async () => { complete(review) })
  })
})
