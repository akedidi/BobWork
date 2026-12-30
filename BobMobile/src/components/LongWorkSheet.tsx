import React, { useContext, useEffect, useRef, useState } from 'react'
import { ActivityIndicator, Alert, AppState, Keyboard, Pressable, ScrollView, Text, TextInput, View } from 'react-native'
import { AppModal } from './AppModal'
import { AppContext } from '../context/AppContext'
import { delegatedWork } from '../remote/device'
import { workCopy } from '../remote/workCopy'
import type { WorkReceipt } from '../remote/work'
import type { AgentMode } from '../mobileAgent/types'
import type { Language } from '../i18n'
import { useTheme } from '../theme'

export function LongWorkSheet({ language, initialPrompt='', initialMode='agent', onClose, onConnect, onRemote }: { language:Language; initialPrompt?:string; initialMode?:AgentMode; onClose:()=>void; onConnect:()=>void; onRemote:()=>void }) {
 const remote=useContext(AppContext), {colors,commonStyles}=useTheme(), copy=workCopy(language)
 const [items,setItems]=useState<WorkReceipt[]>([]), [destination,setDestination]=useState(remote?.activeDesktopId ?? remote?.desktops[0]?.id ?? '')
 const [prompt,setPrompt]=useState(initialPrompt),[mode,setMode]=useState<AgentMode>(initialMode)
 const [busy,setBusy]=useState(false),[error,setError]=useState(false),[ready,setReady]=useState(false)
 const alive=useRef(true),lock=useRef(false),refreshing=useRef(false)
 const sync=async()=>{
  if(refreshing.current)return;refreshing.current=true
  try {const saved=await delegatedWork.list();if(alive.current){setItems(saved);setReady(true)}
   for(const r of saved) { if(!alive.current||AppState.currentState==='background')break; if(r.delivery!=='pending' && (!r.snapshot || !['completed','failed','interrupted','cancelled','expired'].includes(r.snapshot.state))) await delegatedWork.refresh(r.id) }
   if(alive.current){setItems(await delegatedWork.list());setError(false)}
  }catch{if(alive.current)setError(true)}finally{refreshing.current=false}
 }
 useEffect(()=>{alive.current=true;void sync();const timer=setInterval(()=>{if(AppState.currentState==='active')void sync()},5000);const sub=AppState.addEventListener('change',s=>{if(s==='active')void sync()});return()=>{alive.current=false;clearInterval(timer);sub.remove()}},[])
 const action=async(work:()=>Promise<unknown>)=>{if(lock.current)return;lock.current=true;setBusy(true);setError(false);try{await work();if(alive.current)setItems(await delegatedWork.list())}catch{if(alive.current)setError(true)}finally{lock.current=false;if(alive.current)setBusy(false)}}
 const submit=()=>void action(async()=>{const desktop=remote?.desktops.find(p=>p.id===destination);if(!desktop)throw Error('desktop-missing');const r=await delegatedWork.enqueue({desktopId:desktop.id,desktopName:desktop.name,prompt,mode});setPrompt('');await delegatedWork.submit(r.id)})
 const button=(label:string,fn:()=>void,testID?:string,disabled=false)=><Pressable testID={testID} accessibilityRole="button" disabled={busy||disabled} onPress={fn} style={{minHeight:44,justifyContent:'center',paddingHorizontal:12,paddingVertical:10,borderRadius:12,borderWidth:1,borderColor:colors.border,opacity:(busy||disabled)?0.5:1}}><Text style={{color:colors.accent,fontWeight:'600'}}>{label}</Text></Pressable>
 const issue=(r:WorkReceipt)=>r.issue==='offline'?copy.offline:r.issue==='unconfirmed'?copy.unconfirmed:r.issue==='not-found'?copy.missing:r.issue==='desktop-update'?copy.update:r.issue==='different-desktop'?copy.different:r.issue==='rejected'?copy.rejected:''
 return <AppModal visible testID="long-work" title={copy.title} onClose={onClose}>
  <ScrollView testID="long-work-screen" keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" onScrollBeginDrag={()=>Keyboard.dismiss()} contentContainerStyle={{gap:14,paddingBottom:30}}>
   <Text style={{color:colors.text,fontWeight:'700',fontSize:18}}>{copy.intro}</Text>
   <Text style={{color:colors.textMuted,lineHeight:21}}>{copy.phone}</Text><Text style={{color:colors.text,lineHeight:21}}>{copy.desktop}</Text>
   <Text style={{color:colors.textMuted,lineHeight:20}}>{copy.cost}</Text>
   <Text style={commonStyles.label}>{copy.choose}</Text>
   {remote?.desktops.map(d=><Pressable key={d.id} testID={`work-desktop-${d.id}`} accessibilityRole="radio" accessibilityState={{selected:destination===d.id}} onPress={()=>setDestination(d.id)} style={{minHeight:48,padding:12,borderWidth:1,borderColor:destination===d.id?colors.accent:colors.border,borderRadius:12}}><Text style={{color:colors.text}}>{destination===d.id?'◉':'○'} {d.name}</Text></Pressable>)}
   {button(copy.connect,()=>{onClose();onConnect()},'work-connect')}
   <Text style={commonStyles.label}>{copy.request}</Text>
   <TextInput testID="work-prompt" accessibilityLabel={copy.request} value={prompt} onChangeText={setPrompt} multiline maxLength={16000} editable={!busy} style={[commonStyles.input,{minHeight:110,textAlignVertical:'top'}]} placeholderTextColor={colors.textMuted}/>
   <View style={{flexDirection:'row',flexWrap:'wrap',gap:8}}>{(['agent','ask','plan'] as const).map(m=><Pressable key={m} testID={`work-mode-${m}`} accessibilityRole="radio" accessibilityState={{selected:mode===m}} onPress={()=>{Keyboard.dismiss();setMode(m)}} style={{minHeight:44,padding:12,borderWidth:1,borderColor:mode===m?colors.accent:colors.border,borderRadius:12}}><Text style={{color:colors.text}}>{m==='agent'?'Agent':m==='ask'?'Ask':'Plan'}</Text></Pressable>)}</View>
   <Text style={{color:colors.textMuted,lineHeight:20}}>{copy.privacy}</Text>
   {button(copy.send,submit,'work-submit',!ready||!destination||!prompt.trim()||items.length>=200)}
   {!!error&&<Text accessibilityRole="alert" style={{color:colors.warning}}>{copy.failure}</Text>}
   {busy&&<ActivityIndicator color={colors.accent}/>}
   <Text style={{color:colors.textMuted,lineHeight:20}}>{copy.notification}</Text>
   {button(copy.refresh,()=>void action(async()=>{for(const r of await delegatedWork.list())await delegatedWork.refresh(r.id)}),'work-refresh')}
   {!items.length&&<Text style={{color:colors.textMuted}}>{copy.empty}</Text>}
   {items.map(r=><View key={r.id} testID={`work-receipt-${r.id}`} style={{gap:10,padding:14,borderWidth:1,borderColor:colors.border,borderRadius:16}}>
    <Text style={{color:colors.text,fontWeight:'700'}}>{r.desktopName} · {r.snapshot?copy[r.snapshot.state]:r.delivery==='pending'?copy.pending:copy.unknown}</Text>
    <Text style={{color:colors.text}}>{r.prompt}</Text>
    {!!r.lastCheckedAt&&<Text style={{color:colors.textMuted,fontSize:12}}>{copy.checked} · {new Date(r.lastCheckedAt).toLocaleString()}</Text>}
    {!!r.issue&&<Text accessibilityRole="alert" style={{color:colors.warning}}>{issue(r)}</Text>}
    {!!r.snapshot?.summary&&<View><Text style={{color:colors.textMuted}}>{copy.result}</Text><Text testID="work-result" selectable style={{color:colors.text,lineHeight:23}}>{r.snapshot.summary}</Text></View>}
    {!!r.snapshot?.error&&<Text style={{color:colors.warning}}>{r.snapshot.error}</Text>}
    {r.delivery!=='accepted'&&button(copy.retry,()=>void action(()=>delegatedWork.submit(r.id)),`work-retry-${r.id}`,r.issue==='different-desktop')}
    {!!r.snapshot?.canResume&&button(copy.resume,()=>Alert.alert(copy.resume,copy.resumeHint,[{text:copy.close,style:'cancel'},{text:copy.confirm,onPress:()=>void action(async()=>{const next=await delegatedWork.enqueue({desktopId:r.desktopId,desktopName:r.desktopName,prompt:r.prompt,mode:r.mode},r);await delegatedWork.submit(next.id)})}]),`work-resume-${r.id}`)}
    {!!r.snapshot?.taskId&&['starting','running','queued','awaiting_approval','awaiting_info'].includes(r.snapshot.state)&&button(copy.cancel,()=>Alert.alert(copy.cancel,copy.desktop,[{text:copy.close,style:'cancel'},{text:copy.cancel,style:'destructive',onPress:()=>void action(()=>delegatedWork.cancel(r.id))}]),`work-cancel-${r.id}`)}
    {!!r.snapshot?.conversationId&&button(copy.open,()=>void action(async()=>{await remote.openRemoteResult(r.desktopId,r.snapshot!.conversationId);onClose();onRemote()}),`work-open-${r.id}`)}
   </View>)}
  </ScrollView>
 </AppModal>
}
