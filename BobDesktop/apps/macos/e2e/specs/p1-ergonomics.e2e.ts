import { browser, expect, $ } from '@wdio/globals'
import { mkdir, writeFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { ensureHomeReady, sendHomePrompt, waitForHomeChatIdle } from '../helpers'
const output = resolve(process.env.BOB_WORK_UX_OUTPUT || 'e2e/results/p1')
async function resize(width: number, height: number) {
  await browser.setWindowSize(width, height)
  const physical = await browser.getWindowSize()
  const logical = await browser.execute(() => ({ width: innerWidth, height: innerHeight }))
  if (Math.abs(logical.width - width) > 20) await browser.setWindowSize(Math.ceil(physical.width * width / logical.width), Math.ceil(physical.height * height / logical.height))
}
async function capture(name: string) { await mkdir(output, { recursive: true }); await browser.saveScreenshot(resolve(output, `${name}.png`)) }
describe('Bob Work — P1 ergonomie de conversation', () => {
  before(async () => { await ensureHomeReady(); await sendHomePrompt('Bonjour ergonomie'); await waitForHomeChatIdle() })
  it('place le panneau à côté de la conversation sur un espace large', async () => {
    await resize(1600, 950)
    await $('.chat-workspace-nav').$('button=Activité').click()
    await $('.workspace-panel--chat').waitForDisplayed()
    const bounds = await browser.execute(() => {
      const reading = document.querySelector('.chat-reading-surface')!.getBoundingClientRect()
      const panel = document.querySelector('.workspace-panel--chat')!.getBoundingClientRect()
      return { readingWidth: reading.width, readingRight: reading.right, panelLeft: panel.left, panelRight: panel.right, windowWidth: innerWidth, content: document.documentElement.scrollWidth }
    })
    expect(bounds.readingWidth).toBeGreaterThanOrEqual(559)
    expect(bounds.readingRight).toBeLessThanOrEqual(bounds.panelLeft + 1)
    expect(bounds.panelRight).toBeLessThanOrEqual(bounds.windowWidth + 1)
    expect(bounds.content).toBeLessThanOrEqual(bounds.windowWidth + 1)
    await writeFile(resolve(output, 'desktop-wide-bounds.json'), JSON.stringify(bounds, null, 2)).catch(async () => { await mkdir(output, { recursive: true }); await writeFile(resolve(output, 'desktop-wide-bounds.json'), JSON.stringify(bounds, null, 2)) })
    await capture('desktop-conversation-et-activite')
  })
  it('conserve un aperçu après le retour à la conversation', async () => {
    await $('button[title="Nouvel onglet Web"]').click()
    await $('//div[@role="tab"][.//span[normalize-space()="Nouvel onglet"]]').waitForDisplayed()
    await $('.chat-workspace-nav').$('button=Conversation').click()
    await expect($('.chat-reading-surface')).toBeDisplayed()
    await expect($('.workspace-panel--chat')).not.toBeDisplayed()
    await $('.chat-workspace-nav').$('button*=Fichiers').click()
    await expect($('//div[@role="tab"][.//span[normalize-space()="Nouvel onglet"]]')).toBeDisplayed()
    await expect($('//div[@role="tab"][.//span[normalize-space()="Fichiers"]]')).toHaveAttribute('aria-selected', 'true')
  })
  it('remplace la surface centrale sur une fenêtre étroite et permet le retour au brouillon', async () => {
    await $('.chat-workspace-nav').$('button=Conversation').click()
    await $('.composer-rich-editor.composer-textarea').setValue('Brouillon ergonomie conservé')
    await resize(1000, 740)
    await $('.chat-workspace-nav').$('button=Activité').click()
    const bounds = await browser.execute(() => ({ root: document.querySelector('.chat-workspace')!.getBoundingClientRect().toJSON(), panel: document.querySelector('.workspace-panel--chat')!.getBoundingClientRect().toJSON(), reading: getComputedStyle(document.querySelector('.chat-reading-surface')!).display, windowWidth: innerWidth, content: document.documentElement.scrollWidth }))
    expect(bounds.reading).toBe('none')
    expect(bounds.panel.width).toBeGreaterThanOrEqual(bounds.root.width - 2)
    expect(bounds.content).toBeLessThanOrEqual(bounds.windowWidth + 1)
    await capture('desktop-activite-fenetre-etroite')
    await $('.chat-workspace-nav').$('button=Conversation').click()
    await expect($('.composer-rich-editor.composer-textarea')).toHaveText('Brouillon ergonomie conservé')
    await capture('desktop-retour-conversation')
  })
})
