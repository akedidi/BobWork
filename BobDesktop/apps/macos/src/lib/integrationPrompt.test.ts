import { describe, expect, it } from 'vitest'
import { isIntegrationCommand, parseIntegrationPrompt } from './integrationPrompt'

describe('integration prompt handoff', () => {
  it('préremplit une API HTTPS sans faire passer la clé dans le prompt', () => {
    expect(parseIntegrationPrompt('Connecte une API weather https://api.example.com/v1')).toEqual({
      tab: 'apis', apiKeyPreset: { name: 'weather', url: 'https://api.example.com/v1', authMode: 'bearer' },
    })
  })
  it('préremplit une base SQLite pour révision dans le menu', () => {
    expect(parseIntegrationPrompt('Ajoute une DB sales sqlite /tmp/sales.sqlite')).toEqual({
      tab: 'db', dbPreset: { name: 'sales', engine: 'sqlite', filePath: '/tmp/sales.sqlite' },
    })
  })
  it('ne transmet pas de secrets, paramètres URL, HTTP distant, chemin relatif ou conversation ordinaire', () => {
    for (const prompt of [
      'Connecte API weather https://api.example.com?key=SECRET',
      'Connecte API weather http://api.example.com',
      'Connecte API weather https://user:secret@api.example.com',
      'Connecte DB sales sqlite ./sales.sqlite',
      'Connecte DB sales sqlite /tmp/../secrets.db',
      'Comment connecter une API ?',
      'Connecte API weather https://api.example.com token=SECRET',
    ]) expect(parseIntegrationPrompt(prompt)).toBeNull()
    expect(isIntegrationCommand('Connecte API weather https://api.example.com token=SECRET')).toBe(true)
  })
})
