import { describe, expect, it } from 'vitest'
import { AGNO_AUTO_MODE, AGNO_MODES } from './agnoModes'

describe('Agno mode capabilities', () => {
  it('keeps Ask read-only with Explore, MCP and skills', () => {
    const ask = AGNO_MODES.find(mode => mode.slug === 'ask')
    expect(ask?.groups).toEqual(['read', 'browser', 'mcp', 'skill', 'subagent'])
  })

  it('exposes the planning-only capability set', () => {
    const plan = AGNO_MODES.find(mode => mode.slug === 'plan')
    expect(plan?.groups).toEqual([
      'read',
      'edit',
      'browser',
      'mcp',
      'skill',
      'todo',
      'subagent',
      'mode',
    ])
    expect(plan?.groups).not.toContain('execute')
  })

  it('lets Auto advertise every capability it may select', () => {
    expect(AGNO_AUTO_MODE.groups).toContain('subagent')
    expect(AGNO_AUTO_MODE.groups).toContain('mode')
  })
})
