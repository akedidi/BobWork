/** Navigation only. Never accept credentials, files, or prompts from a URL. */
export function isMobileAgentLink(value: string | null): boolean {
  if (!value) return false
  try {
    const url = new URL(value)
    return url.protocol === 'bobmobile:' && url.hostname === 'mobile'
      && !url.username && !url.password && !url.search && !url.hash && ['', '/'].includes(url.pathname)
  } catch { return false }
}
