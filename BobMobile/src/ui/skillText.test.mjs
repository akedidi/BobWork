import assert from 'node:assert/strict'
import test from 'node:test'
import { pasteSkillText } from './skillText.ts'

test('pastes plain text or Markdown at the cursor and replaces only the selected text', () => {
  const markdown = '---\nname: original-name\n---\n# Résumé 📝\n\nConserve les liens : https://example.com/guide\n'
  assert.deepEqual(pasteSkillText('', markdown, { start: 0, end: 0 }), { text: markdown, selection: { start: markdown.length, end: markdown.length } })
  assert.equal(pasteSkillText('Avant après', 'au milieu ', { start: 6, end: 6 }).text, 'Avant au milieu après')
  assert.equal(pasteSkillText('📝 ancien texte', 'nouveau', { start: 3, end: 9 }).text, '📝 nouveau texte')
})

test('rejects oversized pasted instructions without truncation and clamps stale selections', () => {
  assert.equal(pasteSkillText('abc', 'x', { start: 90, end: 99 }).text, 'abcx')
  assert.equal(pasteSkillText('abc', 'x', { start: -1, end: -1 }).text, 'xabc')
  assert.equal(pasteSkillText('a'.repeat(24000), 'b', { start: 0, end: 1 }).text.length, 24000)
  assert.throws(() => pasteSkillText('a'.repeat(24000), 'b', { start: 24000, end: 24000 }), /skill-too-long/)
})
