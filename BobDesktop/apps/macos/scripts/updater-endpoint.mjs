/**
 * Single source of truth for the Bob Work Tauri updater endpoint.
 *
 * Production clients poll the GitHub Enterprise releases of the BobWork repo.
 * CI may override via BOBWORK_UPDATER_ENDPOINT, or derive from
 * GITHUB_SERVER_URL + GITHUB_REPOSITORY when publishing a release.
 */

export const DEFAULT_UPDATER_ENDPOINT =
  'https://github.ibm.com/AKedidi/BobWork/releases/latest/download/latest.json'

export function resolveUpdaterEndpoint({
  explicit = process.env.BOBWORK_UPDATER_ENDPOINT,
  serverUrl = process.env.GITHUB_SERVER_URL,
  repository = process.env.GITHUB_REPOSITORY,
} = {}) {
  const trimmed = explicit?.trim()
  if (trimmed) return trimmed

  const server = (serverUrl || 'https://github.ibm.com').replace(/\/$/, '')
  const repo = (repository || 'AKedidi/BobWork').replace(/^\/+|\/+$/g, '')
  return `${server}/${repo}/releases/latest/download/latest.json`
}

export function isBobWorkGhesUpdaterEndpoint(url) {
  try {
    const parsed = new URL(url)
    return (
      parsed.protocol === 'https:'
      && parsed.hostname === 'github.ibm.com'
      && /\/releases\/latest\/download\/latest\.json$/i.test(parsed.pathname)
    )
  } catch {
    return false
  }
}
