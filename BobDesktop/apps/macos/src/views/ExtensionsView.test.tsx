import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ExtensionsView from './ExtensionsView'

const mocks = vi.hoisted(() => ({
  getSkills: vi.fn(),
  saveSkill: vi.fn(),
  setSkillEnabled: vi.fn(),
  deleteSkill: vi.fn(),
  openPreviewResource: vi.fn(),
}))

vi.mock('../lib/ipc', () => ({
  getSkills: mocks.getSkills,
  saveSkill: mocks.saveSkill,
  setSkillEnabled: mocks.setSkillEnabled,
  deleteSkill: mocks.deleteSkill,
  openPreviewResource: mocks.openPreviewResource,
}))

function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location">{`${location.pathname}|${JSON.stringify(location.state)}`}</div>
}

const skills = [{
  slug: 'analyse-contrats',
  name: 'Analyse contrats',
  description: 'Relit un contrat et liste les risques.',
  content: 'Étapes…',
  scope: 'global-bob',
  enabled: true,
  sourcePath: '/Users/me/.bob/skills/analyse-contrats/SKILL.md',
  createdAt: '2026-08-11T12:00:00Z',
  updatedAt: '2026-08-12T09:30:00Z',
}]

describe('ExtensionsView', () => {
  beforeEach(() => {
    mocks.getSkills.mockResolvedValue(skills)
    mocks.saveSkill.mockResolvedValue(skills[0])
    mocks.setSkillEnabled.mockResolvedValue(undefined)
    mocks.deleteSkill.mockResolvedValue(undefined)
    mocks.openPreviewResource.mockResolvedValue(undefined)
  })

  it('ouvre le chat pour créer un skill, sans wizard ni popup', async () => {
    render(
      <MemoryRouter initialEntries={['/skills']}>
        <Routes>
          <Route path="/skills" element={<ExtensionsView />} />
          <Route path="/chat" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Formulaire' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Importer un skill' })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: '+ Nouveau skill' }))

    await waitFor(() => {
      const probe = screen.getByTestId('location').textContent ?? ''
      expect(probe.startsWith('/chat|')).toBe(true)
      expect(probe).toContain('skill_builder')
      expect(probe).not.toContain('initialPrompt')
    })
    expect(screen.queryByRole('dialog', { name: 'Nouveau skill' })).not.toBeInTheDocument()
  })

  it('ouvre le chat avec le prompt d’import skill open-source', async () => {
    render(
      <MemoryRouter initialEntries={['/skills']}>
        <Routes>
          <Route path="/skills" element={<ExtensionsView />} />
          <Route path="/chat" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Importer un skill' }))

    await waitFor(() => {
      const probe = screen.getByTestId('location').textContent ?? ''
      expect(probe.startsWith('/chat|')).toBe(true)
      expect(probe).toContain('rapatrier un skill open-source')
      expect(probe).toContain('skill-creator')
    })
  })

  it('affiche tous les skills intégrés du plus récent au plus ancien', async () => {
    mocks.getSkills.mockResolvedValue([
      {
        slug: 'bob-work-computer-use',
        name: 'Computer Use',
        description: 'Contrôle le Mac.',
        content: '',
        scope: 'global-bob',
        enabled: true,
        sourcePath: '/Users/me/.bob/skills/bob-work-computer-use/SKILL.md',
        builtin: true,
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
      {
        slug: 'old-brief',
        name: 'Ancien brief',
        description: 'Skill perso ancien.',
        content: '',
        scope: 'global-bob',
        enabled: true,
        sourcePath: '/Users/me/.bob/skills/old-brief/SKILL.md',
        createdAt: '2026-08-01T10:00:00Z',
        updatedAt: '2026-08-01T10:00:00Z',
      },
      {
        slug: 'new-brief',
        name: 'Nouveau brief',
        description: 'Skill perso récent.',
        content: '',
        scope: 'global-bob',
        enabled: true,
        sourcePath: '/Users/me/.bob/skills/new-brief/SKILL.md',
        createdAt: '2026-08-10T10:00:00Z',
        updatedAt: '2026-08-12T09:00:00Z',
      },
    ])
    render(
      <MemoryRouter>
        <ExtensionsView />
      </MemoryRouter>,
    )
    await screen.findByText('Nouveau brief')
    const titles = document.querySelectorAll('.skill-row-copy strong')
    expect([...titles].map(node => node.textContent)).toEqual([
      'Nouveau brief',
      'Ancien brief',
      'Computer Use',
    ])
  })

  it('groups ICA packs, including script skills, in an ICA section', async () => {
    mocks.getSkills.mockResolvedValue([
      ...skills,
      {
        slug: 'planning',
        name: 'Planning',
        description: 'Structure a consulting plan.',
        content: '',
        scope: 'global-ica',
        enabled: true,
        builtin: true,
        sourcePath: '/Users/me/Documents/skills/planning/SKILL.md',
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
      {
        slug: 'pptx-ibm',
        name: 'PowerPoint IBM',
        description: 'Build IBM PowerPoint decks.',
        content: '',
        scope: 'global-ica',
        enabled: true,
        builtin: true,
        sourcePath: '/Users/me/Documents/skills/pptx-ibm/SKILL.md',
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
    ])
    render(
      <MemoryRouter>
        <ExtensionsView />
      </MemoryRouter>,
    )
    expect(await screen.findByTestId('skill-section-ica')).toBeVisible()
    expect(screen.getByTestId('skill-section-personal')).toBeVisible()
    expect(within(screen.getByTestId('skill-section-ica')).getByText('Planning')).toBeVisible()
    expect(within(screen.getByTestId('skill-section-ica')).getByText('PowerPoint IBM')).toBeVisible()
    expect(screen.getByTestId('skill-section-ica').querySelectorAll('.plugin-icon--ica')).toHaveLength(2)
    expect(screen.getByTestId('skill-section-ica').querySelectorAll('.skill-builtin-badge')).toHaveLength(0)
    expect(screen.getByTestId('skill-section-ica').querySelectorAll('.skill-scope-badge')).toHaveLength(2)
    expect(within(screen.getByTestId('skill-section-personal')).getByText('Analyse contrats')).toBeVisible()
  })

  it('filtre les skills par Tous / Personnel / ICA / Intégrés', async () => {
    mocks.getSkills.mockResolvedValue([
      ...skills,
      {
        slug: 'planning',
        name: 'Planning',
        description: 'Structure a consulting plan.',
        content: '',
        scope: 'global-ica',
        enabled: true,
        builtin: true,
        sourcePath: '/Users/me/Documents/skills/planning/SKILL.md',
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
      {
        slug: 'bob-work-computer-use',
        name: 'Computer Use',
        description: 'Contrôle le Mac.',
        content: '',
        scope: 'global-bob',
        enabled: true,
        builtin: true,
        sourcePath: '/Users/me/.bob/skills/bob-work-computer-use/SKILL.md',
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
    ])
    render(
      <MemoryRouter>
        <ExtensionsView />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Tous' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'Personnel' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'ICA' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Intégrés' })).toBeVisible()

    fireEvent.click(screen.getByRole('button', { name: 'ICA' }))
    expect(screen.getByRole('button', { name: 'ICA' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('skill-section-ica')).toBeVisible()
    expect(screen.queryByTestId('skill-section-personal')).not.toBeInTheDocument()
    expect(screen.queryByTestId('skill-section-builtin')).not.toBeInTheDocument()
    expect(screen.getByText('Planning')).toBeVisible()
    expect(screen.queryByText('Analyse contrats')).not.toBeInTheDocument()
    expect(screen.queryByText('Computer Use')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Personnel' }))
    expect(screen.getByTestId('skill-section-personal')).toBeVisible()
    expect(screen.getByText('Analyse contrats')).toBeVisible()
    expect(screen.queryByText('Planning')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Intégrés' }))
    expect(screen.getByTestId('skill-section-builtin')).toBeVisible()
    expect(screen.getByText('Computer Use')).toBeVisible()
    expect(screen.queryByText('Analyse contrats')).not.toBeInTheDocument()
  })

  it('masque le filtre Personnel s’il n’y a aucun skill perso', async () => {
    mocks.getSkills.mockResolvedValue([
      {
        slug: 'bob-work-computer-use',
        name: 'Computer Use',
        description: 'Contrôle le Mac.',
        content: '',
        scope: 'global-bob',
        enabled: true,
        builtin: true,
        sourcePath: '/Users/me/.bob/skills/bob-work-computer-use/SKILL.md',
        createdAt: '2026-08-11T12:00:00Z',
        updatedAt: '2026-08-11T12:00:00Z',
      },
    ])
    render(
      <MemoryRouter>
        <ExtensionsView />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('button', { name: 'Tous' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Intégrés' })).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Personnel' })).not.toBeInTheDocument()
  })

  it('ouvre le formulaire manuel en option secondaire', async () => {
    render(
      <MemoryRouter>
        <ExtensionsView />
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Formulaire' }))

    expect(screen.getByText('Skill — formulaire')).toBeVisible()
    expect(screen.getByPlaceholderText('analyse-contrats')).toBeVisible()
    expect(screen.getByPlaceholderText(/Relit un contrat/)).toBeVisible()
  })

  it('ouvre le skill demandé depuis un plugin', async () => {
    render(
      <MemoryRouter initialEntries={[{ pathname: '/skills', state: { skillSlug: 'analyse-contrats' } }]}>
        <ExtensionsView />
      </MemoryRouter>,
    )
    expect(await screen.findByRole('complementary', { name: 'Détails du skill Analyse contrats' })).toBeVisible()
    expect(screen.getByText('/Users/me/.bob/skills/analyse-contrats/SKILL.md')).toBeVisible()
    expect(screen.getByText('Créé le')).toBeVisible()
    expect(screen.getByText('Modifié le')).toBeVisible()
  })

  it('ouvre le dossier du package depuis le détail du skill', async () => {
    render(
      <MemoryRouter initialEntries={[{ pathname: '/skills', state: { skillSlug: 'analyse-contrats' } }]}>
        <ExtensionsView />
      </MemoryRouter>,
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Ouvrir le dossier du skill' }))
    await waitFor(() => expect(mocks.openPreviewResource).toHaveBeenCalledWith('/Users/me/.bob/skills/analyse-contrats'))
  })
})
