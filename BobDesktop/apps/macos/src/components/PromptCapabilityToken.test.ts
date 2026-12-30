import { describe, expect, it } from 'vitest'
import { parsePromptRichContent, PROMPT_CAPABILITY_COLORS, type PromptCapabilityKind } from './PromptCapabilityToken'

describe('PROMPT_CAPABILITY_COLORS', () => {
  it('uses a distinct text color for every prompt capability type', () => {
    const kinds: PromptCapabilityKind[] = [
      'plugin',
      'skill',
      'agent',
      'integration',
      'team',
      'workflow',
      'api',
      'mcp',
      'db',
      'audio',
    ]
    const colors = kinds.map(kind => PROMPT_CAPABILITY_COLORS[kind].toLowerCase())

    expect(new Set(colors).size).toBe(kinds.length)
  })
})

describe('parsePromptRichContent', () => {
  it('separates plain text typed immediately after Agent Evaluator', () => {
    expect(parsePromptRichContent(
      '@agent:ecc/agent-evaluatorbonjour',
      [{ kind: 'agent', id: 'ecc/agent-evaluator', label: 'Agent Evaluator' }],
    )).toEqual([
      { kind: 'agent', id: 'ecc/agent-evaluator' },
      { kind: 'text', value: 'bonjour' },
    ])
  })

  it('recovers plain text concatenated to known legacy capability ids', () => {
    expect(parsePromptRichContent(
      '@plugin:canva-design-sandbox-v2 eeeedeee @agent:ecc/agentic-engineeringgevvedvzvdzvezva',
      [
        { kind: 'plugin', id: 'canva-design-sandbox-v2', label: 'Canva Design Sandbox V2' },
        { kind: 'agent', id: 'ecc/agentic-engineering', label: 'ECC Agentic Engineering' },
      ],
    )).toEqual([
      { kind: 'plugin', id: 'canva-design-sandbox-v2' },
      { kind: 'text', value: ' eeeedeee ' },
      { kind: 'agent', id: 'ecc/agentic-engineering' },
      { kind: 'text', value: 'gevvedvzvdzvezva' },
    ])
  })
})
