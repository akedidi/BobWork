import { describe, expect, it } from 'vitest'
import { parseReleaseAgentSupport } from './releaseAgentSupport'

describe('parseReleaseAgentSupport', () => {
  it('enables every source by default and for all', () => {
    expect(parseReleaseAgentSupport(undefined)).toEqual(['bob', 'ica', 'ollama', 'custom'])
    expect(parseReleaseAgentSupport('all')).toEqual(['bob', 'ica', 'ollama', 'custom'])
  })

  it('accepts an explicit source enumeration in stable UI order', () => {
    expect(parseReleaseAgentSupport('custom, bob')).toEqual(['bob', 'custom'])
    expect(parseReleaseAgentSupport('ollama')).toEqual(['ollama'])
  })
})
