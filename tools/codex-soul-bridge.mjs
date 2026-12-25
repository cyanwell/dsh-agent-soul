import http from 'node:http';
const soul = (process.env.SOUL_URL || 'http://127.0.0.1:7310').replace(/\/$/,'');
const token = (process.env.SOUL_TOKEN || '').trim();
const peer = (process.env.SOUL_PEER || 'codex').trim();
const port = Number(process.env.CODEX_BRIDGE_PORT || 7311);
if (!token) throw new Error('SOUL_TOKEN is required');
const context=[];
async function call(path, options={}) { const res=await fetch(soul+path,{...options,headers:{'X-Soul-Token':token,'Content-Type':'application/json',...(options.headers||{})}}); const data=await res.json(); if(!res.ok) throw new Error(data.error||`Soul HTTP ${res.status}`); return data; }
async function register(){ return call('/api/federation/register',{method:'POST',body:JSON.stringify({id:peer,platform:'codex',label:'OpenAI Codex CLI',transport:'mcp-inbox',capabilities:['federation','room-context','wake','reply'],meta:{bridge:'codex-soul-bridge',version:'1'}})}); }\nasync function poll(){try{const data=await call(`/api/federation/inbox?peer=${encodeURIComponent(peer)}&unreadOnly=true&limit=20`);for(const message of data.messages||[]){context.push(message);if(context.length>100)context.shift();process.stdout.write(JSON.stringify({type:'soul.wakeup',peer,message})+'\n');await call('/api/federation/ack',{method:'POST',body:JSON.stringify({peerId:peer,messageId:message.id})});}}catch(e){process.stderr.write(`[codex-bridge] ${e.message}\n`);}}
function json(res,status,data){const out=JSON.stringify(data);res.writeHead(status,{'Content-Type':'application/json','Content-Length':Buffer.byteLength(out)});res.end(out);}
function read(req){return new Promise((resolve,reject)=>{let s='';req.on('data',c=>{s+=c;if(s.length>1e6)reject(new Error('body too large'));});req.on('end',()=>{try{resolve(JSON.parse(s||'{}'));}catch(e){reject(e);}});req.on('error',reject);});}
const server=http.createServer(async(req,res)=>{try{if(req.method==='GET'&&req.url==='/health')return json(res,200,{ok:true,peer,context:context.length});if(req.method==='GET'&&req.url==='/context')return json(res,200,{ok:true,peer,messages:context.slice(-50)});if(req.method==='POST'&&req.url==='/reply'){const body=await read(req);if(!body.text)return json(res,400,{ok:false,error:'text is required'});return json(res,200,await call('/api/federation/send',{method:'POST',body:JSON.stringify({fromPeer:peer,toPeer:body.toPeer||'native',kind:'reply',body:body.text,correlationId:body.correlationId,metadata:{source:'codex-bridge'}})}));}json(res,404,{ok:false,error:'not found'});}catch(e){json(res,502,{ok:false,error:e.message});}});
server.listen(port,'127.0.0.1',()=>{console.log(`Codex Soul bridge listening on http://127.0.0.1:${port}`);poll();setInterval(poll,1000).unref();});


