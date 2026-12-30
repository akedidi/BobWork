import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { MOBILE_SLASH_COMMAND_NAMES, mobileSlashCommands, mobileInitPrompt, parseMobileSlashCommand } from './slashCommands.ts'
import { buildSlashAutocompleteItems, detectPromptAutocomplete } from '../promptAutocomplete.ts'

test('mobile covers the authoritative Desktop fallback catalog and localizes every action', () => {
  const desktop = readFileSync(new URL('../../../BobDesktop/apps/macos/src-tauri/src/services/bob_slash_commands.rs', import.meta.url), 'utf8')
  const fallback = desktop.split('pub fn fallback_slash_commands()')[1].split('.into_iter()')[0]
  const oldCommands = [...fallback.matchAll(/\(\s*"([a-z-]+)",/g)].map(m => m[1])
  assert.deepEqual(MOBILE_SLASH_COMMAND_NAMES.slice(0, oldCommands.length), oldCommands)
  assert.deepEqual(MOBILE_SLASH_COMMAND_NAMES.slice(oldCommands.length), ['review', 'undo', 'restore', 'login', 'logout', 'hooks', 'version'])
  for (const language of ['fr', 'en', 'es']) {
    const commands = mobileSlashCommands(language)
    assert.equal(commands.length, 25)
    assert.equal(new Set(commands.map(c => c.name)).size, 25)
    for (const c of commands) { assert.ok(c.description.length > 10); assert.equal(parseMobileSlashCommand(`/${c.name}`).valid, true) }
  }
})
test('suggestions preserve native names, support aliases and do not execute inline commands or paths', () => {
  const commands = mobileSlashCommands('fr')
  assert.equal(buildSlashAutocompleteItems(commands, 'comp')[0].insert, '/condense ')
  assert.equal(buildSlashAutocompleteItems(commands, 'quit')[0].insert, '/exit ')
  assert.equal(buildSlashAutocompleteItems(commands, 'manage-')[0].label, '/manage-secrets')
  assert.equal(detectPromptAutocomplete('@skill:concise /sta').trigger, '/')
  for (const text of ['bonjour /clear', '/Users/anis/code', 'https://bob.ibm.com/docs', '/tmp/file.md']) assert.equal(parseMobileSlashCommand(text), null)
  assert.equal(parseMobileSlashCommand('/clear extra').valid, false)
  assert.equal(parseMobileSlashCommand('/unknown').name, null)
  assert.equal(parseMobileSlashCommand('/COMPACT').name, 'condense')
})
test('mode arguments are constrained and init retains the user request and the mobile file boundary', () => {
  assert.equal(parseMobileSlashCommand('/mode PLAN').valid, true)
  assert.equal(parseMobileSlashCommand('/mode shell').valid, false)
  const init = parseMobileSlashCommand('/init Décris le projet')
  assert.equal(init.valid, true)
  assert.match(mobileInitPrompt(init.args), /AGENTS.md/)
  assert.match(mobileInitPrompt(init.args), /private workspace/)
  assert.match(mobileInitPrompt(init.args), /Décris le projet/)
})
