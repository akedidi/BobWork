import type { BobMode } from '@bob-work/shared-types'

export const AGNO_MODES: BobMode[] = [
  {
    slug: 'ask',
    name: 'Ask',
    description: 'Read-only questions, explanations, and exploration; no commands or changes',
    groups: ['read', 'browser', 'mcp', 'skill', 'subagent'],
    builtin: true,
    source: 'ica',
  },
  {
    slug: 'plan',
    name: 'Plan',
    description: 'Research and design a plan for user review before implementation',
    groups: ['read', 'edit', 'browser', 'mcp', 'skill', 'todo', 'subagent', 'mode'],
    builtin: true,
    source: 'ica',
  },
  {
    slug: 'orchestrator',
    name: 'Orchestrator',
    description: 'Delegates parallel work and replans when evidence invalidates the strategy',
    groups: ['read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode'],
    builtin: true,
    source: 'ica',
  },
]

export const AGNO_AUTO_MODE: BobMode = {
  slug: 'auto',
  name: 'Auto',
  description: 'Choose Ask, Plan, or Orchestrator from the request',
  groups: ['read', 'edit', 'execute', 'mcp', 'skill', 'todo', 'subtask', 'subagent', 'mode'],
  builtin: true,
  source: 'ica',
}

export const AGNO_MODE_CARDS: BobMode[] = [AGNO_AUTO_MODE, ...AGNO_MODES]
