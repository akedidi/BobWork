/** Isolated P5 integration fixture: no inference, no real credentials. */
import http from 'node:http'
const jobs=new Map();let starts=0
const send=(res,body,status=200)=>{res.writeHead(status,{'Content-Type':'application/json'});res.end(JSON.stringify(body))}
http.createServer(async(req,res)=>{
 const url=new URL(req.url,'http://127.0.0.1:8120'),path=url.pathname.replace(/^\/api\/v1/,'')
 if(path==='/test/stats')return send(res,{starts,jobs:jobs.size})
 if(req.headers.authorization!=='Bearer long-work-ui-token')return send(res,{error:'unauthorized'},401)
 if(path==='/health')return send(res,{status:'ok',apiVersion:'1',bobAvailable:false})
 if(path==='/bootstrap')return send(res,{apiVersion:'1',settings:{defaultMode:'agent',language:'fr',permissionPolicy:'always_ask',sandboxMode:true},ica:{ready:false,agentProvider:'bob',models:[]}})
 if(path==='/sync')return send(res,{syncedAt:new Date().toISOString(),projects:[],conversations:[],tasks:[]})
 if(path==='/usage')return send(res,{})
 if(path==='/work/capabilities')return send(res,{protocolVersion:1,desktopId:'p5-fixture-mac',durableReceipts:true})
 const match=path.match(/^\/work\/([a-z0-9_-]+)$/i)
 if(match){const id=match[1];
  if(req.method==='PUT'){
   let body='';for await(const c of req)body+=c;const input=JSON.parse(body)
   if(!jobs.has(id)){starts++;jobs.set(id,{id,conversationId:`conv-${starts}`,taskId:`task-${starts}`,state:'running',summary:null,error:null,canResume:false,mode:input.mode,executionTarget:'desktop'});setTimeout(()=>{const job=jobs.get(id);if(job){job.state='completed';job.summary='RESULTAT_P5_TELEPHONE_FERME — travail terminé sur le desktop.'}},10000)}
  }
  return jobs.has(id)?send(res,jobs.get(id)):send(res,{error:'not-found'},404)
 }
 send(res,{error:'not-found'},404)
}).listen(8120,'127.0.0.1',()=>console.log('P5 work fixture ready on 8120'))
