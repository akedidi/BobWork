import test from 'node:test'
import assert from 'node:assert/strict'
import { runMobileAgent, recoverConversation } from './engine.ts'
import { newConversation } from './types.ts'
import { MobileAgentError } from './client.ts'
import { MobileHistory } from './history.ts'
const environment={workspace:{list:async()=>[],read:async()=>'',write:async()=>{}},approve:async()=>false}
test('a hard-close checkpoint retains streamed answer once, without claiming completion',async()=>{
 const slots=new Map(),files={read:async k=>slots.get(k)??null,write:async(k,v)=>slots.set(k,v)},history=new MobileHistory(files)
 await history.load();let saved;const controller=new AbortController()
 const client={complete:async(_m,_t,signal,onText)=>{onText('Texte déjà reçu P5');await new Promise(resolve=>setTimeout(resolve,20));saved=JSON.parse([...slots.values()].at(-1)).conversations[0];controller.abort('background');throw new MobileAgentError('cancelled')}}
 const result=await runMobileAgent({client,environment,conversation:newConversation(),prompt:'Long work',signal:controller.signal,onUpdate(){},checkpoint:async c=>history.save([c])})
 assert.equal(saved.state,'running');assert.equal(saved.streamDraft.content,'Texte déjà reçu P5')
 const restarted=recoverConversation(saved);assert.equal(restarted.state,'interrupted');assert.equal(restarted.result.status,'interrupted');assert.equal(restarted.interruptionReason,'restart');assert.equal(restarted.messages.at(-1).content,'Texte déjà reçu P5');assert.equal(recoverConversation(restarted).messages.length,restarted.messages.length)
 assert.equal(result.interruptionReason,'background');assert.equal(result.streamDraft,undefined);assert.equal(restarted.usage.reported,false)
})
test('a delayed stream checkpoint cannot overwrite the final durable answer',async()=>{
 let last;const client={complete:async(_m,_t,_s,onText)=>{onText('Partial');return{message:{role:'assistant',content:'Complete'},usage:{promptTokens:1,completionTokens:1},finishReason:'stop'}}}
 await runMobileAgent({client,environment,conversation:newConversation(),prompt:'Task',signal:new AbortController().signal,onUpdate(){},checkpoint:async c=>{if(c.streamDraft)await new Promise(r=>setTimeout(r,25));last=c}})
 assert.equal(last.state,'completed');assert.equal(last.streamDraft,undefined);assert.equal(last.messages.at(-1).content,'Complete')
})
test('a failed streamed checkpoint blocks further tool effects',async()=>{
 let effects=0
 const client={complete:async(_m,_t,_s,onText)=>{onText('Preparing');return{message:{role:'assistant',content:null,tool_calls:[{id:'w',type:'function',function:{name:'write_file',arguments:'{"path":"a.txt","content":"x"}'}}]},usage:{promptTokens:1,completionTokens:1},finishReason:'tool_calls'}}}
 const result=await runMobileAgent({client,environment:{...environment,approve:async()=>{effects++;return true}},conversation:newConversation(),prompt:'Task',signal:new AbortController().signal,onUpdate(){},checkpoint:async c=>{if(c.streamDraft)throw Error('disk full')}})
 assert.equal(result.error,'storage');assert.equal(effects,0)
})
