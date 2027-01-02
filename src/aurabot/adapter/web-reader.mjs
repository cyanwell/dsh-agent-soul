import dns from 'node:dns/promises';
import http from 'node:http';
import https from 'node:https';
import { BlockList, isIP } from 'node:net';

const blocked = new BlockList();
for (const cidr of ['0.0.0.0/8','10.0.0.0/8','100.64.0.0/10','127.0.0.0/8',
  '169.254.0.0/16','172.16.0.0/12','192.0.0.0/24','192.0.2.0/24','192.88.99.0/24',
  '192.168.0.0/16','198.18.0.0/15','198.51.100.0/24','203.0.113.0/24','224.0.0.0/3',
  '2001::/23','2001:db8::/32','2002::/16','3fff::/20']) {
  const [ip, prefix] = cidr.split('/');
  blocked.addSubnet(ip, +prefix, isIP(ip) === 6 ? 'ipv6' : 'ipv4');
}
const global6 = new BlockList();
global6.addSubnet('2000::', 3, 'ipv6');
const err = message => Object.assign(new Error(message), { publicReason: message });

async function pin(url, signal, trustTun) {
  const host = url.hostname.replace(/^\[|\]$/g, '').replace(/\.$/, '');
  if (!['http:', 'https:'].includes(url.protocol) || url.port || url.username || url.password ||
      url.href.length > 4096 || /(^|\.)(localhost|internal|local|lan|home|arpa)$/i.test(host) ||
      (!isIP(host) && !host.includes('.'))) throw err('仅支持标准端口的公网 HTTP(S) 地址');
  const literal = isIP(host);
  const records = literal ? [{address:host, family:literal}] :
    await Promise.race([dns.lookup(host, {all:true}), new Promise((_, reject) =>
      signal.addEventListener('abort', () => reject(err('DNS 查询超时')), {once:true}))]);
  if (!records.length) throw err('无法解析域名');
  for (const {address, family} of records) {
    if (family === 4 && /^198\.(18|19)\./.test(address) && !literal && url.protocol === 'https:') {
      // A local VPN may route this reserved range. Never infer trust from the address alone.
      if (trustTun===true || process.env.AGENT_SOUL_TRUST_TUN_FAKE_IP === '1') continue;
      throw err('域名解析到 VPN Fake-IP 保留地址，默认禁止访问');
    }
    if (family !== isIP(address) || (family===6 && !global6.check(address,'ipv6')) ||
        blocked.check(address, family===6?'ipv6':'ipv4')) throw err('拒绝访问内网或保留地址');
  }
  return records.find(x=>x.family===4) || records[0];
}

async function download(url, image, signal, trustTun, depth = 0) {
  signal.throwIfAborted();
  const pinned = await pin(url,signal,trustTun);
  const max = image ? 4*1024*1024 : 2*1024*1024;
  const client = url.protocol==='https:' ? https : http;
  const res=await new Promise((resolve,reject)=>{
    client.get(url, {
      agent:false, signal, family:pinned.family, autoSelectFamily:false, rejectUnauthorized:true,
      lookup: (_host,opts,cb) => opts.all ? cb(null,[pinned]) : cb(null,pinned.address,pinned.family),
      headers:{
        'user-agent': image
          ? 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36'
          : 'AgentSoul/4.6 (public reader)',
        'accept-encoding':'identity',
        accept:image?'image/webp,image/png,image/jpeg,image/*;q=0.8':'text/html,text/plain,application/xhtml+xml,application/json'
      }
    }, resolve).on('error',reject);
  });
  try {
    if ([301,302,303,307,308].includes(res.statusCode) && res.headers.location) {
      if (depth>=3) throw err('页面重定向过多');
      const next=new URL(res.headers.location,url);
      if(url.protocol==='https:' && next.protocol!=='https:') throw err('拒绝降级重定向');
      return download(next,image,signal,trustTun,depth+1);
    }
    if(res.statusCode!==200) throw err('HTTP '+res.statusCode);
    const type = String(res.headers['content-type']||'').toLowerCase();
    const mime = type.split(';')[0].trim();
    const types=image?['image/png','image/jpeg','image/webp']:['text/html','application/xhtml+xml','text/plain','application/json'];
    if (!types.includes(mime)) throw err('不支持此内容类型');
    if ((res.headers['content-encoding']||'identity')!=='identity') throw err('不支持此响应编码');
    if (+res.headers['content-length']>max) throw err('文件超过大小限制');
    const chunks=[];
    let size=0;
    for await(const part of res) {
      size+=part.length;
      if(size>max) throw err('文件超过大小限制');
      chunks.push(part);
    }
    const bytes=Buffer.concat(chunks);
    if(image) {
      const valid=mime==='image/png'?bytes.subarray(0,8).toString('hex')==='89504e470d0a1a0a':
        mime==='image/jpeg'?bytes.subarray(0,3).toString('hex')==='ffd8ff':
        bytes.toString('ascii',0,4)==='RIFF' && bytes.toString('ascii',8,12)==='WEBP';
      if(!valid) throw err('图片格式与声明不符');
      return {ok:true,url:url.href,dataUrl:'data:'+mime+';base64,'+bytes.toString('base64')};
    }
    const charset = /charset\s*=\s*["']?([\w-]+)/i.exec(type+' '+bytes.toString('latin1',0,1024))?.[1];
    const raw = new TextDecoder(charset||'utf-8').decode(bytes);
    const html=mime.includes('html');
    const title=html?plain(raw.match(/<title\b[^>]*>([^<]{1,500})/i)?.[1]||''):'';
    const text=html?plain(raw):raw.trim();
    if(!text) throw err('页面没有可读取的正文');
    return {ok:true,url:url.href,title,text:text.slice(0,20000),total:text.length,truncated:text.length>20000,
      status:200,contentType:type,untrustedExternalData:true};
  } finally {res.destroy();}
}

function plain(raw) {
  const entities={amp:'&',nbsp:' ',lt:'<',gt:'>',quot:'"',apos:"'"};
  return raw.replace(/<!--[\s\S]*?(?:-->|$)/g,' ')
    .replace(/<(script|style|noscript|template|svg|nav|footer|head)\b[\s\S]*?(?:<\/\1\s*>|$)/gi,' ')
    .replace(/<\/?(?:p|li|div|article|section|h[1-6]|tr|br)\b[^<>]*>/gi,'\n')
    .replace(/<[^<>]*>/g,' ')
    .replace(/&(amp|nbsp|lt|gt|quot|apos|#\d{1,7}|#x[\da-f]{1,6});/gi,(_,key)=>{
      const k=key.toLowerCase();
      if(k[0]!=='#') return entities[k];
      const code=k[1]==='x'?parseInt(k.slice(2),16):Number(k.slice(1));
      return code>0 && code<=0x10ffff ? String.fromCodePoint(code):' ';
    }).replace(/[\t \r]+/g,' ').replace(/ *\n(?: *\n)* */g,'\n').trim();
}

async function read(url,image,options) {
  const signal=AbortSignal.timeout(8500);
  try {
    if(typeof url!=='string'||url.length>4096) throw err('无效网址');
    return await download(new URL(url), image, signal, options?.trustTun);
  } catch(e) {
    return {ok:false,error: signal.aborted?'读取超时':e.publicReason||'公网读取失败，请检查网址、证书或网络连接'};
  }
}
export const readPublicPage = (url,options) => read(url,false,options);
export const readPublicImage = (url,options) => read(url,true,options);
