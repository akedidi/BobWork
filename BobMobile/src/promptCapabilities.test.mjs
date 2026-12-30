import assert from 'node:assert/strict'
import test from 'node:test'
import {
  parsePromptCapabilities,
  previousPromptCapabilityRange,
  PROMPT_CAPABILITY_COLORS,
  promptCapabilityAppearance,
} from './promptCapabilities.ts'

test('gives every prompt capability family its own text color', () => {
  const entries = Object.entries(PROMPT_CAPABILITY_COLORS)
  assert.deepEqual(entries.map(([kind]) => kind), [
    'plugin', 'skill', 'integration', 'agent', 'team',
    'workflow', 'api', 'mcp', 'db', 'audio',
  ])
  assert.equal(new Set(entries.map(([, color]) => color)).size, entries.length)
})

test('keeps every mention readable on its light and dark background', () => {
  const luminance = hex => {
    const channels = hex.slice(1).match(/../g).map(v => parseInt(v, 16) / 255).map(v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4)
    return channels[0] * .2126 + channels[1] * .7152 + channels[2] * .0722
  }
  for (const scheme of ['light', 'dark']) {
    const appearance = promptCapabilityAppearance(scheme), background = luminance(appearance.background)
    for (const [kind, color] of Object.entries(appearance.colors)) {
      const foreground = luminance(color)
      const contrast = (Math.max(foreground, background) + .05) / (Math.min(foreground, background) + .05)
      assert.ok(contrast >= 4.5, `${scheme} ${kind}: ${contrast}`)
    }
  }
})

test('keeps enriched capabilities at their authored positions', () => {
  const value = 'avant @plugin:data-analytics milieu @team:delivery après'
  assert.deepEqual(parsePromptCapabilities(value), [
    { type: 'text', value: 'avant ' },
    { type: 'capability', kind: 'plugin', id: 'data-analytics', token: '@plugin:data-analytics' },
    { type: 'text', value: ' milieu ' },
    { type: 'capability', kind: 'team', id: 'delivery', token: '@team:delivery' },
    { type: 'text', value: ' après' },
  ])
})

test('keeps ordinary copy after a separated capability as plain text', () => {
  assert.deepEqual(parsePromptCapabilities('@skill:research suite'), [
    { type: 'capability', kind: 'skill', id: 'research', token: '@skill:research' },
    { type: 'text', value: ' suite' },
  ])
})

test('finds a complete capability and its separator for backward deletion', () => {
  assert.deepEqual(previousPromptCapabilityRange('@skill:research ', 16), { start: 0, end: 16 })
  assert.deepEqual(previousPromptCapabilityRange('bonjour @plugin:review ', 23), { start: 7, end: 23 })
  assert.deepEqual(previousPromptCapabilityRange('@agent:reviewer texte', 16), { start: 0, end: 16 })
  assert.equal(previousPromptCapabilityRange('@skill:research texte', 22), null)
  assert.equal(previousPromptCapabilityRange('texte normal', 12), null)
})
