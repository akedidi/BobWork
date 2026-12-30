import type { SessionPolicy } from './session.ts'
export function sessionNetwork(fetcher: typeof fetch, policy: SessionPolicy, blocked: (reason: string) => void): typeof fetch {
  return async (input, init) => {
    const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url)
    if (url.protocol !== 'https:' || url.username || url.password || !policy.network || (policy.allowedDomains.length > 0 && !policy.allowedDomains.includes(url.hostname.toLowerCase()))) {
      blocked(!policy.network ? 'network-disabled' : 'domain-not-allowed'); throw new Error('project-network-policy')
    }
    return fetcher(input, { ...init, redirect: 'error' })
  }
}
