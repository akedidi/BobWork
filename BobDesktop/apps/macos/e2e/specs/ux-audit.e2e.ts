import { browser, expect, $ } from '@wdio/globals'
import { mkdir, writeFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { clickNewProject, clickSidebar, ensureHomeReady, expectNoLoadErrorBanner, invokeTauri, labelled, openSettingsTab, seedInstructionPlugin, waitForVisible } from '../helpers'

const output = resolve(process.env.BOB_WORK_UX_OUTPUT || 'e2e/results/ux')
async function capture(name: string) {
  await mkdir(output, { recursive: true })
  await browser.saveScreenshot(resolve(output, name + '.png'))
  await writeFile(resolve(output, name + '.json'), JSON.stringify(await browser.execute(() => ({ width: innerWidth, height: innerHeight, dpr: devicePixelRatio, body: document.body.getBoundingClientRect().toJSON(), bodyZoom: getComputedStyle(document.body).zoom })), null, 2))
}
async function expectWindowFits() {
  const bounds = await browser.execute(() => ({ width: window.innerWidth, content: document.documentElement.scrollWidth }))
  expect(bounds.content).toBeLessThanOrEqual(bounds.width + 1)
}

describe('Bob Work — parcours et ergonomie générale', () => {
  before(async () => {
    try { await ensureHomeReady(); await browser.setWindowSize(2200, 1600) }
    catch (error) {
      await capture('19-desktop-startup-blocker')
      await writeFile(resolve(output, 'startup-blocker.txt'), await browser.execute(() => document.body.innerText))
      throw error
    }
  })
  afterEach(async function () {
    if (this.currentTest?.state === 'failed') {
      await capture('29-desktop-interaction-blocker')
      await writeFile(resolve(output, 'interaction-blocker.json'), JSON.stringify(await browser.execute(() => ({ url: location.href, width: innerWidth, height: innerHeight, focused: document.activeElement?.outerHTML, navigation: Array.from(document.querySelectorAll('.sidebar-nav .sidebar-item')).map(node => ({ text: node.textContent, current: node.getAttribute('aria-current'), rect: node.getBoundingClientRect().toJSON() })) })), null, 2))
    }
  })

  it('keeps the home and primary navigation usable', async () => {
    await clickSidebar('Nouveau chat')
    await expect($('[aria-label="Envoyer le prompt"]')).toBeDisplayed()
    await expectWindowFits()
    await capture('20-desktop-home-compact')
    const skills = $('button.sidebar-item=Skills')
    await skills.waitForClickable()
    await skills.click()
    await browser.waitUntil(async () => (await $('button.sidebar-item[aria-current="page"]').getText()).trim() === 'Skills', { timeout: 10_000 })
    await expect($('button=+ Nouveau skill')).toBeDisplayed()
    await expectNoLoadErrorBanner()
    await capture('21-desktop-skills')
  })

  it('opens every primary workspace without a load error or page overflow', async () => {
    for (const [index, label] of ['Planifié', 'Tâches', 'Artefacts', 'Plugins', 'Intégrations et MCP'].entries()) {
      await clickSidebar(label)
      await browser.waitUntil(async () => (await $('button.sidebar-item[aria-current="page"]').getText()).trim() === label, { timeout: 10_000 })
      await expectNoLoadErrorBanner()
      await expectWindowFits()
      await capture(`${22 + index}-desktop-${['schedules', 'tasks', 'artifacts', 'plugins', 'integrations'][index]}`)
    }
  })

  it('presents Bob status and permissions in dedicated readable settings', async () => {
    await openSettingsTab('IBM Bob Shell')
    await expect($('h1=IBM Bob Shell')).toBeDisplayed()
    await expectNoLoadErrorBanner()
    await expectWindowFits()
    await capture('27-desktop-bob-settings')
    await openSettingsTab('Accès & permissions')
    await expect($('strong=Contrôle de l’ordinateur')).toBeDisplayed()
    await expectNoLoadErrorBanner()
    await expectWindowFits()
    await capture('28-desktop-permissions')
  })

  it('keeps persistent controls inside the minimum desktop viewport', async () => {
    await clickSidebar('Nouveau chat')
    await browser.setWindowSize(1000, 740)
    const nativeSize = await browser.getWindowSize()
    const logicalSize = await browser.execute(() => ({ width: innerWidth, height: innerHeight }))
    if (logicalSize.width < 1000 || logicalSize.height < 700) {
      await browser.setWindowSize(Math.ceil(nativeSize.width * 1000 / logicalSize.width), Math.ceil(nativeSize.height * 740 / logicalSize.height))
    }
    const viewport = await browser.execute(() => ({ width: innerWidth, height: innerHeight }))
    expect(viewport.width).toBeGreaterThanOrEqual(990)
    expect(viewport.height).toBeGreaterThanOrEqual(700)
    await expectWindowFits()
    await expect($('[aria-label="Envoyer le prompt"]')).toBeDisplayed()
    await capture('30-desktop-minimum-window')
    // Restore the normal test window before testing project forms.
    await browser.setWindowSize(2200, 1600)
  })

  it('creates a project and persists its instructions', async () => {
    await clickNewProject()
    await labelled('Nom').setValue('Projet recette ergonomie')
    await labelled('Description', 'textarea').setValue('Projet local de validation.')
    await labelled('Instructions personnalisées', 'textarea').setValue('Toujours expliquer les changements proposés.')
    await $('button=Enregistrer le projet').click()
    await waitForVisible('h1=Projet recette ergonomie', 30_000)
    await expect($('p=Projet local de validation.')).toBeDisplayed()
    await expect($('p=Toujours expliquer les changements proposés.')).toBeDisplayed()
    await capture('31-desktop-project')
    await clickSidebar('Nouveau chat')
    const projects = await invokeTauri<Array<{ name: string; customInstructions: string }>>('get_projects')
    expect(projects.some(project => project.name === 'Projet recette ergonomie' && project.customInstructions === 'Toujours expliquer les changements proposés.')).toBe(true)
  })

  it('sends a conversation and presents an explicit command permission when required', async () => {
    await clickSidebar('Nouveau chat')
    await $('.composer-rich-editor').setValue('RECETTE_UX_E2E Vérifie le parcours de conversation.')
    await $('[aria-label="Envoyer le prompt"]').click()
    let captured = false
    await browser.waitUntil(async () => {
      const allow = $('.approval-overlay button.approval-btn-allow')
      if (await allow.isDisplayed().catch(() => false)) {
        if (!captured) { await capture('32-desktop-command-permission'); captured = true }
        await allow.click()
      }
      return $('p*=Réponse Bob E2E terminée.').isDisplayed().catch(() => false)
    }, { timeout: 30_000, interval: 200, timeoutMsg: 'La réponse Bob ne s’est pas terminée.' })
    await expect($('[data-testid="chat-message-user"]*=RECETTE_UX_E2E')).toBeDisplayed()
    await capture('33-desktop-conversation')
  })

  it('keeps an edited plugin description in the library and backend', async () => {
    await seedInstructionPlugin('Plugin recette ergonomie', 'Description avant modification.', 'Relire les changements et expliquer les risques.')
    await clickSidebar('Plugins')
    const row = $('//*[contains(concat(" ", normalize-space(@class), " "), " skill-list-row ")][contains(., "Plugin recette ergonomie")]')
    await row.$('button.skill-row-main').click()
    const detail = $('aside[aria-label="Détails du plugin Plugin recette ergonomie"]')
    await detail.$('button=Modifier').click()
    await labelled('Description').setValue('Description conservée après modification.')
    await $('button=Enregistrer').click()
    await expect(detail.$('p=Description conservée après modification.')).toBeDisplayed()
    const plugins = await invokeTauri<Array<{ name: string; description: string }>>('get_plugins')
    expect(plugins.find(plugin => plugin.name === 'Plugin recette ergonomie')?.description).toBe('Description conservée après modification.')
    await capture('34-desktop-plugin-edited')
  })
})
