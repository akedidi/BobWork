import { render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ModesSettingsTab from './ModesSettingsTab'

vi.mock('../ModesView', () => ({
  default: () => <div data-testid="bob-modes" />,
}))

describe('ModesSettingsTab', () => {
  afterEach(() => {
    delete (globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__
  })

  it('shows the Agno capability contract for Ask and Plan', () => {
    ;(globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__ = 'ica'
    render(<ModesSettingsTab />)

    const planCard = screen.getByText('Plan').closest<HTMLElement>('.mode-card')
    expect(planCard).not.toBeNull()
    expect(within(planCard!).getAllByText(/^(read|edit|browser|mcp|skill|todo|subagent|mode)$/).map(node => node.textContent)).toEqual([
      'read',
      'edit',
      'browser',
      'mcp',
      'skill',
      'todo',
      'subagent',
      'mode',
    ])

    const askCard = screen.getByText('Ask').closest<HTMLElement>('.mode-card')
    expect(askCard).not.toBeNull()
    expect(within(askCard!).getByText('read')).toBeVisible()
    expect(within(askCard!).getByText('mcp')).toBeVisible()
    expect(within(askCard!).getByText('skill')).toBeVisible()
    expect(within(askCard!).getByText('subagent')).toBeVisible()
    expect(within(askCard!).queryByText('mode')).not.toBeInTheDocument()
    expect(within(askCard!).queryByText('edit')).not.toBeInTheDocument()
    expect(within(askCard!).queryByText('execute')).not.toBeInTheDocument()
  })
})
