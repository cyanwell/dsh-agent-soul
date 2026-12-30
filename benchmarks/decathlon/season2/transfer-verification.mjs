// Distinct transfer panel later used to diagnose under-specified links.
// Its observations do not count as independent post-development results.
// Observe a read-only projection of the same live recall function on newly
// generated messages. It cannot change the ten-event score or ranking.
import {createHash} from 'node:crypto';
import {run} from './holdout.mjs';

const id=s=>createHash('sha256').update(s).digest('hex').slice(0,16);
const pair=(a,b)=>[a.split(' '),b.split(' ')];
const lanes=pair('锦屏 碧荷 星环 泉眼 金钩 潮口 沿堤 茶园 白梨 桦林 梧桐 水乡','Ferry Violet Fountain Boulevard Plantation Lincoln Cinder Reed Palace Norton Station Burdock');
const activities=pair('陶艺课 诗歌会 速写班 会话课 手语沙龙 竹编课 观鸟营 版画课 粘土课 剪纸课 吉他班 染布课','ceramics poetry sketching French signing weaving birding printing clay origami guitar dyeing');
const keepers=pair('冯阿姨 毛老师 肖寻 唐菊 林主管 孔女士 文老师 苏师傅 贺雪 江队长 佟理 董竹','Marta Hiro Joni Nina Lana Ross Tim Dana Kris Hugo Clare Jin');
const aliases=pair('玉兔 木棉 卡片 胡琴 林檎 白熊 海风 豆花 青苔 象牙 黑猫 金橘','Sprout Teal Mistletoe Viola Peony Marmot Charcoal Ferryboat Helmet Poplar Shingle Pyramid');
let rand=0xa582c18b;
function sample(m){
 rand=(Math.imul(22695477,rand)+1)>>>0;
 return Math.floor(rand*m/4294967296);
}
function permute(original){
 const a=original.slice();
 for(let i=a.length-1;i>0;i--){const j=sample(i+1);[a[i],a[j]]=[a[j],a[i]]}
 return a;
}

function episodes(){
 const pack=[];
 for(let g=0;g<32;g++){
  const en=g%2,scope=id('activities:'+g),sessions=[[],[],[]],answers={},queries=[];
  const names=permute(lanes[en]),types=permute(activities[en]),staff=permute(keepers[en]),codes=permute(aliases[en]);
  const put=(i,text)=>{
   const key=id(scope+'@'+i+'@'+sessions[i].length);
   sessions[i].push({id:key,text});return key;
  };
  for(let j=0;j<12;j++){
   const band=(j+Math.floor(g/2))%4,place=names[j]+(en?' Center':'社区'),task=types[j];
   const stamp='EV'+(20100+17*g+j),room=sample(17)+1,time=sample(8)+8;
   const name=en?'“'+codes[j]+'”':'《'+codes[j]+'》';
   const ref=[stamp,name,place+(en?' ':'的')+task,en?'the earlier request':'之前说的那个'][band];
   const assoc=en?[' Reference '+stamp+'.',' We named it '+name+'.','',''][band]:[' 内部编号 '+stamp+'。',' 名字叫'+name+'。','',''][band];
   const first=put(0,en?'For '+task+' at '+place+', talk to '+staff[j]+' about registration.'+assoc:
      place+'要办'+task+'，报名找'+staff[j]+'。'+assoc);
   const middle=put(1,en?'Room '+room+' has a projector now. '+ref+' starts there at '+time+':00.':
      room+'号教室现在有投影，'+ref+'就在那儿，'+time+'点整开场。');
   const last=put(2,en?'A note about '+ref+': change the start to '+(time+1)+':30. Keep the room.':
      '提醒一下，'+ref+'改为'+(time+1)+'点半开场，教室不换。');
   const clash=put(2,en?'A different club booked room 33 for '+stamp+'7.':'另一家俱乐部替 '+stamp+'7 预订了 33 号教室。');
   for(let n=0;n<3;n++){
    put(n,en?place+' is collecting brochures from the '+types[(j+5)%12]+' class, pack '+(n+1)+'.':
       place+'收的是'+types[(j+5)%12]+'发的折页，这里是第'+(1+n)+'袋。');
    put(n,en?'Please send '+staff[j]+' the volunteer list for '+names[(j+3)%12]+' before day '+(n+5)+'.':
       '请在'+(n+5)+'号以前把'+names[(j+3)%12]+'的志愿名单发给'+staff[j]+'。');
   }
   const qid=id(scope+'?'+j);
   const query=en?'Follow up on '+task+' at '+place+'. Who takes registration, and which room and start time should we give people now?':
     '接续'+place+'的'+task+'，报名找谁，最后在哪间教室、几点开场？';
   queries.push({id:qid,query,scope});
   answers[qid]={mode:['ticket','declared-alias','same-name','no-shared-link'][band],language:en?'en':'zh',
       first,parents:[first,middle,last],clash,answerable:band!==3};
  }
  const docs=[];
  for(let i=0;i<sessions.length;i++){
   while(sessions[i].length<50)put(i,(en?'Door repairs completed, bin ':'门锁已修好，工具箱编号 ')+(sessions[i].length+100*i));
   for(const rec of permute(sessions[i])){
    const order=docs.length+1;
    docs.push({...rec,order,session:scope+'-s'+i,scope,timestamp:new Date(Date.UTC(2038,2,1+g+i,6,order)).toISOString()});
   }
  }
  pack.push({docs,queries,answers});
 }
 return pack;
}

await run(process.argv.slice(2),episodes(),['benchmarks/decathlon/season2/transfer-verification.mjs']);
