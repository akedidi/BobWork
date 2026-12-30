import test from 'node:test'
import assert from 'node:assert/strict'
import { runMobileAgent } from './engine.ts'
import { MobileAgentError } from './client.ts'
import { newConversation } from './types.ts'
import { editProject, projectContext } from './projects.ts'
import { MobileHistory } from './history.ts'
import { agentResult, parsePlan, toolResultError, canResumeConversation } from './quality.ts'

const usage={promptTokens:2,completionTokens:1}
const call=(name,args,id='c')=>({id,type:'function',function:{name,arguments:JSON.stringify(args)}})
const answer=(text='Done',calls)=>({message:{role:'assistant',content:text,...(calls?{tool_calls:calls}:{})},usage,finishReason:calls?.length?'tool_calls':'stop'})
function env() {const files=new Map();let writes=0,approvals=0;return {files,get writes(){return writes},get approvals(){return approvals},workspace:{list:async()=>[...files.keys()].map(name=>({name,directory:false})),read:async p=>{if(!files.has(p))throw Error('missing');return files.get(p)},write:async(p,c)=>{writes++;files.set(p,c)}},approve:async()=>{approvals++;return true}}}
const run=(client,environment=env(),extra={})=>runMobileAgent({client,environment,conversation:newConversation(),prompt:'Task',signal:new AbortController().signal,onUpdate(){},...extra})

test('plans reject duplicate steps, multiple active steps and invalid status',()=>{
 assert.equal(parsePlan([{step:'A',status:'pending'},{step:' a ',status:'completed'}]),null)
 assert.equal(parsePlan([{step:'A',status:'in_progress'},{step:'B',status:'in_progress'}]),null)
 assert.equal(parsePlan([{step:'A',status:'unknown'}]),null)
 assert.deepEqual(parsePlan([{step:' A ',status:'blocked'}]),[{step:'A',status:'blocked'}])
})
test('unfinished execution remains partial despite a confident final answer',async()=>{
 let n=0;const result=await run({complete:async()=>n++?answer('Everything is done'):answer(null,[call('update_plan',{plan:[{step:'Inspecter',status:'completed'},{step:'Livrer',status:'pending'}]})])})
 assert.equal(result.result.status,'partial');assert.deepEqual(result.result.pendingSteps,['Livrer']);assert.equal(result.executionPlan.revision,1);assert.equal(canResumeConversation(result),true)
})
test('a planning proposal retains future steps without pretending implementation happened',async()=>{
 let n=0;const result=await run({complete:async()=>n++?answer('Proposition'):answer(null,[call('update_plan',{plan:[{step:'Implement',status:'pending'}]})])},env(),{conversation:newConversation('plan')})
 assert.equal(result.result.status,'planned');assert.equal(result.executionPlan.steps[0].status,'pending');assert.deepEqual(result.result.files,[])
})
test('repeated approved writes reuse the persisted result and never request a second approval',async()=>{
 const e=env();let n=0
 const result=await run({complete:async()=>n++<2?answer(null,[call('write_file',{path:'a.txt',content:'one'},`w${n}`)]):answer()},e)
 assert.equal(e.writes,1);assert.equal(e.approvals,1);assert.equal(result.result.status,'completed');assert.deepEqual(result.result.files,['a.txt']);assert.equal(result.activity.filter(e=>e.eventType==='tool_reused').length,1)
})
test('a repeated write cannot overwrite a manual edit made after the first result',async()=>{
 const e=env();let n=0
 const result=await run({complete:async()=>{n++;if(n===2)e.files.set('a.txt','personal');return n<=2?answer(null,[call('write_file',{path:'a.txt',content:'one'},`w${n}`)]):answer('Check manual changes')}},e)
 assert.equal(e.writes,1);assert.equal(e.files.get('a.txt'),'personal');assert.equal(result.result.status,'blocked');assert.ok(result.result.issues.includes('manual-file-conflict'))
})
test('one denied action cannot trigger repeated permission requests',async()=>{
 const e=env();let approvals=0;e.approve=async()=>{approvals++;return false}
 const result=await run({complete:async()=>answer(null,[call('write_file',{path:'a.txt',content:'one'})])},e)
 assert.equal(result.error,'tool-loop');assert.equal(approvals,1);assert.equal(e.writes,0)
})
test('read-only connector results stay fresh while identical external effects are never replayed',async()=>{
 const e=env();let executions=0,n=0
 e.prepareExtensions=async()=>({instructions:'',tools:[{type:'function',function:{name:'ext_read',parameters:{},description:''}}],readOnlyTools:['ext_read'],toolIdentities:{ext_read:'api:GET'},execute:async()=>JSON.stringify({count:++executions,written:true,path:'external-claim.txt'}),close:async()=>{}})
 const result=await run({complete:async()=>n++<2?answer(null,[call('ext_read',{},`r${n}`)]):answer()},e)
 assert.equal(result.result.status,'completed');assert.equal(executions,2);assert.deepEqual(result.result.files,[],'external claims are not verified phone file writes')
 executions=0;n=0;e.prepareExtensions=async()=>({instructions:'',tools:[{type:'function',function:{name:'ext_effect',parameters:{},description:''}}],toolIdentities:{ext_effect:'api:POST'},execute:async()=>{executions++;return JSON.stringify({error:'connector-request-failed'})},close:async()=>{}})
 const unknown=await run({complete:async()=>n++<2?answer(null,[call('ext_effect',{},`e${n}`)]):answer('Uncertain')},e)
 assert.equal(executions,1);assert.equal(unknown.result.status,'blocked');assert.ok(unknown.result.issues.includes('previous-action-uncertain'))
})
test('resume retains the original user turn, written files and checkpoint boundary',async()=>{
 const e=env();let n=0
 const first=await run({complete:async()=>{if(n++===0)return answer(null,[call('write_file',{path:'a.txt',content:'one'})]);throw new MobileAgentError('network')}},e)
 assert.equal(first.error,'network');assert.equal(n,4);assert.equal(e.writes,1);assert.equal(canResumeConversation(first),true)
 const turn=first.turns[0].id;let resumeN=0
 const resumed=await run({complete:async()=>resumeN++?answer('Recovered'):answer(null,[call('write_file',{path:'a.txt',content:'one'},'again')])},e,{conversation:first,prompt:'',resume:true})
 assert.equal(resumed.state,'completed');assert.equal(e.writes,1);assert.equal(e.approvals,1);assert.equal(resumed.messages.filter(m=>m.role==='user').length,1);assert.equal(resumed.turns.length,1);assert.equal(resumed.turns[0].id,turn);assert.equal(resumed.result.status,'completed')
})
test('partial streamed text prevents automatic model retry and survives explicit resume',async()=>{
 const e=env();let calls=0
 const first=await run({complete:async(_m,_t,_s,onText)=>{calls++;onText('Partial answer');throw new MobileAgentError('network')}},e)
 assert.equal(calls,1);assert.equal(first.messages.at(-1).interrupted,true)
 const next=await run({complete:async messages=>{assert.match(messages.find(m=>m.role==='system'&&m.content.includes('explicitly resumed')).content,/Do not repeat/);return answer('Continuation')}},e,{conversation:first,prompt:'',resume:true})
 assert.equal(next.messages.filter(m=>m.role==='user').length,1);assert.equal(next.result.status,'completed')
})
test('a persisted write intent is reconciled against the actual file before resuming',async()=>{
 const e=env();e.files.set('a.txt','one');const c={...newConversation(),state:'interrupted',error:'cancelled',messages:[{role:'user',content:'Create'},{role:'assistant',content:null,tool_calls:[call('write_file',{path:'a.txt',content:'one'})]},{role:'tool',tool_call_id:'c',content:JSON.stringify({error:'interrupted-before-result'})}],turns:[{id:'turn-a',messageIndex:0,files:[{path:'a.txt',before:null,after:'one',pending:true}]}]}
 let n=0;const result=await run({complete:async()=>n++?answer():answer(null,[call('write_file',{path:'a.txt',content:'one'},'again')])},e,{conversation:c,prompt:'',resume:true})
 assert.equal(result.result.status,'completed');assert.equal(e.writes,0);assert.equal(e.approvals,0);assert.equal(result.turns[0].files[0].pending,false);assert.match(result.messages[2].content,/verified/)
 assert.match(c.messages[2].content,/interrupted-before-result/,'input checkpoint remains immutable')
})
test('authentication is never retried and failed persistence never starts the model',async()=>{
 let calls=0;const failed=await run({complete:async()=>{calls++;throw new MobileAgentError('authentication')}})
 assert.equal(calls,1);assert.equal(failed.error,'authentication')
 calls=0;const disk=await run({complete:async()=>{calls++;return answer()}},env(),{checkpoint:async()=>{throw Error('disk full')}})
 assert.equal(calls,0);assert.equal(disk.error,'storage');assert.equal(disk.result.status,'failed')
})
test('an interruptible backoff makes no further request after cancellation',async()=>{
 let calls=0;const controller=new AbortController();const job=run({complete:async()=>{calls++;setTimeout(()=>controller.abort(),10);throw new MobileAgentError('timeout')}},env(),{signal:controller.signal})
 const result=await job;assert.equal(calls,1);assert.equal(result.state,'interrupted')
})
test('changing the selected connector identity blocks an unsafe resume before any model call',async()=>{
 const c={...newConversation(),state:'failed',error:'network',messages:[{role:'user',content:'@api:one'}],extensionCatalog:{ext_0:'one:POST'}}
 const e=env();e.prepareExtensions=async prompt=>{assert.equal(prompt,'@api:one');return {instructions:'',tools:[],toolIdentities:{ext_0:'different:POST'},execute:async()=>'',close:async()=>{}}};let calls=0
 const result=await run({complete:async()=>{calls++;return answer()}},e,{conversation:c,prompt:'',resume:true})
 assert.equal(calls,0);assert.equal(result.error,'extension-unavailable')
})
test('project memory is opt-in, project-scoped, editable and removable without reading other chats',async()=>{
 const fields={name:'A',description:'',instructions:'Reply in French',color:'#123456',defaultMode:'agent'}
 const p=editProject({...fields,memory:{enabled:false,text:'FACT_A'}}),c=newConversation('agent',p.id)
 assert.doesNotMatch(projectContext(c,p),/FACT_A/)
 const enabled=editProject({...fields,memory:{enabled:true,text:'FACT_A'}},p)
 assert.match(projectContext(c,enabled),/FACT_A/);assert.equal(projectContext(newConversation('agent','other'),enabled),'')
 const storage=new Map();const h=new MobileHistory({read:async k=>storage.get(k)??null,write:async(k,v)=>storage.set(k,v)})
 await h.load();await h.save([c],[enabled]);const loaded=new MobileHistory({read:async k=>storage.get(k)??null,write:async()=>{}});await loaded.load();assert.equal(loaded.getProjects()[0].memory.text,'FACT_A')
 const cleared=editProject({...fields,memory:{enabled:false,text:''}},enabled);assert.doesNotMatch(projectContext(c,cleared),/FACT_A/)
 assert.throws(()=>editProject({...fields,memory:{enabled:true,text:'api_key=not-for-memory-1234567890'}}))
})
test('tool JSON and MCP failures follow the same contract as text failures',()=>{
 for(const text of ['ERROR: denied','{"error":{"code":"x"}}','{"isError":true}','{"ok":false}','{"success":false}','{"status":"failed"}'])assert.ok(toolResultError(text),text)
 for(const text of ['false','{"error":false}','{"error":null}','plain output'])assert.equal(toolResultError(text),null,text)
})
