export const AGENT_SOURCES = ['bob', 'ica', 'ollama', 'custom'] as const

export type ReleaseAgentSource = typeof AGENT_SOURCES[number]

export function parseReleaseAgentSupport(raw: string | undefined): ReleaseAgentSource[] {
  const normalized = raw?.trim().toLowerCase()
  if (!normalized || normalized === 'all') return [...AGENT_SOURCES]
  const requested = normalized.split(',').map(value => value.trim()).filter(Boolean)
  const enabled = AGENT_SOURCES.filter(source => requested.includes(source))
  return enabled.length > 0 ? enabled : [...AGENT_SOURCES]
}

export function releaseAgentSources(): ReleaseAgentSource[] {
  const testOverride = (globalThis as typeof globalThis & { __BOB_TEST_AGENT_SUPPORT__?: string }).__BOB_TEST_AGENT_SUPPORT__
  return parseReleaseAgentSupport(testOverride ?? import.meta.env.VITE_BOB_AGENT_SUPPORT)
}

export function releaseSupportsAgent(source: ReleaseAgentSource): boolean {
  return releaseAgentSources().includes(source)
}

export function releaseInferenceSources(): Exclude<ReleaseAgentSource, 'bob'>[] {
  return releaseAgentSources().filter((source): source is Exclude<ReleaseAgentSource, 'bob'> => source !== 'bob')
}

export function releaseDefaultAgentProvider(): 'bob' | 'ica' {
  return releaseSupportsAgent('bob') ? 'bob' : 'ica'
}
