#!/usr/bin/env node
import { DEFAULT_CONFIG, DEFAULT_ICA_CONFIG, MobileBobClient } from '../src/mobileAgent/client.ts'
import { runMobileAgent } from '../src/mobileAgent/engine.ts'
import { newConversation } from '../src/mobileAgent/types.ts'

if (!process.env.BOB_API_KEY) {
  console.error('Make BOB_API_KEY available to this process before running the live model check.')
  process.exitCode = 2
} else {
  const defaults = process.env.BOB_PROVIDER === 'ica' ? DEFAULT_ICA_CONFIG : DEFAULT_CONFIG
  const config = {
    ...defaults, apiKey: process.env.BOB_API_KEY,
    gatewayUrl: process.env.BOB_GATEWAY_URL || defaults.gatewayUrl,
    model: process.env.BOB_MODEL || defaults.model,
    teamId: process.env.BOB_TEAM_ID || '', instanceId: process.env.BOB_INSTANCE_ID || '',
  }
  try {
    const result = await runMobileAgent({
      client: new MobileBobClient(config), conversation: newConversation('ask'),
      prompt: 'Call get_current_time once, then report the ISO timestamp it returned. You must use the tool.',
      signal: AbortSignal.timeout(150_000), onUpdate() {},
      environment: {
        workspace: { list: async () => [], read: async () => { throw new Error('not available') }, write: async () => { throw new Error('not available') } },
        approve: async () => false,
      },
    })
    const usedClock = result.messages.some(message => message.tool_calls?.some(call => call.function.name === 'get_current_time'))
    const ok = result.state === 'completed' && usedClock
    console.log(JSON.stringify({ ok, state: result.state, error: result.error, usedClock, usage: result.usage }, null, 2))
    if (!ok) process.exitCode = 1
  } catch {
    console.error('Live check could not start. Check the configuration; credentials have not been printed.')
    process.exitCode = 1
  }
}
