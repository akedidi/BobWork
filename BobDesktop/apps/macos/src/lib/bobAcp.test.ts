import { describe, expect, it } from 'vitest'
import { acpCommandsFromPayload } from './bobAcp'

describe('ACP command catalog', () => {
  it('uses the session catalog without assuming terminal review or rollback support', () => {
    expect(acpCommandsFromPayload({ availableCommands: [{ name: 'compact', description: 'Compact' }] }))
      .toEqual([{ name: 'compact', description: 'Compact', source: 'acp' }])
    expect(acpCommandsFromPayload({ availableCommands: [] })).toEqual([])
    expect(acpCommandsFromPayload(undefined)).toBeNull()
  })
  it('accepts an advertised review skill and removes duplicates and malformed entries', () => {
    expect(acpCommandsFromPayload({ availableCommands: [null, { name: '' }, { name: 'bad command' }, { name: '/review' }, { name: 'review' }] }))
      .toEqual([{ name: 'review', description: '', source: 'acp' }])
  })
})
