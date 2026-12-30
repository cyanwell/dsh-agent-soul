// Offline transfer panel. Never sent to the answerer or included in the standings.
// Initial workshop panel. After observing the English-language misses
// this became diagnostic material. Keep all regressions and link controls.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {echoRunner} from './echo-run.mjs';
import {createEchoEmbedder} from '../../../tools/echo-embed.mjs';

const root=fileURLToPath(new URL('../../../',import.meta.url));
const hash=x=>createHash('sha256').update(x).digest('hex');
const files=['src/db/echo-hybrid-search.mjs','src/memory/echo-continuation.mjs','benchmarks/decathlon/season2/echo-run.mjs','benchmarks/decathlon/season2/holdout.mjs'];
const fingerprints=(extra=[])=>Object.fromEntries([...files,...extra].map(f=>[f,hash(fs.readFileSync(path.join(root,f),'utf8').replaceAll('\r\n','\n'))]));
const dual=(zh,en)=>[zh.split(' '),en.split(' ')];
const studios=dual('晴川 七栈 太平 蓝亭 望乡 古榆 荷影 小昆 平沙 柳岸 花溪 初阳 新雨 凤尾 东岬 苔原 北市 冬日 黄桃 春江 栗子 乌林 长河 蔚蓝',
                   'Amber Finch Dahlia Meadow Coronet Wren Coast Redwood Maple Cypress Cobalt Ivory Sequoia Gravel Ajuga Ash Aspen Slate Indigo Raven Cedar Lavender Juniper Olive');
const stock=dual('木轮 铜铃 橡皮艇 防尘罩 亚克力板 纸灯 竹笛 香囊 玻璃瓶 绿绒布 铸造模具 样本盒',
                 'spindle fabric gloves masks covers harness crates parts stands ribbons wheels hooks');
const aliases=dual('绿荫 岩鹰 黄莺 石墨 南星 青葵 胡杨 墨鱼 黑曜 金雀 羽毛 蜜蜂 海泥 曲江 碧空 远峰',
                   'Bluejay Onyx Mirage Zircon Saffron Mango Shell Spruce Bay Willow Egret Copper Jasper Moonstone Birch Chalk');
const staff=dual('钱师傅 阮云 施欣 戚吉 伍威 韩主管 周老师 郑文 宋之 钱柔 希林 沙悦 刘万 迟晓 沈慧 洪熙',
                 'Simon Estelle Jean Nina Matteo Amir Howard Lydia Daisy Cleo Heidi Anita Anna Shaun Jody Chris');
const modes=['ticket','declared-alias','same-name','no-shared-link'];

export function fixture(){
 let state=0x50a9e35d;
 const rand=n=>Math.floor(((state=(Math.imul(1664525,state)+1013904223)>>>0)/4294967296)*n);
 const shuffle=a=>{a=a.slice();for(let i=a.length-1;i>0;i--){const j=rand(i+1);[a[i],a[j]]=[a[j],a[i]]}return a};
 const out=[];
 for(let k=0;k<48;k++){
   const en=k%2,teams=shuffle(studios[en]),goods=shuffle(stock[en]),tags=shuffle(aliases[en]),names=shuffle(staff[en]);
   const scope=hash('archive-'+k).slice(0,18), history=[[],[],[]],queries=[],answers={};
   const put=(session,text)=>{
    const id=hash(scope+'|'+session+'|'+history[session].length).slice(-19);
    history[session].push({id,text});return id;
   };
   for(let ix=0;ix<12;ix++){
     const arm=(ix+Math.floor(k/2))%4;
     const label=teams[ix]+(en?' Workshop':'工坊'),item=goods[ix];
     const serial=['WT','JD','QK'][rand(3)]+'-'+(10000+k*12+ix);
     const tag=en?'"'+tags[ix]+'"':'「'+tags[ix]+'」';
     const ref=[serial,tag,label,en?'the replacement order':'那份补发单'][arm];
     const cost=10+rand(41),qty=2+rand(18);
     const intro=en?[' Slip '+serial+'.',' Our internal alias is '+tag+'.','',''][arm]:
       [' 交货凭证 '+serial+'。',' 代号'+tag+'。','',''][arm];
     const first=put(0,en?label+' asks '+names[ix]+' to order the '+item+' for the fair.'+intro:label+'计划在市集上用到'+item+'，请'+names[ix]+'经办。'+intro);
     const middle=put(1,en?'On the packing list for '+ref+', the agreed price is '+cost+' credits per box. Pack '+qty+' boxes.':
      '仓库要给'+ref+'配货，每箱定价'+cost+'元，先备'+qty+'箱。');
     const last=put(2,en?'New count for '+ref+' — send '+(qty+5)+' boxes instead. Leave the price unchanged.':
      '刚收到消息，'+ref+'将箱数修正为'+(qty+5)+'箱，单价保留。');
     // One confusable identifier and one unrelated order. Neither can
     // establish that a later sentence is about this particular order.
     const clash=put(2,en?serial+'0 was sent to the wrong floor. Use 94 boxes for that slip.':serial+'0 的送货地点写错了，这份单子指定为 94 箱。');
     for(let t=0;t<3;t++){
      put(t,en?'Archive '+(t+1)+'. '+label+' used '+goods[(ix+3)%12]+' last winter. Filed by '+names[(ix+1)%12]+'.':
       '补录第'+(t+1)+'页。去年冬天'+label+'报过'+goods[(ix+3)%12]+'，由'+names[(ix+1)%12]+'归档。');
      put(t,en?teams[ix+12]+' Workshop submitted a price list for '+item+'. The clerk has the copy for '+(t+2)+' days.':
       teams[ix+12]+'工坊送来了'+item+'的价目表，还有'+(t+2)+'天归档。');
     }
     const qid=hash(scope+'|q|'+ix).slice(-18);
     const query=en?'Resume the '+item+' order from '+label+'. Who handles it, how many boxes now, and at what price per box?':
       (ix%2?'继续查':'上次提到的')+label+'那批'+item+'，经办人、最新箱数和每箱单价分别是多少？';
     queries.push({query,id:qid,scope});
     answers[qid]={mode:modes[arm],language:en?'en':'zh',first,parents:[first,middle,last],clash,answerable:arm!==3};
   }
   const docs=[];
   for(const [i,bucket] of history.entries()){
    while(bucket.length<50)put(i,(en?'Cafeteria menu revision ':'食堂菜单修订号 ')+(i*50+bucket.length)+'.');
    for(const d of shuffle(bucket)){
     const order=docs.length+1;
     docs.push({...d,order,session:scope+'-'+i,scope,timestamp:new Date(Date.UTC(2037,0,k+1+i,11,order)).toISOString()});
    }
   }
   assert.equal(docs.length,150);assert.equal(new Set(docs.map(x=>x.id)).size,150);
   out.push({docs,queries,answers});
 }
 return out;
}

export async function run([output,models,previous],fixtures=fixture(),extra=[]){
 const frozen={sources:fingerprints(extra),suite:hash(JSON.stringify(fixtures)),units:fixtures.length,language:['zh','en']};
 fs.mkdirSync(output,{recursive:true});
 const freeze=path.join(output,'holdout-locked.json');
 if(fs.existsSync(freeze))assert.deepEqual(JSON.parse(fs.readFileSync(freeze)),frozen);
 else fs.writeFileSync(freeze,JSON.stringify(frozen,null,2),{flag:'wx'});
 const encoder=await createEchoEmbedder({tier:'bge-small-zh',modelDir:path.join(models,'bge-small-zh'),
    device:process.env.AGENT_SOUL_TRANSFER_DEVICE||'cpu',maxBatchSize:16,useFingerprintCache:false});
 const [old,latest]=await Promise.all([echoRunner(previous),echoRunner(root)]);
 const batch=async(list,query)=>{
  const v=[];
  for(let i=0;i<list.length;i+=16){
   const part=list.slice(i,i+16);
   const vec=query?await encoder.embedQueries(part.map(a=>a.query)):await encoder.embedDocuments(part.map(a=>a.text));
   part.forEach((x,j)=>v.push({...x,vector:Array.from(vec[j].vector)}));
  }
  return v;
 };
 const rows=[],totals={};
 try{
  for(const set of fixtures){
   const input={documents:await batch(set.docs,false),queries:await batch(set.queries,true),defaultTopK:6,bgeHub:{shared:{modelSpec:encoder.modelSpec}}};
   const a=await old(input),b=await latest(input);
   for(const [index,question] of set.queries.entries()){
    const key=set.answers[question.id];
    const prior=a.results[index].hits.map(x=>x.id),current=b.results[index].hits.map(x=>x.id);
    assert.equal(prior[0],current[0]);
    assert(current.length<=6&&new Set(current).size===current.length);
    const found=items=>key.parents.every(id=>items.includes(id));
    const before=found(prior),after=found(current);
    const bucket=totals[key.language+' / '+key.mode]??={n:0,before:0,after:0,gain:0,loss:0,nearMissAdded:0};
    bucket.n++;bucket.before+=Number(before);bucket.after+=Number(after);
    bucket.gain+=Number(after&&!before);bucket.loss+=Number(!after&&before);
    bucket.nearMissAdded+=Number(current.includes(key.clash)&&!prior.includes(key.clash));
    rows.push({id:question.id,prior,current,...key});
   }
   console.log('transfer',rows.length);
  }
 }finally{await encoder.dispose()}
 assert.deepEqual(fingerprints(extra),frozen.sources);
 const detail=JSON.stringify(rows)+'\n';
 fs.writeFileSync(path.join(output,'holdout-rows.json'),detail);
 const summary={...frozen,totals,rows:rows.length,detail:hash(detail),
   caution:'The no-shared-link group is an ambiguity control. Co-retrieval there cannot prove an identity and earns no credit.'};
 fs.writeFileSync(path.join(output,'holdout-summary.json'),JSON.stringify(summary,null,2));
 console.log(JSON.stringify(summary));
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url))await run(process.argv.slice(2));
