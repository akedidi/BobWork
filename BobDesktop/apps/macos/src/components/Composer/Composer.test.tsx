import { act, createEvent, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { open } from '@tauri-apps/plugin-dialog'
import Composer, { resizeComposerTextarea, richEditorRawText, shortIcaModelId } from './Composer'
import { AppDialogProvider } from '../AppDialog'
import { useAppStore } from '../../stores/appStore'
import { getIcaStatus, getSettings } from '../../lib/ipc'

afterEach(() => {
  delete (globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__
})

const mocks = vi.hoisted(() => ({
  getPlugins: vi.fn(),
  getCapabilityPacks: vi.fn(),
  getSkills: vi.fn(),
  getIntegrationStatuses: vi.fn(),
  getMcpServers: vi.fn(),
  getDbConnections: vi.fn(),
  listBobSlashCommands: vi.fn(),
  allowComposerAttachments: vi.fn(),
  readClipboardAttachmentPaths: vi.fn(),
  writeClipboardAttachmentImage: vi.fn(),
  startNativeAudioRecording: vi.fn(),
  stopNativeAudioRecording: vi.fn(),
  getNativeAudioRecordingLevel: vi.fn(),
  onDragDropHandler: null as null | ((event: { payload: { type: string; paths?: string[] } }) => void),
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onDragDropEvent: (handler: typeof mocks.onDragDropHandler) => {
      mocks.onDragDropHandler = handler
      return Promise.resolve(() => {
        mocks.onDragDropHandler = null
      })
    },
  }),
}))
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (path: string) => `asset://${path}`,
}))
vi.mock('@tauri-apps/plugin-fs', () => ({
  stat: vi.fn(async (path: string) => ({
    isDirectory: path.endsWith('dossier-projet'),
    size: path.endsWith('.png') ? 2048 : 4096,
  })),
}))
vi.mock('../../lib/ipc', () => ({
  getBobModes: vi.fn().mockResolvedValue([
    { slug: 'agent', name: 'Agent', description: 'Exécuter une tâche', groups: [], builtin: true, source: 'test' },
    { slug: 'plan', name: 'Plan', description: 'Préparer un plan', groups: [], builtin: true, source: 'test' },
  ]),
  getSettings: vi.fn().mockResolvedValue({ defaultMode: 'agent', agentProvider: 'bob' }),
  updateSettings: vi.fn().mockResolvedValue(undefined),
  peekCachedSettings: vi.fn(() => null),
  getIcaStatus: vi.fn().mockResolvedValue({
    ready: true,
    keyPresent: true,
    apiUrl: 'https://api.servicesessentials.ibm.com/v1',
    defaultModel: 'gpt-4o',
    reasoningEffort: 'medium',
    models: ['gpt-4o', 'claude-sonnet-4-5'],
    verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
  }),
  listIcaModels: vi.fn().mockResolvedValue(['gpt-4o', 'claude-sonnet-4-5']),
  getProjects: vi.fn().mockResolvedValue([]),
  getSkills: mocks.getSkills,
  getPlugins: mocks.getPlugins,
  getCapabilityPacks: mocks.getCapabilityPacks,
  getIntegrationStatuses: mocks.getIntegrationStatuses,
  getMcpServers: mocks.getMcpServers,
  getDbConnections: mocks.getDbConnections,
  listBobSlashCommands: mocks.listBobSlashCommands,
  allowComposerAttachments: mocks.allowComposerAttachments,
  readClipboardAttachmentPaths: mocks.readClipboardAttachmentPaths,
  writeClipboardAttachmentImage: mocks.writeClipboardAttachmentImage,
  startNativeAudioRecording: mocks.startNativeAudioRecording,
  stopNativeAudioRecording: mocks.stopNativeAudioRecording,
  getNativeAudioRecordingLevel: mocks.getNativeAudioRecordingLevel,
}))

async function renderComposer(props: Partial<ComponentProps<typeof Composer>> = {}) {
  let result: ReturnType<typeof render>
  await act(async () => {
    result = render(<AppDialogProvider><MemoryRouter><Composer showModePill showProjectPill {...props} /></MemoryRouter></AppDialogProvider>)
  })
  return result!
}

describe('shortIcaModelId', () => {
  it('prefers the Ollama model family over the size tag', () => {
    expect(shortIcaModelId('qwen3:0.6b')).toBe('qwen3')
    expect(shortIcaModelId('llama3.2:latest')).toBe('llama3.2')
  })

  it('keeps the routing provider visible for multiprovider model ids', () => {
    expect(shortIcaModelId('anthropic/claude-sonnet-4-5')).toBe('anthropic · claude-sonnet-4-5')
    expect(shortIcaModelId('agy/gemini-pro-agent')).toBe('agy · gemini-pro-agent')
    expect(shortIcaModelId('dva/gemini-3-1-pro-high')).toBe('dva · gemini-3-1-pro-high')
    expect(shortIcaModelId('claude-sonnet-4-5')).toBe('claude-sonnet-4-5')
  })
})

describe('rich editor caret anchors', () => {
  it('keeps the visual caret anchor out of the raw prompt', () => {
    const editor = document.createElement('div')
    editor.innerHTML = 'avant <span data-raw-token="@plugin:calendar">Calendar</span><span data-caret-anchor="true">\u200bsuite</span> après'
    expect(richEditorRawText(editor)).toBe('avant @plugin:calendarsuite après')
  })
})

describe('Composer popovers', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    delete (globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__
    useAppStore.setState({ bobStatus: 'ready' })
    mocks.getPlugins.mockResolvedValue([])
    mocks.getCapabilityPacks.mockResolvedValue([])
    mocks.getSkills.mockResolvedValue([])
    mocks.getIntegrationStatuses.mockResolvedValue([])
    mocks.getMcpServers.mockResolvedValue([])
    mocks.getDbConnections.mockResolvedValue([])
    mocks.listBobSlashCommands.mockResolvedValue([
      { name: 'ask', description: 'Ask Bob a question', source: 'fallback' },
      { name: 'code', description: 'Switch to coding mode', source: 'fallback' },
      { name: 'compact', description: 'Compact conversation context', source: 'fallback' },
      { name: 'condense', description: 'Condense conversation context', source: 'fallback' },
      { name: 'copy', description: 'Copy from conversation history', source: 'fallback' },
      { name: 'init', description: 'Initialize project context', source: 'fallback' },
    ])
    mocks.allowComposerAttachments.mockImplementation(async (paths: string[]) =>
      paths.map(path => ({ path, isDirectory: path.endsWith('dossier-projet') })),
    )
    mocks.readClipboardAttachmentPaths.mockResolvedValue([])
    mocks.writeClipboardAttachmentImage.mockResolvedValue('/tmp/paste-clipboard.png')
    mocks.startNativeAudioRecording.mockResolvedValue(undefined)
    mocks.stopNativeAudioRecording.mockResolvedValue({
      id: 'meeting-1',
      createdAt: '2026-08-24T10:00:00Z',
      format: 'm4a/aac',
      recordingPath: '/tmp/meeting.m4a',
      microphonePath: '/tmp/meeting.microphone.m4a',
      systemAudioPath: '/tmp/meeting.system_audio.m4a',
      manifestPath: '/tmp/meeting.recording.json',
      transcriptPath: null,
    })
    mocks.getNativeAudioRecordingLevel.mockResolvedValue(0.5)
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
  })

  it('grows with multiline content, then scrolls internally at the responsive cap', () => {
    const textarea = document.createElement('textarea')
    Object.defineProperty(textarea, 'scrollHeight', { configurable: true, value: 116 })

    resizeComposerTextarea(textarea, 800)
    expect(textarea.style.height).toBe('116px')
    expect(textarea.style.overflowY).toBe('hidden')

    Object.defineProperty(textarea, 'scrollHeight', { configurable: true, value: 520 })
    resizeComposerTextarea(textarea, 800)
    expect(textarea.style.height).toBe('240px')
    expect(textarea.style.overflowY).toBe('auto')

    resizeComposerTextarea(textarea, 500)
    expect(textarea.style.height).toBe('160px')
    expect(textarea.style.overflowY).toBe('auto')
  })

  it('focuses the textarea again when a new focus request arrives', async () => {
    const view = await renderComposer()
    const textarea = screen.getByRole('textbox')
    const attachButton = screen.getByTitle('Joindre un fichier ou un dossier')
    attachButton.focus()
    expect(attachButton).toHaveFocus()

    await act(async () => {
      view.rerender(
        <AppDialogProvider>
          <MemoryRouter>
            <Composer showModePill showProjectPill focusRequestKey="new-conversation-1" />
          </MemoryRouter>
        </AppDialogProvider>,
      )
    })

    expect(textarea).toHaveFocus()
  })

  it('renders popovers in a portal outside the clipped composer surface', async () => {
    const { container } = await renderComposer()
    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })

    expect(menu).toBeVisible()
    expect(container.querySelector('.composer')?.contains(menu)).toBe(false)
    expect(menu).toHaveClass('composer-floating-popover')
  })

  it('keeps only one composer menu open at a time', async () => {
    await renderComposer()
    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    expect(screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })).toBeVisible()

    fireEvent.click(screen.getByRole('button', { name: 'Modes IBM Bob : Agent' }))
    expect(screen.queryByRole('menu', { name: 'Ajouter une pièce jointe' })).not.toBeInTheDocument()
    expect(screen.getByRole('menu', { name: 'Modes IBM Bob' })).toBeVisible()
  })

  it('closes an adjacent button popover when the prompt is clicked', async () => {
    await renderComposer()
    const prompt = screen.getByRole('textbox')

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    expect(screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })).toBeVisible()
    fireEvent.pointerDown(prompt)
    expect(screen.queryByRole('menu', { name: 'Ajouter une pièce jointe' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Modes IBM Bob : Agent' }))
    expect(screen.getByRole('menu', { name: 'Modes IBM Bob' })).toBeVisible()
    fireEvent.pointerDown(prompt)
    expect(screen.queryByRole('menu', { name: 'Modes IBM Bob' })).not.toBeInTheDocument()
  })

  it('restores the conversation mode and reports a user mode change', async () => {
    const onModeChange = vi.fn()
    const view = await renderComposer({ initialMode: 'plan', onModeChange })
    expect(screen.getByRole('button', { name: 'Modes IBM Bob : Plan' })).toBeVisible()

    await act(async () => {
      view.rerender(
        <AppDialogProvider>
          <MemoryRouter>
            <Composer showModePill showProjectPill initialMode="agent" onModeChange={onModeChange} />
          </MemoryRouter>
        </AppDialogProvider>,
      )
    })
    fireEvent.click(screen.getByRole('button', { name: 'Modes IBM Bob : Agent' }))
    fireEvent.click(screen.getByRole('button', { name: /^Plan / }))
    expect(onModeChange).toHaveBeenCalledWith('plan')
  })

  it('shows a distinct no-project icon in the project picker', async () => {
    await renderComposer()
    fireEvent.click(screen.getByRole('button', { name: 'Projet' }))
    const option = screen.getByRole('button', { name: 'Sans projet' })
    const icon = screen.getByTestId('no-project-icon')
    expect(option).toContainElement(icon)
    expect(icon.querySelector('circle')).not.toBeNull()
  })

  it('closes the active menu with Escape or an outside click', async () => {
    await renderComposer()
    const modeButton = screen.getByRole('button', { name: 'Modes IBM Bob : Agent' })
    fireEvent.click(modeButton)
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByRole('menu', { name: 'Modes IBM Bob' })).not.toBeInTheDocument()

    fireEvent.click(modeButton)
    fireEvent.pointerDown(document.body)
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Modes IBM Bob' })).not.toBeInTheDocument())
  })

  it('keeps the prompt editable while busy and exposes separate queue and stop actions', async () => {
    const onSend = vi.fn()
    const onStop = vi.fn()
    await renderComposer({ busy: true, queueCount: 2, onSend, onStop })

    const input = screen.getByRole('textbox')
    expect(input).toBeEnabled()
    fireEvent.change(input, { target: { value: 'À exécuter ensuite' } })
    fireEvent.click(screen.getByRole('button', { name: 'Ajouter le prompt à la file' }))

    expect(onSend).toHaveBeenCalledWith('À exécuter ensuite', 'agent', [], undefined, expect.objectContaining({ agentProvider: 'bob' }))
    expect(screen.getByTitle('Ajouter à la file (2 en attente)')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Arrêter l’exécution active' }))
    expect(onStop).toHaveBeenCalledOnce()
  })

  it('démarre une capture native légère puis joint le M4A finalisé au STOP', async () => {
    await renderComposer()
    const input = screen.getByRole('textbox')
    fireEvent.change(input, { target: { value: 'Résume cette réunion' } })

    fireEvent.click(screen.getByRole('button', { name: 'Enregistrer le micro et l’audio système' }))
    await waitFor(() => expect(mocks.startNativeAudioRecording).toHaveBeenCalledOnce())
    const stop = screen.getByRole('button', { name: 'Arrêter l’enregistrement audio' })
    expect(stop).toHaveAttribute('aria-pressed', 'true')
    expect(input).toHaveValue('Résume cette réunion')
    expect(screen.getByRole('button', { name: 'Envoyer le prompt' })).toBeDisabled()

    fireEvent.click(stop)
    await waitFor(() => expect(mocks.stopNativeAudioRecording).toHaveBeenCalledOnce())
    await waitFor(() => expect(mocks.allowComposerAttachments).toHaveBeenCalledWith(['/tmp/meeting.m4a']))
    expect(await screen.findByText('meeting.m4a')).toBeVisible()
    expect(document.querySelector('.prompt-capability-token--audio')).toBeVisible()
    expect(document.querySelector('.composer-attachments')).toBeNull()
    expect(screen.getByRole('textbox')).toHaveValue('Résume cette réunion ')
  })

  it('insère un enregistrement natif à la position conservée du curseur', async () => {
    const onSend = vi.fn()
    await renderComposer({ onSend })
    const input = screen.getByRole('textbox') as HTMLDivElement & { setSelectionRange?: (start: number, end: number) => void }
    fireEvent.change(input, { target: { value: 'avant après' } })
    input.setSelectionRange?.(6, 6)

    const record = screen.getByRole('button', { name: 'Enregistrer le micro et l’audio système' })
    fireEvent.pointerDown(record)
    fireEvent.click(record)
    await waitFor(() => expect(mocks.startNativeAudioRecording).toHaveBeenCalledOnce())

    const stop = screen.getByRole('button', { name: 'Arrêter l’enregistrement audio' })
    fireEvent.pointerDown(stop)
    fireEvent.click(stop)
    await waitFor(() => expect(screen.getByLabelText('Enregistrement audio : meeting.m4a')).toBeVisible())
    expect(screen.getByRole('textbox').textContent?.replace(/[×\u200b]/g, '')).toContain('avant meeting.m4a après')

    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'avant @audio:meeting.m4a après',
      'agent',
      ['/tmp/meeting.m4a'],
      undefined,
      expect.objectContaining({ agentProvider: 'bob' }),
    )
  })

  it('conserve un audio importé dans la zone supérieure des pièces jointes', async () => {
    vi.mocked(open).mockResolvedValue(['/tmp/interview.m4a'])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    fireEvent.click(screen.getByRole('button', { name: /Fichier\(s\)/ }))

    await waitFor(() => expect(screen.getByText('interview.m4a')).toBeVisible())
    expect(document.querySelector('.composer-attachment--audio')).toBeVisible()
    expect(document.querySelector('.prompt-capability-token--audio')).toBeNull()
  })

  it('joint plusieurs fichiers, déduplique les chemins et transmet les pièces jointes', async () => {
    const onSend = vi.fn()
    vi.mocked(open).mockResolvedValue(['/tmp/rapport.pdf', '/tmp/tableau.xlsx', '/tmp/rapport.pdf'])
    await renderComposer({ onSend })

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    fireEvent.click(screen.getByRole('button', { name: /Fichier\(s\)/ }))
    await waitFor(() => expect(screen.getByText('rapport.pdf')).toBeVisible())
    expect(screen.getByText('tableau.xlsx')).toBeVisible()
    expect(screen.getByText('PDF')).toBeVisible()
    expect(screen.getByText('XLSX')).toBeVisible()
    expect(screen.getAllByRole('button', { name: 'Retirer' })).toHaveLength(2)

    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Analyse les pièces jointes' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Analyse les pièces jointes',
      'agent',
      ['/tmp/rapport.pdf', '/tmp/tableau.xlsx'],
      undefined,
      expect.objectContaining({ agentProvider: 'bob' }),
    )
  })

  it('joint un dossier et permet de retirer la pièce jointe avant envoi', async () => {
    vi.mocked(open).mockResolvedValue('/tmp/dossier-projet')
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    fireEvent.click(screen.getByRole('button', { name: /Dossier/ }))
    await waitFor(() => expect(screen.getByText('dossier-projet')).toBeVisible())
    expect(screen.getByText('Dossier')).toBeVisible()
    expect(screen.queryByText('FICHIER')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Retirer' }))
    expect(screen.queryByText('dossier-projet')).not.toBeInTheDocument()
  })

  it('accepte le drag & drop natif Tauri avec chemins absolus', async () => {
    await renderComposer()
    await waitFor(() => expect(mocks.onDragDropHandler).toBeTypeOf('function'))

    await act(async () => {
      mocks.onDragDropHandler?.({ payload: { type: 'enter', paths: [] } })
      mocks.onDragDropHandler?.({
        payload: { type: 'drop', paths: ['/tmp/photo.png', '/tmp/note.txt'] },
      })
    })

    await waitFor(() => expect(screen.getByRole('img', { name: 'photo.png' })).toBeVisible())
    expect(screen.getByText('note.txt')).toBeVisible()
    expect(mocks.allowComposerAttachments).toHaveBeenCalledWith(['/tmp/photo.png', '/tmp/note.txt'])
  })

  it('colle des fichiers Finder comme des pièces jointes (⌘V)', async () => {
    mocks.readClipboardAttachmentPaths.mockResolvedValue(['/tmp/capture.png', '/tmp/notes.pdf'])
    await renderComposer()

    const textarea = screen.getByRole('textbox')
    const pasteEvent = createEvent.paste(textarea)
    Object.defineProperty(pasteEvent, 'clipboardData', {
      value: {
        types: ['Files'],
        files: [],
        items: [],
      },
    })
    fireEvent(textarea, pasteEvent)

    await waitFor(() => expect(screen.getByRole('img', { name: 'capture.png' })).toBeVisible())
    expect(screen.getByText('notes.pdf')).toBeVisible()
    expect(mocks.readClipboardAttachmentPaths).toHaveBeenCalled()
    expect(mocks.allowComposerAttachments).toHaveBeenCalledWith(['/tmp/capture.png', '/tmp/notes.pdf'])
  })

  it('accepte le drag & drop HTML avec chemins injectés par Tauri', async () => {
    await renderComposer()
    const composer = document.querySelector('.composer')
    expect(composer).toBeTruthy()

    fireEvent.dragEnter(composer!)
    expect(composer).toHaveClass('composer-dragging')
    expect(screen.getByText('Déposer pour joindre au prompt')).toBeVisible()
    expect(document.querySelector('.composer-drag-overlay')).toBeNull()

    const file = new File(['hello'], 'hello.pdf', { type: 'application/pdf' })
    Object.defineProperty(file, 'path', { value: '/tmp/hello.pdf' })

    fireEvent.drop(composer!, {
      dataTransfer: { files: [file] },
    })

    expect(composer).not.toHaveClass('composer-dragging')
    await waitFor(() => expect(screen.getByText('hello.pdf')).toBeVisible())
    expect(screen.getByText('PDF')).toBeVisible()
  })

  it('sélectionne un skill activé depuis le bouton plus et l’ajoute au prompt', async () => {
    mocks.getSkills.mockResolvedValue([{
      slug: 'bob-work-github',
      name: 'GitHub',
      description: 'Utiliser gh et GH_TOKEN localement.',
      content: 'Instructions…',
      sourcePath: '/tmp/.bob/skills/bob-work-github/SKILL.md',
      scope: 'global-bob',
      enabled: true,
      builtin: true,
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('Skills')
    expect(menu).toHaveTextContent('Intégré')
    fireEvent.click(screen.getByRole('button', { name: /GitHub/ }))

    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Skill : GitHub')).toBeVisible()
    expect(screen.queryByRole('menu', { name: 'Ajouter une pièce jointe' })).not.toBeInTheDocument()
  })

  it('sélectionne un plugin activé depuis le bouton plus et l’ajoute au prompt', async () => {
    mocks.getPlugins.mockResolvedValue([{
      id: 'plugin-cloud-architect', name: 'Cloud Architect', version: '1.0.0',
      description: 'Analyse une architecture cloud.', scope: 'personal', category: 'executable',
      manifest: {}, installState: 'installed', validationState: 'valid',
      createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('Plugins & modes de travail')
    fireEvent.click(screen.getByRole('button', { name: /Cloud Architect/ }))

    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Plugin : Cloud Architect')).toBeVisible()
    expect(screen.queryByRole('menu', { name: 'Ajouter une pièce jointe' })).not.toBeInTheDocument()
  })

  it('affiche les agents des packs dans le bouton plus et ajoute la mention au prompt', async () => {
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1, packId: 'ecc', packVersion: '2.2.2', source: 'github:affaan-m/ECC', resolvedRef: '/tmp/ecc',
      installedAt: '', profile: 'core', adapter: 'ecc', enabled: true, files: [], projections: [],
      components: [{
        id: 'ecc/architect', kind: 'agent', name: 'Architect', description: 'Software architecture specialist.', sourcePath: 'agents/architect.md',
        compatibility: { level: 'adapted', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] },
        metadata: { capabilities: ['read', 'search'], preferredModelClass: 'reasoning' },
      }],
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('Agents & équipes')
    expect(menu).toHaveTextContent('Architect')
    expect(menu).toHaveTextContent('Bob Shell')
    fireEvent.click(screen.getByRole('button', { name: /Agent Architect/ }))

    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Agent : Architect')).toBeVisible()
    expect(screen.queryByRole('menu', { name: 'Ajouter une pièce jointe' })).not.toBeInTheDocument()
  })

  it('conserve la position du curseur pendant l’ouverture du catalogue', async () => {
    const onSend = vi.fn()
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1, packId: 'ecc', packVersion: '2.2.2', source: 'github:affaan-m/ECC', resolvedRef: '/tmp/ecc',
      installedAt: '', profile: 'core', adapter: 'ecc', enabled: true, files: [], projections: [],
      components: [{
        id: 'ecc/architect', kind: 'agent', name: 'Architect', description: 'Software architecture specialist.', sourcePath: 'agents/architect.md',
        compatibility: { level: 'adapted', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] },
        metadata: { capabilities: ['read', 'search'], preferredModelClass: 'reasoning' },
      }],
    }])
    await renderComposer({ onSend })
    const input = screen.getByRole('textbox') as HTMLDivElement & { setSelectionRange?: (start: number, end: number) => void }
    fireEvent.change(input, { target: { value: 'avant après' } })
    input.setSelectionRange?.(6, 6)

    const attach = screen.getByTitle('Joindre un fichier ou un dossier')
    fireEvent.pointerDown(attach)
    fireEvent.click(attach)
    await waitFor(() => expect(screen.getByRole('textbox', { name: 'Rechercher un agent, skill, plugin ou intégration…' })).toHaveFocus())
    fireEvent.click(screen.getByRole('button', { name: /Agent Architect/ }))

    expect(screen.getByRole('textbox').textContent?.replace(/[×\u200b]/g, '')).toContain('avant Architect après')
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'avant @agent:ecc/architect après',
      'agent',
      [],
      undefined,
      expect.objectContaining({ agentProvider: 'bob' }),
    )
  })

  it('reste stable après une saisie native puis l’insertion d’un plugin', async () => {
    const user = userEvent.setup()
    mocks.getPlugins.mockResolvedValue([{
      id: 'openai-developers', name: 'OpenAI Developers', version: '1.0.0',
      description: 'OpenAI platform tools.', scope: 'personal', category: 'executable',
      manifest: {}, installState: 'installed', validationState: 'valid',
      createdAt: '2026-09-29T00:00:00Z', updatedAt: '2026-09-29T00:00:00Z',
    }])
    await renderComposer()
    const input = screen.getByRole('textbox')

    await user.click(input)
    await user.type(input, 'avant après')
    expect(screen.getByRole('textbox')).toHaveValue('avant après')

    await user.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    await user.click(screen.getByRole('button', { name: /Plugin OpenAI Developers/ }))

    expect(screen.getByRole('textbox')).toHaveValue('avant après ')
    expect(screen.getByLabelText('Plugin : OpenAI Developers')).toBeVisible()
    expect(screen.getByRole('textbox').textContent?.replace(/×/g, '')).toContain('avant après OpenAI Developers')
  })

  it('affiche plusieurs chips plugins côte à côte dans le preview', async () => {
    mocks.getPlugins.mockResolvedValue([
      {
        id: 'bob-work-ibm-pursuit', name: 'Brief Mission IBM', version: '1.0.0',
        description: 'Brief atelier', scope: 'personal', category: 'executable',
        manifest: { specializedMode: { label: 'Mode Brief' } }, installState: 'installed', validationState: 'valid',
        createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
      },
      {
        id: 'bob-work-cto-invest', name: 'CTO Investissements', version: '1.0.0',
        description: 'Screening CTO', scope: 'personal', category: 'executable',
        manifest: { specializedMode: { label: 'Mode CTO' } }, installState: 'installed', validationState: 'valid',
        createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
      },
    ])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    fireEvent.click(screen.getByRole('button', { name: /Brief Mission IBM/ }))
    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    fireEvent.click(screen.getByRole('button', { name: /CTO Investissements/ }))

    expect(screen.getByRole('textbox')).toHaveValue('')
    const chips = screen.getByLabelText('Composants du prompt')
    expect(chips).toHaveTextContent('Brief Mission IBM')
    expect(chips).toHaveTextContent('CTO Investissements')
    expect(chips.querySelectorAll('.prompt-capability-token')).toHaveLength(2)

    fireEvent.click(screen.getByRole('button', { name: 'Retirer Brief Mission IBM' }))
    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Composants du prompt').querySelectorAll('.prompt-capability-token')).toHaveLength(1)
  })

  it('montre le badge Intégré pour Computer Use en skill et en plugin', async () => {
    mocks.getSkills.mockResolvedValue([{
      slug: 'bob-work-computer-use',
      name: 'Computer Use',
      description: 'Contrôle local du Mac.',
      content: '…',
      sourcePath: '/tmp/.bob/skills/bob-work-computer-use/SKILL.md',
      scope: 'global-bob',
      enabled: true,
    }])
    mocks.getPlugins.mockResolvedValue([{
      id: 'builtin-computer-use', name: 'Computer Use', version: '1.0.0',
      description: 'Contrôle local du Mac.', scope: 'personal', category: 'executable',
      manifest: { builtin: true, slug: 'bob-work-computer-use', icon: 'computer' },
      installState: 'installed', validationState: 'valid',
      createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu.querySelectorAll('.skill-builtin-badge').length).toBeGreaterThanOrEqual(2)
    expect(menu).toHaveTextContent('Computer Use')
  })

  it('explique clairement quand aucun plugin n’est activé', async () => {
    await renderComposer()
    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))

    expect(screen.getByText('Aucun skill activé.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Gérer les skills' })).toBeVisible()
    expect(screen.getByText('Aucun plugin activé.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Gérer les plugins' })).toBeVisible()
  })

  it('masque les MCP bob-work du menu Intégrations & MCP', async () => {
    mocks.getMcpServers.mockResolvedValue([
      {
        name: 'bob-work-microsoft',
        transport: 'stdio',
        commandOrUrl: 'python3',
        args: ['microsoft_server.py'],
        enabled: true,
        status: 'ready',
        builtin: true,
        raw: {},
      },
      {
        name: 'mcp-custom-hub',
        transport: 'stdio',
        commandOrUrl: 'python3',
        args: ['hub.py'],
        enabled: true,
        status: 'ready',
        raw: {},
      },
    ])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = await screen.findByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('mcp-custom-hub')
    expect(menu).not.toHaveTextContent('bob-work-microsoft')
  })

  it('liste les intégrations MCP connectées dans le menu plus', async () => {
    mocks.getIntegrationStatuses.mockResolvedValue([{
      integrationId: 'github',
      connected: true,
      authMethod: 'oauth',
      accountLabel: 'akedidi',
      expiresAt: null,
      oauthClientConfigured: false,
      deviceFlowAvailable: true,
      scopeSatisfied: true,
    }])
    mocks.getMcpServers.mockResolvedValue([
      {
        name: 'bob-work-github',
        transport: 'stdio',
        commandOrUrl: 'python3',
        args: ['github_server.py'],
        enabled: true,
        status: 'ready',
        raw: {},
      },
      {
        name: 'mcp-custom-hub',
        transport: 'stdio',
        commandOrUrl: 'python3',
        args: ['hub.py'],
        enabled: true,
        status: 'ready',
        raw: {},
      },
    ])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = await screen.findByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('Intégrations & MCP')
    expect(menu).toHaveTextContent('GitHub')
    expect(menu).toHaveTextContent('mcp-custom-hub')
    const githubRow = screen.getByRole('button', { name: /GitHub/ })
    expect(githubRow.querySelector('.attach-row-icon')).toBeTruthy()
    expect(githubRow.querySelector('.attach-plugin-copy')?.textContent).toContain('GitHub')
    expect(githubRow.querySelector('.attach-row-action')).toBeTruthy()

    fireEvent.click(githubRow)
    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Intégration : GitHub')).toBeVisible()
  })

  it('présente une API REST comme API et insère une mention api', async () => {
    mocks.getMcpServers.mockResolvedValue([{
      name: 'tmdb',
      transport: 'stdio',
      commandOrUrl: 'python3',
      args: ['/tmp/rest_api_server.py'],
      enabled: true,
      status: 'ready',
      raw: { env: {
        BOB_WORK_API_KIND: 'rest',
        BOB_WORK_API_BASE_URL: 'https://api.themoviedb.org/3',
        BOB_WORK_API_SECRET: '<redacted>',
      } },
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = await screen.findByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('APIs configurées')
    const tmdbRow = await screen.findByRole('button', { name: /tmdb/i })
    expect(tmdbRow).toHaveTextContent('REST · https://api.themoviedb.org/3')
    expect(tmdbRow).not.toHaveTextContent('MCP')

    fireEvent.click(tmdbRow)
    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('API : tmdb')).toBeVisible()
  })

  it('shows Plugins before Skills in one shared scroll body', async () => {
    mocks.getSkills.mockResolvedValue(Array.from({ length: 12 }, (_, index) => ({
      slug: `skill-${index}`,
      name: `Skill ${index}`,
      description: `Description ${index}`,
      content: '',
      sourcePath: '',
      scope: 'global-bob',
      enabled: true,
    })))
    mocks.getPlugins.mockResolvedValue([{
      id: 'plugin-cloud-architect', name: 'Cloud Architect', version: '1.0.0',
      description: 'Analyse une architecture cloud.', scope: 'personal', category: 'executable',
      manifest: {}, installState: 'installed', validationState: 'valid',
      createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    const scrollBody = menu.querySelector('.attach-popover-scroll')
    expect(scrollBody).toBeTruthy()
    expect(scrollBody?.textContent).toContain('Cloud Architect')
    expect(scrollBody?.textContent).toContain('Skill 0')
    expect(scrollBody?.textContent?.indexOf('Plugins & modes de travail')).toBeLessThan(scrollBody?.textContent?.indexOf('Skills (instructions)') ?? -1)
    expect(scrollBody).toHaveTextContent('Capacités complètes pouvant inclure des outils, des runtimes et des instructions.')
    expect(scrollBody).toHaveTextContent('Instructions qui guident Bob ; elles peuvent être fournies par un plugin.')
    expect(screen.getByRole('button', { name: /Plugin Cloud Architect/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Skill Skill 0/ })).toBeInTheDocument()
    expect(menu.querySelector('.attach-popover-header')?.textContent).toContain('Fichier')
    expect(menu.querySelectorAll('input.popover-search')).toHaveLength(1)
  })

  it('keeps every catalog section heading available as a sticky scroll marker', async () => {
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    const scrollBody = menu.querySelector('.attach-popover-scroll')
    const headings = Array.from(scrollBody?.querySelectorAll('.attach-popover-section-title') ?? [])

    expect(headings).toHaveLength(6)
    expect(headings.map(heading => heading.getAttribute('data-catalog-section'))).toEqual([
      'agents',
      'plugins',
      'skills',
      'integrations',
      'apis',
      'databases',
    ])
    expect(headings.map(heading => heading.textContent)).toEqual([
      'Agents & équipes',
      'Plugins & modes de travail',
      'Skills (instructions)',
      'Intégrations & MCP',
      'APIs configurées',
      'Bases de données',
    ])
  })

  it('place visiblement le focus dans la recherche à l’ouverture du catalogue', async () => {
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))

    const search = screen.getByRole('textbox', { name: 'Rechercher un agent, skill, plugin ou intégration…' })
    await waitFor(() => expect(search).toHaveFocus())
    expect(search).toHaveClass('popover-search')
  })

  it('filtre skills, plugins et intégrations avec un seul champ de recherche', async () => {
    mocks.getSkills.mockResolvedValue([{
      slug: 'bob-work-github',
      name: 'GitHub',
      description: 'Utiliser gh et GH_TOKEN localement.',
      content: 'Instructions…',
      sourcePath: '/tmp/.bob/skills/bob-work-github/SKILL.md',
      scope: 'global-bob',
      enabled: true,
      builtin: true,
    }])
    mocks.getPlugins.mockResolvedValue([{
      id: 'plugin-cloud-architect', name: 'Cloud Architect', version: '1.0.0',
      description: 'Analyse une architecture cloud.', scope: 'personal', category: 'executable',
      manifest: {}, installState: 'installed', validationState: 'valid',
      createdAt: '2026-08-09T00:00:00Z', updatedAt: '2026-08-09T00:00:00Z',
    }])
    mocks.getIntegrationStatuses.mockResolvedValue([{
      integrationId: 'monday',
      connected: true,
      authMethod: 'token',
      accountLabel: 'bob',
      expiresAt: null,
      oauthClientConfigured: false,
      deviceFlowAvailable: false,
      scopeSatisfied: true,
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = screen.getByRole('menu', { name: 'Ajouter une pièce jointe' })
    const search = screen.getByRole('textbox', { name: 'Rechercher un agent, skill, plugin ou intégration…' })
    expect(menu.querySelectorAll('input.popover-search')).toHaveLength(1)
    expect(menu).toHaveTextContent('Cloud Architect')
    expect(menu).toHaveTextContent('GitHub')
    expect(menu).toHaveTextContent('Monday.com')

    fireEvent.change(search, { target: { value: 'Cloud' } })
    expect(menu).toHaveTextContent('Cloud Architect')
    expect(menu).toHaveTextContent('Aucun skill correspondant.')
    expect(menu).toHaveTextContent('Aucune intégration MCP correspondante.')
    expect(screen.queryByRole('button', { name: /GitHub/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Monday/ })).not.toBeInTheDocument()

    fireEvent.change(search, { target: { value: 'git' } })
    expect(menu).toHaveTextContent('GitHub')
    expect(menu).toHaveTextContent('Aucun plugin correspondant.')
    expect(screen.queryByRole('button', { name: /Cloud Architect/ })).not.toBeInTheDocument()
  })

  it('sélectionne une connexion DB depuis le bouton plus et affiche la puce @db:', async () => {
    mocks.getDbConnections.mockResolvedValue([{
      id: 'db-1',
      name: 'sales',
      engine: 'sqlite',
      config: { filePath: '/tmp/sales.sqlite' },
      hasSecret: false,
      enabled: true,
      createdAt: '2026-08-28T00:00:00Z',
      updatedAt: '2026-08-28T00:00:00Z',
    }])
    await renderComposer()

    fireEvent.click(screen.getByTitle('Joindre un fichier ou un dossier'))
    const menu = await screen.findByRole('menu', { name: 'Ajouter une pièce jointe' })
    expect(menu).toHaveTextContent('Bases de données')
    const dbRow = await screen.findByRole('button', { name: /sales/ })
    expect(dbRow.querySelector('.attach-row-icon')).toBeTruthy()
    expect(dbRow.querySelector('.attach-plugin-copy')?.textContent).toContain('sales')
    expect(dbRow.querySelector('.attach-row-action')).toBeTruthy()
    fireEvent.click(dbRow)

    expect(screen.getByRole('textbox')).toHaveValue('')
    const chips = screen.getByLabelText('Composants du prompt')
    expect(chips).toHaveTextContent('sales')
    expect(chips.querySelectorAll('.prompt-capability-token')).toHaveLength(1)
    fireEvent.click(screen.getByRole('button', { name: 'Retirer sales' }))
    expect(screen.getByRole('textbox')).toHaveValue('')
  })

  it('propose @db:sales dans l’autocomplétion @', async () => {
    mocks.getDbConnections.mockResolvedValue([{
      id: 'db-1',
      name: 'sales',
      engine: 'postgresql',
      config: { host: 'localhost', port: 5432 },
      hasSecret: true,
      enabled: true,
      createdAt: '2026-08-28T00:00:00Z',
      updatedAt: '2026-08-28T00:00:00Z',
    }])
    await renderComposer()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '@sa' } })
    expect(await screen.findByText('Ajouter au prompt')).toBeVisible()
    fireEvent.click(screen.getByRole('option', { name: /sales/ }))
    expect(screen.getByRole('textbox')).toHaveValue('')
    expect(screen.getByLabelText('Base de données : sales')).toBeVisible()
  })

  it('garde @ actif au milieu du prompt et désactive la complétion des mots', async () => {
    mocks.getDbConnections.mockResolvedValue([{
      id: 'db-1',
      name: 'sales',
      engine: 'postgresql',
      config: { host: 'localhost', port: 5432 },
      hasSecret: true,
      enabled: true,
      createdAt: '2026-08-28T00:00:00Z',
      updatedAt: '2026-08-28T00:00:00Z',
    }])
    await renderComposer()
    const input = screen.getByRole('textbox') as HTMLTextAreaElement
    expect(input).toHaveAttribute('autocomplete', 'off')
    expect(input).toHaveAttribute('autocorrect', 'off')
    expect(input).toHaveAttribute('autocapitalize', 'off')
    expect(input).toHaveAttribute('spellcheck', 'false')

    fireEvent.change(input, { target: { value: 'avant @sa après' } })
    input.setSelectionRange('avant @sa'.length, 'avant @sa'.length)
    fireEvent.keyUp(input, { key: 'ArrowLeft' })
    expect(await screen.findByText('Ajouter au prompt')).toBeVisible()
    fireEvent.click(screen.getByRole('option', { name: /sales/ }))
    expect(screen.getByRole('textbox')).toHaveValue('avant après')
    expect(screen.getByLabelText('Base de données : sales')).toBeVisible()
    const editorChildren = Array.from(screen.getByRole('textbox').children).filter(child => !child.hasAttribute('data-caret-anchor'))
    expect(editorChildren[0]?.textContent).toBe('avant ')
    expect(editorChildren[1]).toHaveAttribute('data-capability-kind', 'db')
    expect(editorChildren[2]?.textContent).toBe(' après')
  })
})

describe('Composer slash autocomplete', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    useAppStore.setState({ bobStatus: 'ready' })
    mocks.getPlugins.mockResolvedValue([])
    mocks.getCapabilityPacks.mockResolvedValue([])
    mocks.getSkills.mockResolvedValue([])
    mocks.getIntegrationStatuses.mockResolvedValue([])
    mocks.getMcpServers.mockResolvedValue([])
    mocks.getDbConnections.mockResolvedValue([])
    mocks.listBobSlashCommands.mockResolvedValue([
      { name: 'ask', description: 'Ask Bob a question', source: 'fallback' },
      { name: 'code', description: 'Switch to coding mode', source: 'fallback' },
      { name: 'compact', description: 'Compact conversation context', source: 'fallback' },
      { name: 'condense', description: 'Condense conversation context', source: 'fallback' },
      { name: 'copy', description: 'Copy from conversation history', source: 'fallback' },
      { name: 'init', description: 'Initialize project context', source: 'fallback' },
    ])
    mocks.allowComposerAttachments.mockImplementation(async (paths: string[]) =>
      paths.map(path => ({ path, isDirectory: path.endsWith('dossier-projet') })),
    )
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
  })

  it('refreshes native commands after Bob Shell is updated without remounting', async () => {
    await renderComposer()
    mocks.listBobSlashCommands.mockResolvedValue([
      { name: 'review', description: 'Review code changes', source: 'bob' },
      { name: 'undo', description: 'Undo last prompt', source: 'bob' },
    ])
    await act(async () => { window.dispatchEvent(new Event('bob-shell-changed')) })
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/rev' } })
    expect(await screen.findByRole('option', { name: /review/ })).toBeVisible()
  })

  it('shows native Bob commands when the user types /', async () => {
    await renderComposer()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/' } })
    expect(await screen.findByText('Commandes Bob')).toBeVisible()
    expect(screen.getByRole('option', { name: /\/condense/i })).toBeVisible()
    expect(screen.getByRole('option', { name: /\/code/i })).toBeVisible()
  })

  it('filters /co to code, compact, condense and copy', async () => {
    await renderComposer()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/co' } })
    await screen.findByText('Commandes Bob')
    expect(screen.getByRole('option', { name: /\/code/i })).toBeVisible()
    expect(screen.getByRole('option', { name: /\/condense/i })).toBeVisible()
    expect(screen.getByRole('option', { name: /\/compact/i })).toBeVisible()
    expect(screen.queryByRole('option', { name: /\/init/i })).not.toBeInTheDocument()
  })

  it('inserts the highlighted command on Enter without sending', async () => {
    const onSend = vi.fn()
    await renderComposer({ onSend })
    const input = screen.getByRole('textbox')
    fireEvent.change(input, { target: { value: '/co' } })
    await screen.findByText('Commandes Bob')
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(screen.getByRole('textbox')).toHaveValue('/code ')
    expect(onSend).not.toHaveBeenCalled()
  })

  it('closes the list on Escape and keeps the typed text', async () => {
    await renderComposer()
    const input = screen.getByRole('textbox')
    fireEvent.change(input, { target: { value: '/co' } })
    await screen.findByText('Commandes Bob')
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(screen.queryByText('Commandes Bob')).not.toBeInTheDocument()
    expect(input).toHaveValue('/co')
  })

  it('shows an API key hint and disables send when Bob is unauthenticated', async () => {
    useAppStore.setState({ bobStatus: 'unauthenticated' })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    expect(screen.getByRole('alert')).toHaveTextContent('Aucune clé API valide')
    expect(screen.getByRole('button', { name: 'Réglages → IBM Bob Shell' })).toBeVisible()
    const input = screen.getByRole('textbox')
    fireEvent.change(input, { target: { value: 'Bonjour' } })
    expect(screen.getByRole('button', { name: 'Envoyer le prompt' })).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).not.toHaveBeenCalled()
  })

  it('hides ICA provider and model pills until credentials are saved and working', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: false,
      keyPresent: false,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: '',
      reasoningEffort: 'medium',
      models: [],
      verifiedUrl: '',
    })
    await renderComposer()
    expect(screen.queryByRole('button', { name: 'Moteur d’agent' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Modèle et raisonnement' })).not.toBeInTheDocument()
  })

  it('hides ICA controls when a key is saved but the prediction test has not succeeded', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: false,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: '',
      reasoningEffort: 'medium',
      models: [],
      verifiedUrl: '',
    })
    await renderComposer()
    expect(screen.queryByRole('button', { name: 'Moteur d’agent' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Modèle et raisonnement' })).not.toBeInTheDocument()
  })

  it('lists Bob plus every ready Agno source in Agent runtime', async () => {
    vi.mocked(getIcaStatus).mockImplementation(async (kind?: 'ica' | 'ollama' | 'custom') => {
      if (kind === 'ollama') {
        return {
          ready: true,
          keyPresent: true,
          apiUrl: 'http://127.0.0.1:11434/v1',
          defaultModel: 'llama3.2',
          reasoningEffort: 'medium',
          models: ['llama3.2'],
          verifiedUrl: 'http://127.0.0.1:11434/v1',
        }
      }
      if (kind === 'custom') {
        return {
          ready: true,
          keyPresent: true,
          apiUrl: 'https://models.example.com/v1',
          defaultModel: 'gpt-custom',
          reasoningEffort: 'medium',
          models: ['gpt-custom'],
          verifiedUrl: 'https://models.example.com/v1',
        }
      }
      return {
        ready: true,
        keyPresent: true,
        apiUrl: 'https://api.servicesessentials.ibm.com/v1',
        defaultModel: 'gpt-4o',
        reasoningEffort: 'medium',
        models: ['gpt-4o'],
        verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
      }
    })
    await renderComposer()
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    expect(screen.getByRole('button', { name: /^Bob / })).toBeEnabled()
    expect(screen.getByRole('button', { name: /ICA/ })).toBeEnabled()
    expect(screen.getByRole('button', { name: /Ollama local/ })).toBeEnabled()
    expect(screen.getByRole('button', { name: /API LLM personnalisée/ })).toBeEnabled()
  })

  it('limits the runtime menu to the agents enabled by the release', async () => {
    ;(globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__ = 'bob,custom'
    vi.mocked(getIcaStatus).mockImplementation(async kind => ({
      ready: true,
      keyPresent: true,
      apiUrl: kind === 'custom' ? 'https://models.example.com/v1' : 'https://disabled.example.com/v1',
      defaultModel: 'release-model',
      reasoningEffort: 'medium',
      models: ['release-model'],
      verifiedUrl: kind === 'custom' ? 'https://models.example.com/v1' : 'https://disabled.example.com/v1',
    }))

    await renderComposer()
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    expect(screen.getByRole('button', { name: /^Bob / })).toBeEnabled()
    expect(screen.getByRole('button', { name: /API LLM personnalisée/ })).toBeEnabled()
    expect(screen.queryByRole('button', { name: /ICA/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Ollama local/ })).not.toBeInTheDocument()
    expect(vi.mocked(getIcaStatus).mock.calls.map(call => call[0])).toEqual(['custom'])
  })

  it('uses the sole inference source automatically when Bob is excluded', async () => {
    ;(globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__ = 'custom'
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://models.example.com/v1',
      defaultModel: 'custom-model',
      reasoningEffort: 'medium',
      models: ['custom-model'],
      verifiedUrl: 'https://models.example.com/v1',
    })
    const onSend = vi.fn()

    await renderComposer({ onSend })
    expect(screen.queryByRole('button', { name: 'Moteur d’agent' })).not.toBeInTheDocument()
    expect(await screen.findByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('custom-model')
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Utilise le modèle custom' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))

    expect(onSend).toHaveBeenCalledWith(
      'Utilise le modèle custom',
      'orchestrator',
      [],
      undefined,
      expect.objectContaining({ agentProvider: 'ica', icaEndpointKind: 'custom', icaModel: 'custom-model' }),
    )
  })

  it('shows a combined ICA model and reasoning pill after choosing ICA', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    await renderComposer()
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    expect(await screen.findByRole('button', { name: 'Modèle et raisonnement' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('medium')
    fireEvent.click(screen.getByRole('button', { name: 'Modèle et raisonnement' }))
    expect(await screen.findByRole('button', { name: /gpt-4o/i })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: /claude-sonnet-4-5/i }))
    fireEvent.click(screen.getByRole('button', { name: 'Modèle et raisonnement' }))
    fireEvent.click(screen.getByRole('button', { name: /^high$/ }))
    expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('high')
    expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('claude-sonnet-4-5')
    expect(screen.queryByRole('button', { name: /Mode Bob/ })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Modes Agno : Orchestrator' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Modes Agno : Orchestrator' }))
    expect(screen.getByRole('button', { name: /^Ask / })).toBeVisible()
    expect(screen.getByRole('button', { name: /^Plan / })).toBeVisible()
    expect(screen.getByRole('button', { name: /^Orchestrator / })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: /^Ask / }))
    expect(screen.getByRole('button', { name: 'Modes Agno : Ask' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Modes Agno : Ask' }))
    fireEvent.click(screen.getByRole('button', { name: /^Orchestrator / }))
    expect(screen.getByRole('button', { name: 'Modes Agno : Orchestrator' })).toBeVisible()

    const toolbarEnd = document.querySelector('.composer-toolbar-end')
    expect(toolbarEnd).toBeTruthy()
    const pillLabels = Array.from(toolbarEnd!.querySelectorAll('.composer-pill'))
      .map(node => (node as HTMLElement).getAttribute('aria-label') || '')
    const providerIdx = pillLabels.indexOf('Moteur d’agent')
    const modelIdx = pillLabels.indexOf('Modèle et raisonnement')
    const modeIdx = pillLabels.indexOf('Modes Agno : Orchestrator')
    const permsIdx = pillLabels.indexOf('Permissions de tâche')
    expect(providerIdx).toBe(0)
    expect(modelIdx).toBeGreaterThan(providerIdx)
    expect(modeIdx).toBeGreaterThan(modelIdx)
    expect(permsIdx).toBeGreaterThan(modeIdx)
  })

  it('restores the configured custom provider when settings arrive after readiness checks', async () => {
    let resolveSettings!: (value: Awaited<ReturnType<typeof getSettings>>) => void
    vi.mocked(getSettings).mockImplementationOnce(() => new Promise(resolve => { resolveSettings = resolve }))
    vi.mocked(getIcaStatus).mockImplementation(async kind => ({
      ready: kind === 'custom', keyPresent: kind === 'custom',
      apiUrl: 'http://127.0.0.1:8000/v1', defaultModel: 'local-model',
      reasoningEffort: 'medium', models: ['local-model'],
      verifiedUrl: 'http://127.0.0.1:8000/v1',
    }))
    const onSend = vi.fn()
    await renderComposer({ onSend })
    await waitFor(() => expect(getIcaStatus).toHaveBeenCalledWith('custom'))
    await act(async () => resolveSettings({
      defaultMode: 'agent', agentProvider: 'ica', icaEndpointKind: 'custom',
      icaDefaultModel: 'local-model',
    } as Awaited<ReturnType<typeof getSettings>>))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Moteur d’agent' })).toHaveTextContent('API LLM personnalisée'))
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Retrouve mon contexte' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith('Retrouve mon contexte', 'orchestrator', [], undefined,
      expect.objectContaining({ agentProvider: 'ica', icaEndpointKind: 'custom', icaModel: 'local-model' }))
  })

  it('passes the current ICA model on send so title generation cannot mix with Bob', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Modèle et raisonnement' }))
    fireEvent.click(await screen.findByRole('button', { name: /claude-sonnet-4-5/i }))
    fireEvent.click(screen.getByRole('button', { name: 'Modèle et raisonnement' }))
    fireEvent.click(screen.getByRole('button', { name: /^high$/ }))
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Résume le budget' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Résume le budget',
      'orchestrator',
      [],
      undefined,
      { agentProvider: 'ica', icaEndpointKind: 'ica', icaModel: 'claude-sonnet-4-5', icaReasoningEffort: 'high' },
    )
  })

  it('selects Auto directly alongside the other modes', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Modes Agno : Orchestrator' }))
    const auto = screen.getByRole('button', { name: /^Auto / })
    fireEvent.click(auto)
    expect(screen.getByRole('button', { name: 'Modes Agno : Auto' })).toBeVisible()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Explique ce repository' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Explique ce repository',
      'auto',
      [],
      undefined,
      expect.objectContaining({ agentProvider: 'ica' }),
    )
  })

  it('keeps the prompt ICA model when a stale status refresh still reports the old default', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Modèle et raisonnement' }))
    fireEvent.click(await screen.findByRole('button', { name: /claude-sonnet-4-5/i }))
    await act(async () => {
      window.dispatchEvent(new CustomEvent('bob-settings-updated', { detail: { agentProvider: 'ica' } }))
    })
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('claude-sonnet-4-5')
    })
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Utilise Claude' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Utilise Claude',
      'orchestrator',
      [],
      undefined,
      { agentProvider: 'ica', icaEndpointKind: 'ica', icaModel: 'claude-sonnet-4-5', icaReasoningEffort: 'medium' },
    )
  })

  it('adopts the settings default ICA model when settings are saved', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'claude-sonnet-4-5',
      reasoningEffort: 'high',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    await act(async () => {
      window.dispatchEvent(new CustomEvent('bob-settings-updated', {
        detail: {
          agentProvider: 'ica',
          icaEndpointKind: 'ollama',
          icaDefaultModel: 'claude-sonnet-4-5',
          icaReasoningEffort: 'high',
        },
      }))
    })
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toHaveTextContent('claude-sonnet-4-5')
      expect(screen.getByRole('button', { name: 'Moteur d’agent' })).toHaveTextContent('Ollama local')
    })
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Depuis les réglages' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Depuis les réglages',
      'orchestrator',
      [],
      undefined,
      { agentProvider: 'ica', icaEndpointKind: 'ollama', icaModel: 'claude-sonnet-4-5', icaReasoningEffort: 'high' },
    )
  })

  it('sends agentProvider ica for Ollama and custom so Agno is the agent runtime', async () => {
    vi.mocked(getIcaStatus).mockImplementation(async (kind?: 'ica' | 'ollama' | 'custom') => {
      if (kind === 'ollama') {
        return {
          ready: true,
          keyPresent: true,
          apiUrl: 'http://127.0.0.1:11434/v1',
          defaultModel: 'llama3.2',
          reasoningEffort: 'medium',
          models: ['llama3.2'],
          verifiedUrl: 'http://127.0.0.1:11434/v1',
        }
      }
      if (kind === 'custom') {
        return {
          ready: true,
          keyPresent: true,
          apiUrl: 'https://models.example.com/v1',
          defaultModel: 'gpt-custom',
          reasoningEffort: 'medium',
          models: ['gpt-custom'],
          verifiedUrl: 'https://models.example.com/v1',
        }
      }
      return {
        ready: false,
        keyPresent: false,
        apiUrl: '',
        defaultModel: '',
        reasoningEffort: 'medium',
        models: [],
        verifiedUrl: '',
      }
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })

    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /Ollama local/ }))
    expect(screen.getByRole('button', { name: 'Moteur d’agent' })).toHaveTextContent('Ollama local')
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Via Ollama Agno' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Via Ollama Agno',
      'orchestrator',
      [],
      undefined,
      expect.objectContaining({ agentProvider: 'ica', icaEndpointKind: 'ollama', icaModel: 'llama3.2' }),
    )

    onSend.mockClear()
    fireEvent.click(screen.getByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /API LLM personnalisée/ }))
    expect(screen.getByRole('button', { name: 'Moteur d’agent' })).toHaveTextContent('API LLM personnalisée')
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Via custom Agno' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Via custom Agno',
      'orchestrator',
      [],
      undefined,
      expect.objectContaining({ agentProvider: 'ica', icaEndpointKind: 'custom', icaModel: 'gpt-custom' }),
    )
  })

  it('restores Bob modes and omits the Agno runtime when switching back from Agno', async () => {
    vi.mocked(getIcaStatus).mockResolvedValue({
      ready: true,
      keyPresent: true,
      apiUrl: 'https://api.servicesessentials.ibm.com/v1',
      defaultModel: 'gpt-4o',
      reasoningEffort: 'medium',
      models: ['gpt-4o', 'claude-sonnet-4-5'],
      verifiedUrl: 'https://api.servicesessentials.ibm.com/v1',
    })
    const onSend = vi.fn()
    await renderComposer({ onSend })
    fireEvent.click(await screen.findByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /ICA/ }))
    expect(await screen.findByRole('button', { name: 'Modes Agno : Orchestrator' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Modèle et raisonnement' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Moteur d’agent' }))
    fireEvent.click(screen.getByRole('button', { name: /^Bob / }))
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Modes IBM Bob : Agent' })).toBeVisible()
    })
    expect(screen.queryByRole('button', { name: 'Modèle et raisonnement' })).not.toBeInTheDocument()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Revenir à Bob Shell' } })
    fireEvent.click(screen.getByRole('button', { name: 'Envoyer le prompt' }))
    expect(onSend).toHaveBeenCalledWith(
      'Revenir à Bob Shell',
      'agent',
      [],
      undefined,
      { agentProvider: 'bob' },
    )
  })

  it('résout explicitement les mentions agent, team et workflow des packs', async () => {
    mocks.getCapabilityPacks.mockResolvedValue([{
      schemaVersion: 1, packId: 'demo', packVersion: '1.0.0', source: 'local', resolvedRef: '/tmp/demo',
      installedAt: '', profile: 'core', adapter: 'agent-skills', enabled: true, files: [], projections: [],
      components: [
        { id: 'demo/reviewer', kind: 'agent', name: 'Reviewer', description: '', sourcePath: 'agents/reviewer.md', compatibility: { level: 'adapted', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } },
        { id: 'demo/council', kind: 'team', name: 'Council', description: '', sourcePath: 'teams/council.md', compatibility: { level: 'adapted', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } },
        { id: 'demo/review-flow', kind: 'workflow', name: 'Review flow', description: '', sourcePath: 'workflows/review.yaml', compatibility: { level: 'emulated', provider: 'provider-independent', runtime: 'bob-work', operatingSystems: ['macos'], notes: [] } },
      ],
    }])
    await renderComposer()
    const textarea = screen.getByRole('textbox')
    fireEvent.change(textarea, { target: { value: '@agent:demo/reviewer' } })
    expect(await screen.findByLabelText('Agent : Reviewer')).toBeVisible()
    fireEvent.change(textarea, { target: { value: '@team:demo/council @workflow:demo/review-flow' } })
    expect(await screen.findByLabelText('Équipe : Council')).toBeVisible()
    expect(screen.getByLabelText('Workflow : Review flow')).toBeVisible()
  })
})
