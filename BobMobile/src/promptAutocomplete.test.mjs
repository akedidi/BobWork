import assert from 'node:assert/strict'
import test from 'node:test'
import { applyPromptAutocomplete, buildPromptAutocompleteItems, detectPromptAutocomplete, normalizePromptSearch } from './promptAutocomplete.ts'

const catalog = {
  plugins: [{ id: 'builtin-ibm-qiskit', name: 'IBM Qiskit', enabled: true }],
  skills: [{ slug: 'bob-work-github', name: 'GitHub', enabled: true }],
  integrations: [{ id: 'outlook-mail', name: 'Outlook', connected: true }],
  mcpServers: [{ name: 'custom-tools', enabled: true }],
  dbConnections: [{ id: 'sales', name: 'sales', enabled: true }],
  capabilities: [
    { id: 'reviewer', name: 'Reviewer', kind: 'agent' },
    { id: 'delivery', name: 'Delivery', kind: 'team' },
    { id: 'release', name: 'Release', kind: 'workflow' },
  ],
}

test('detects and inserts slash commands', () => {
  const query = detectPromptAutocomplete('hello /co')
  assert.equal(query?.trigger, '/')
  const items = buildPromptAutocompleteItems('hello /co', catalog, [{ name: 'condense', description: 'Compact context', source: 'bob' }])
  assert.equal(items[0]?.label, '/condense')
  assert.equal(applyPromptAutocomplete('hello /co', query, items[0].insert), 'hello /condense ')
})

test('offers the same mention resource families as desktop', () => {
  const items = buildPromptAutocompleteItems('@', catalog, [])
  assert.deepEqual(items.map(item => item.kind), ['plugin', 'skill', 'integration', 'agent', 'team', 'workflow', 'mcp', 'db'])
  assert.equal(items[0]?.insert, '@plugin:builtin-ibm-qiskit ')
})

test('detects autocomplete at the active caret, including in the middle of text', () => {
  const value = 'avant @ski après'
  const caret = value.indexOf(' après')
  const query = detectPromptAutocomplete(value, caret)
  assert.equal(query?.query, 'ski')
  assert.equal(applyPromptAutocomplete(value, query, '@skill:bob-work-github '), 'avant @skill:bob-work-github  après')
})

test('keeps accented and decomposed mention queries active at the caret', () => {
  assert.equal(detectPromptAutocomplete('Compare @Synthèse')?.query, 'Synthèse')
  assert.equal(detectPromptAutocomplete('@révision')?.query, 'révision')
  assert.equal(detectPromptAutocomplete('@Synthe\u0300se')?.query, 'Synthe\u0300se')
  assert.equal(normalizePromptSearch('SYNTHE\u0300SE'), 'synthese')
  assert.equal(detectPromptAutocomplete('une adresse@example.com'), null)
})

test('finds a French skill whether the query contains its accents or not', () => {
  const french = { ...catalog, skills: [{ slug: 'summary', name: 'Synthèse professionnelle', enabled: true }] }
  assert.equal(buildPromptAutocompleteItems('@synthese', french, [])[0]?.insert, '@skill:summary ')
  assert.equal(buildPromptAutocompleteItems('@synthèse', french, [])[0]?.label, 'Synthèse professionnelle')
})
