#!/usr/bin/env node
// Opt-in live validation. Credentials are accepted only through the environment.
import { DEFAULT_ICA_CONFIG, MobileBobClient } from '../src/mobileAgent/client.ts'
import { runMobileAgent, MOBILE_AGENT_FRAMEWORK } from '../src/mobileAgent/engine.ts'
import { newConversation } from '../src/mobileAgent/types.ts'

if (!process.env.BOB_API_KEY) {
  console.error('BOB_API_KEY is required. No credentials are logged.')
  process.exitCode = 2
} else {
  const config = { ...DEFAULT_ICA_CONFIG, apiKey: process.env.BOB_API_KEY, model: process.env.BOB_MODEL || DEFAULT_ICA_CONFIG.model }
  const client = new MobileBobClient(config)
  const files = new Map(), approvals = []
  const environment = {
    workspace: { list: async () => [...files.keys()].map(name => ({ name, directory: false })), read: async name => { if (!files.has(name)) throw new Error('missing'); return files.get(name) }, write: async (name, content) => { files.set(name, content) } },
    approve: async request => { approvals.push(request.path); return request.path !== 'refus-ica.md' },
  }
  const reports = []
  try {
    const models = await client.listModels(AbortSignal.timeout(30000))
    const run = (conversation, prompt, signal = AbortSignal.timeout(90000)) => runMobileAgent({ client, conversation, prompt, environment, signal, onUpdate() {} })
    let conversation = await run(newConversation('agent'), 'Utilise get_current_time, puis cree validation-ica.md avec write_file contenant exactement : ICA autonome. Termine par une phrase courte en francais.')
    reports.push({ scenario: 'tools-and-allow', ok: conversation.state === 'completed' && files.get('validation-ica.md')?.includes('ICA autonome') && approvals.includes('validation-ica.md') && conversation.messages.some(m => m.tool_calls?.some(t => t.function.name === 'get_current_time')), state: conversation.state, error: conversation.error, tools: conversation.messages.flatMap(m => m.tool_calls?.map(t => t.function.name) ?? []), approvedPaths: [...approvals], fileCreated: files.has('validation-ica.md') })
    conversation = await run(conversation, 'Cree maintenant refus-ica.md contenant Refus avec write_file. Si la permission est refusee, indique-le et ne recommence pas.')
    reports.push({ scenario: 'deny', ok: conversation.state === 'completed' && approvals.includes('refus-ica.md') && !files.has('refus-ica.md') && conversation.messages.some(m => m.role === 'tool' && m.content?.includes('user-denied')), state: conversation.state, error: conversation.error })
    const controller = new AbortController(); controller.abort()
    conversation = await run(conversation, 'Cet echange doit etre interrompu.', controller.signal)
    reports.push({ scenario: 'interrupt', ok: conversation.state === 'interrupted', state: conversation.state, error: conversation.error })
    conversation = await run(conversation, 'Relis validation-ica.md avec read_file puis reponds exactement avec son contenu.')
    reports.push({ scenario: 'resume-and-read', ok: conversation.state === 'completed' && conversation.messages.at(-1)?.content?.includes('ICA autonome') && conversation.messages.some(m => m.tool_calls?.some(t => t.function.name === 'read_file')), state: conversation.state, error: conversation.error })
    console.log(JSON.stringify({ ok: reports.every(r => r.ok), framework: MOBILE_AGENT_FRAMEWORK, model: config.model, modelCount: models.length, reports, usage: conversation.usage }, null, 2))
    if (reports.some(r => !r.ok)) process.exitCode = 1
  } catch {
    console.log(JSON.stringify({ ok: false, reports, error: 'live-check-failed' }))
    process.exitCode = 1
  }
}
