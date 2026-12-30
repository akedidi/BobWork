/** Explicit prompt commands open a reviewable integration form instead of
 * sending credentials to a model or silently changing connection state. */
export type IntegrationPromptIntent =
  | { tab: 'apis'; apiKeyPreset: { name: string; url: string; authMode: 'bearer' } }
  | { tab: 'db'; dbPreset: { name: string; engine: 'sqlite'; filePath: string } }

export function parseIntegrationPrompt(text: string): IntegrationPromptIntent | null {
  const prompt = text.trim()
  const api = prompt.match(/^(?:connecte|ajoute|configure)\s+(?:une?\s+)?api\s+([a-z][a-z0-9-]{1,63})\s+(https:\/\/\S+)$/i)
  if (api) {
    try {
      const url = new URL(api[2])
      if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash) return null
      return { tab: 'apis', apiKeyPreset: { name: api[1].toLowerCase(), url: url.toString(), authMode: 'bearer' } }
    } catch { return null }
  }
  const sqlite = prompt.match(/^(?:connecte|ajoute|configure)\s+(?:une?\s+)?(?:base\s+de\s+donn[eé]es|db)\s+([a-z][a-z0-9-]{1,63})\s+sqlite\s+(\/\S+)$/i)
  if (sqlite && !sqlite[2].includes('..') && !sqlite[2].includes('?') && !sqlite[2].includes('#')) {
    return { tab: 'db', dbPreset: { name: sqlite[1].toLowerCase(), engine: 'sqlite', filePath: sqlite[2] } }
  }
  return null
}

export function isIntegrationCommand(text: string): boolean {
  return /^(?:connecte|ajoute|configure)\s+(?:une?\s+)?(?:api|db|base\s+de\s+donn[eé]es)\b/i.test(text.trim())
}
