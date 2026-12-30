import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chatErrorRecovery } from './chatErgonomics.ts'
test('une authentification expirée ouvre le compte sans rejouer le message', () => {
  for (const code of ['authentication', 'invalid-config', 'profile-unavailable', 'gateway-blocked', 'quota']) assert.equal(chatErrorRecovery(code), 'account')
})
test('une erreur de stockage recharge les données sans lancer une inférence', () => assert.equal(chatErrorRecovery('storage'), 'storage'))
test('une erreur de modèle permet de changer le modèle avant un nouvel envoi', () => {
  for (const code of ['forbidden', 'invalid-request', 'context-limit']) assert.equal(chatErrorRecovery(code), 'model')
})
test('les erreurs transitoires proposent une relance explicite', () => {
  for (const code of ['network', 'timeout', 'rate-limit', 'invalid-response', 'output-limit']) assert.equal(chatErrorRecovery(code), 'retry')
})
test('une interruption ne propose pas de rejouer automatiquement des outils', () => {
  for (const code of ['cancelled', 'turn-limit', 'extension-unavailable']) assert.equal(chatErrorRecovery(code), 'none')
})
