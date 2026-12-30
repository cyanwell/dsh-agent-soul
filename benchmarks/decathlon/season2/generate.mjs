// S2 / 雾港接力. Fictional, template-generated dialogues.
// Neither document ids nor the public question order encode gold answers.
import {createHash} from 'node:crypto';
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
export const PROTOCOL='echo-decathlon/relay-2.0';
export const SEED='relay-2026-december-frozen-a4';
export const labels=['时间回溯','语义转述','关系绑定','空间定位','概念边界','数值约束','更正与拒答','因果多跳','跨会话接续','科研重拼'];
export const sha=s=>createHash('sha256').update(s).digest('hex');
const opaque=(seed,...parts)=>sha(JSON.stringify([seed,...parts])).slice(0,16);
const words=s=>s.split(' ');
function draw(seed){
 let state=parseInt(sha(seed).slice(0,8),16);
 const rand=()=>{state+=0x6D2B79F5;let t=state;t=Math.imul(t^t>>>15,t|1);t^=t+Math.imul(t^t>>>7,t|61);return ((t^t>>>14)>>>0)/4294967296};
 const int=n=>Math.floor(n*rand());
 const pick=a=>a[int(a.length)];
 const perm=a=>{const b=a.slice();for(let i=b.length-1;i>0;i--){const j=int(i+1);[b[i],b[j]]=[b[j],b[i]]}return b};
 return {int,pick,perm};
}
const CN={
 jobs:words('麦穗 白鹭 云杉 贝壳 飞桥 砾石 暖风 星环 蓝鲸 逐光 琥珀 月井 苔原 纸鸢 秋汀 海镜 玉泉 北屿 晴沙 风笛 小满 木棉 松涛 岩兰 鹿角 翠谷 桐花 山茶 水滴 夜帆 果核 春汐 百叶 书灯 远岬 蝉鸣'),
 names:words('顾宁 孟禾 沈珂 梁月 何汐 叶栩 宋星 方橙 陶青 林澈 陆桐 陈舟 白岚 谢凌 王瑾 陆予 戚风 冉冬 陈桥 乔木 池蓝 窦雨 杨榆 简笙 丁兰 柳畅 周叶 袁可 冯砚 温泽 韦梓 路泽 宁岑 沈晗 樊远 吴跃 任简 苗灵 许帆 章舟 马雪 余笛 石澜 陈允 宁雅 桑竹 安芷 窦帆 萧河 秦远'),
 places:words('东栈房 茶棚 石桥 灯塔 南站 织坊 山顶 玻璃房 白厅 河湾 北门 圆亭 风车房 旧礼堂 码头 西库 林场 曲廊 水榭 哨所 画室 桥洞 工坊 书屋 车库 中庭 红楼 月台 花市 果园 旧仓 机房 小剧场 陶窑 报刊亭 西苑 资料室 球场 观星台 别馆'),
 objects:words('红扳手 钢印 蓝水壶 白蜡笔 洋伞 铜钥匙 折尺 望远镜 绿茶罐 罗盘 档案袋 玻璃球 胶卷 旧钟 沙漏 瓷杯 线轴 手电筒 木马 模型船 别针 哨子 铁盒 油灯 胸牌 墨斗 木槌 毛笔 围巾 板夹'),
 ciphers:words('浮萍 收云 静潮 蝶影 归岸 折光 熄星 拾叶 清晨 海盐 开窗 重阳 远帆 过桥 摘灯 雾蓝 封山 星夜 橙雨 落笔'),
 meanings:words('暂停入场 人数复核 交换钥匙 更换电池 停止装卸 关闭水阀 延时取件 重开侧门 核对签名 限制音量 加固外框 清点物资 撤出场地 改走楼梯 开放候场 已交押金 停止售票 启用备用车 更换班次 转移底稿'),
 specimens:words('冻土 釉料 陶土 珊瑚 石墨 岩盐 砂砾 藻类 风沙 藤条 淤泥 菌丝 山岩 蕨类 树皮 松脂 湿地 纸浆 琉璃 冰芯'),
 issues:words('断电 道路封闭 轴承损坏 雾警 门禁故障 照明故障 渗水 设备过热 超载 电池亏电 标签脱落 突发阵雨 闸门卡住 排班冲突 临时停航 材料受潮 制动失灵 库存短缺 铅封破损 结霜'),
 effects:words('推迟开门 中止装车 取消预演 改走北线 延后取样 临时闭馆 延期交接 暂停验收 演练中断 撤回样本 现场封存 停用二楼 货车折返 仓库关闭 工班停工 临时换船 调换入口 暂停供水 列车晚点 改签航次'),
 ends:words('通知家属 加派夜班 拆分订单 借用备用车 退回押金 改寄快递 增开末班车 紧急调货 更换场地 取消加班 改用人工登记 延长服务 租用仓位 增印通知 加派引导员 启用分站 退款处理 启用电台 启用临时票 重新登记'),
 tools:[
 ['雨篷','让等候的人在阵雨里不淋湿'],['指南针','不用问路也能分清南北'],['砂轮','能让钝刀重新锋利'],['秒表','比赛时按一下就能记录用时'],['卷尺','软带一拉可以量出长短'],['温度计','能读出房间有多冷'],['打孔机','把一摞纸压出整齐的小洞'],['放大镜','能把极小的字看清'],['水泵','把低处积水送到高处'],['收音机','不看屏幕也能听到广播'],['防潮箱','给怕湿的物品找个干燥的家'],['验钞灯','让纸币的隐藏标记显形'],['手推车','搬重箱时不用扛在肩头'],['望远镜','能看清对岸招牌上的字'],['电风扇','没有自然风时也能送来凉意'],['口琴','手掌大小、靠嘴吹出曲调'],['印章','往纸上一按就能留下红色图案'],['天平','通过两边平衡比较重量'],['望远镜架','让看远处的镜筒保持不晃'],['哨子','裁判含在口中用来发开场信号']
 ]};
const EN={
 jobs:words('Eider Puffin River Cedar Pond Elm Clover Saffron Fossil Glass Finch Copper Olive Lark Ribbon Rain Coast Beacon Meadow Drift Ocean Delta Dawn Crater Acorn Raven Swallow Orchard Kelp Valley Jetty Grove Arrow Hazel Storm Coral'),
 names:words('Evan June Vega Niko Issa Tia Ray Ava Lina Cora Dana Ivan Lynn Sam Nora Edy Elsa Theo Cleo Emily Henry Yan Iris Yuki Elias Holly Echo Ada Jay Rory Luca Mia Dan Kim Zoe Oli Blake Reed Cole Drew Alma Rae Anne Ren Liz Lila Bea Kai Bo Ian'),
 places:words('Market Station Pier Depot Hamlet Observatory Theater Gate Gallery Mill Hut Lawn Garden Port Cabin Gardenia Atrium Dock Boathouse Studio Aquarium Loft Jetty Field Chapel Gym Workshop Warehouse Court Library Ferry Plaza Oakpark Hall Barn Greenhouse Pond Pavilion Shop Lab'),
 objects:words('stamp flask key notebook cup pen compass clay seal lamp rope folder brush box marker glove vase badge slate bowl cart ball buckle banner scarf ribbon flag spool postcard flint'),
 ciphers:words('Sparrow Opal Redbud Westward Halcyon Indigo Spring Dune Dawn Apple Rain Moonback Blossom Fern Falcon Hawthorn Granite Iris Lime Lake'),
 meanings:['stop entry','recount guests','swap keys','replace cells','stop loading','close valves','delay pickups','open gate','verify names','limit noise','fix frames','count stock','evacuate','use stairs','open lobby','deposit paid','stop sales','use spare van','swap shifts','move records'],
 specimens:words('clay basalt glacier seagrass shale paper mica moss peat lichen cork fog sand kelp marble amber quartz pollen opal water'),
 issues:['power loss','road closure','worn bearings','fog alert','bad lock','lighting failure','water leak','overheating','overload','dead battery','lost label','rainstorm','stuck gate','shift conflict','ferry strike','damp stock','brake failure','low stock','broken seal','frost'],
 effects:['late opening','loading halt','rehearsal delay','north detour','sample delay','exhibit closure','handoff delay','review pause','drill interruption','sample recall','site lockdown','floor closure','van return','depot closure','work stoppage','boat swap','entry change','water outage','late train','route change'],
 ends:['notify families','add night shift','split orders','rent spare van','return deposits','mail parcels','run extra bus','rush supplies','move venue','cancel overtime','use paper forms','extend hours','rent storage','print notices','add guides','open outpost','issue refunds','switch radios','issue passes','repeat registration'],
 tools:[
 ['awning','keeps waiting visitors out of showers'],['compass','shows which way is north without a map'],['grindstone','sharpens dull blades'],['stopwatch','records elapsed race time'],['tape measure','unrolls a soft strip to check length'],['thermometer','shows how cold the room is'],['hole punch','cuts tidy little openings into stacked paper'],['magnifier','makes tiny type readable'],['pump','lifts pooled water uphill'],['radio','plays broadcast news without a screen'],['dry box','keeps sensitive equipment away from moisture'],['UV lamp','reveals hidden markings on banknotes'],['trolley','wheels heavy cases instead of carrying them'],['binoculars','shows details across the river'],['fan','makes a breeze indoors'],['harmonica','makes music when you blow through it'],['seal','leaves a red emblem when pressed'],['balance','compares two weights'],['tripod','steadies an optical instrument'],['whistle','starts a match with a sharp sound']
 ]};
const unit=(en,cn,eng)=>en?eng:cn;
const makeCode=(rng,chars='ACDEFGHJKLMNPQRSUVWXY')=>chars[rng.int(chars.length)]+String(100+rng.int(890));
const angles=['北','东','南','西'], enAngles=['north','east','south','west'];

function spatial(en,variant,job,obj,locker,aux,r){
 const fmt=(z,e)=>unit(en,z,e);
 const i=r.int(4),j=(i+1+r.int(3))%4,dir=en?enAngles:angles,a=dir[i],b=dir[j];
 const from=r.int(4),side=(i-from+4)%4;
 const turn=en?['ahead','right','behind','left'][side]:['前','右','后','左'][side];
 const alt=r.int(3)+1,k=alt+2,m=10+r.int(30),n=m+alt;
 const init=fmt(job+'的'+obj+'收在'+locker+'柜，第'+m+'格。',job+' kept the '+obj+' in locker '+locker+', slot '+m+'.');
 const end=fmt('复核'+locker+'柜，'+obj+'已移到第'+n+'格。','Inventory check in locker '+locker+': '+obj+' moved to slot '+n+'.');
 switch(variant){
 case 0:return [init,end,fmt('去拿'+job+'的'+obj+'，现在要找哪个柜、第几格？依次给柜号和数字。','Which locker and current slot hold the '+obj+' of '+job+'? Give locker then number.'),[locker,String(n)],[2,10]];
 case 1:return [fmt(job+'寄存的'+obj+'放在大厅正'+a+'侧。','The '+job+' '+obj+' is on the '+a+' side of the hall.'),fmt('我站在大厅中心，面向正'+dir[from]+'，等你指方向。','I am at the hall center facing '+dir[from]+'.'),fmt('按我在大厅的朝向，'+job+'的'+obj+'相对我在哪边？只答前、后、左或右。','Relative to my facing in the hall, where is the '+job+' '+obj+'? Answer ahead, behind, left or right.'),[turn],[2,10]];
 case 2:return [init,fmt('更正，'+locker+'柜的'+obj+'整件移入'+aux+'柜，格号没变。','Correction: the '+obj+' moved from locker '+locker+' to '+aux+' with the same slot.'),fmt(job+'的'+obj+'换柜以后在哪一格？给新柜号和原格号。','Current locker and unchanged slot of the '+job+' '+obj+'?'),[aux,String(m)],[2,10]];
 case 3:return [fmt(job+'把'+obj+'寄存在'+locker+'号架，从左数第'+alt+'个箱子里。',job+' put the '+obj+' on rack '+locker+' in box '+alt+' counting from the left.'),fmt(locker+'号架只有一排，合计'+(k+alt)+'个箱子。','Rack '+locker+' has one row of '+(k+alt)+' boxes.'),fmt('从右数，'+job+'寄存的'+obj+'在第几箱？只给数字。','Counting from the right, which box holds the '+job+' '+obj+'? Number only.'),[String(k+1)],[2,10]];
 case 4:return [fmt(job+'把'+obj+'锁在'+locker+'柜的蓝盒里。',job+' locked the '+obj+' in the blue case inside locker '+locker+'.'),fmt(locker+'柜里只有红盒换到'+aux+'柜，蓝盒原地不动。','Only the red case moved from '+locker+' to '+aux+'. The blue case stayed.'),fmt(job+'的'+obj+'现在在哪个柜？只报柜号。','Which locker currently contains the '+job+' '+obj+'?'),[locker],[2,10]];
 case 5:return [fmt(job+'的'+obj+'在服务台正'+a+'方。','The '+obj+' for '+job+' is due '+a+' of the service desk.'),fmt('别把'+job+'的备用件和正品搞混，备用件才放在服务台正'+b+'侧。','Only the spare for '+job+' is due '+b+' of the service desk.'),fmt('站在'+job+'的'+obj+'正品旁看服务台，服务台在正品的哪个方向？只写东南西北之一。','Looking back at the service desk from the original '+job+' '+obj+', which compass direction is the desk?'),[dir[(i+2)%4]],[2]];
 case 6:return [init,fmt('刚刚'+locker+'柜的'+obj+'已被取走。没人登记新去处。','The '+obj+' was removed from '+locker+'; no new place was recorded.'),fmt('现在应当去几号柜取'+job+'的'+obj+'？','What is the current locker number for the '+job+' '+obj+'?'),['?'],[2,10]];
 case 7:return [init,fmt('交换记录，'+locker+'柜中第'+m+'和第'+n+'格里的物件对调。','In locker '+locker+' the contents of slots '+m+' and '+n+' traded places.'),fmt('调换以后，'+job+'那件'+obj+'在哪一格？只填数字。','After the swap, what is the slot number of the '+job+' '+obj+'?'),[String(n)],[2,10]];
 case 8:return [fmt(job+'把'+obj+'装进标着'+locker+'的箱子。',job+' packed the '+obj+' into case '+locker+'.'),fmt('标着'+locker+'的箱子在'+aux+'室，第'+alt+'层架。','The case marked '+locker+' is in room '+aux+', shelf '+alt+'.'),fmt('要取出'+job+'的'+obj+'，去哪间屋子的哪层架？给房号和层数。','Which room and shelf hold the '+job+' '+obj+'?'),[aux,String(alt)],[2,10]];
 default:return [init,end,fmt('查原始入柜记录，不要现在的格号。'+job+'最初把'+obj+'放在第几格？','What was the original slot of the '+job+' '+obj+' before any moves?'),[String(m)],[2]];
 }
}
function quantity(en,v,job,r) {
 const f=(z,e)=>unit(en,z,e);
 const count=12+r.int(56),d=1+r.int(9),rate=2+r.int(7);
 const raw=100+r.int(750),each=43+r.int(60);
 const stock=f(job+'的登记本原有'+count+'份通行证。',job+' logged '+count+' passes originally.');
 const decrease=f(job+'回收并销毁了其中'+d+'份通行证。',job+' recalled and destroyed '+d+' of those passes.');
 const ask=f(job+'还有几份有效通行证？只填数字。','How many valid passes remain for '+job+'? Number only.');
 const a=f(job+'仓库有'+rate+'箱试件。',job+' has '+rate+' cases of samples.');
 const b=f('核对'+job+'那批试件，每箱'+each+'件。','The manifest for '+job+' lists '+each+' samples per case.');
 const total=rate*each;
 let row;
 switch(v){
 case 0:row=[stock,decrease,ask,count-d];break;
 case 1:row=[stock,f('给'+job+'又签发了'+d+'份新证。','Issued '+d+' additional passes to '+job+'.'),ask,count+d];break;
 case 2:row=[a,b,f(job+'整批试件有几件？','Total samples for '+job+'?'),total];break;
 case 3:row=[f(job+'称重连箱共'+(raw+count)+'克。','The '+job+' crate weighs '+(raw+count)+' g gross.'),f(job+'空箱是'+count+'克。','The empty '+job+' crate is '+count+' g.'),f(job+'去皮的净重有多少克？','Net weight in grams for '+job+'?'),raw];break;
 case 4:row=[stock,f('撤销'+job+'原先的通行证数量，还要重盘，没有新数。','Withdraw the pass count for '+job+'. Recount pending.'),ask,'?'];break;
 case 5:row=[a,f(job+'那批每箱'+each+'件，整批抽走'+d+'件。','Each case for '+job+' held '+each+' samples before '+d+' were removed from the shipment in total.'),f(job+'抽样之后还剩多少件？','How many '+job+' samples remain in the shipment?'),total-d];break;
 case 6:row=[f(job+'备有'+rate+'升清水。',job+' has '+rate+' litres of water.'),f(job+'试验用掉'+raw+'毫升清水。',job+' used '+raw+' ml for testing.'),f(job+'还剩多少毫升清水？只填数字。','How many ml of water remain for '+job+'?'),rate*1000-raw];break;
 case 7:row=[stock,decrease,f(job+'在销毁前最初有多少份通行证？','Original number of '+job+' passes before disposal?'),count,[6]];break;
 case 8:row=[stock,f('修订'+job+'通行证总数为'+(count+rate)+'份，这个是总数。','Correction for '+job+': '+(count+rate)+' passes in total, a replacement count.'),ask,count+rate,[11]];break;
 default:row=[f(job+'的接待硬上限是'+count+'人。',job+' has a firm capacity of '+count+' people.'),f(job+'主办方自己占了'+d+'个名额。',job+' already allocated '+d+' seats to organizers.'),f(job+'还可以接待几位外来宾客？','How many additional visitors can '+job+' admit?'),count-d];
 }
 return [row[0],row[1],row[2],[String(row[3])],row[4]||[6,11]];
}

function fixture(seed,index){
 const scope='room-'+opaque(seed,'room',index),rng=draw(seed+'/'+index);
 const {int,perm,pick}=rng,en=index%5===4,d=en?EN:CN;
 const U=(z,e)=>unit(en,z,e);
 const names=perm(d.names),places=perm(d.places),jobs=perm(d.jobs),ciphers=perm(d.ciphers);
 const tools=perm(d.tools),things=perm(d.objects),terms=perm(d.meanings),issues=perm(d.issues),mid=perm(d.effects),ends=perm(d.ends),spec=perm(d.specimens);
 const assignments=Array.from({length:10},()=>perm([0,1,2,3,4,5,6,7,8,9]));
 const cards=[],asks=[],truth=[]; const codes=new Set();
 const code=()=>{let z;do{z=makeCode(rng)}while(codes.has(z));codes.add(z);return z};
 const eventDate=new Date(Date.UTC(2032,0,3+index*5));
 for(let t=0;t<10;t++){
  const V=i=>assignments[i-1][t];
  const job=jobs[t],lead=names[4*t],mate=names[4*t+1],helper=names[4*t+2],newLead=names[4*t+3],pin=code(),alias=ciphers[t],nickname=ciphers[t+10];
  const [tool,desc]=tools[t],obj=things[t];
  const old=places[t],fresh=places[t+10],other=places[t+20],decoy=places[t+30]||places[(t+3)%10];
  const label=terms[t],otherLabel=terms[t+10];
  const ptr=i=>'e'+opaque(seed,scope,t,'source',i);
  const base=3+int(15),gap=1+int(4),day=base+gap;
  const script=Array(15);
  const ask=(i,query,answer,need,slice)=>{
    const id='q'+opaque(seed,scope,t,'probe',i);
    asks.push({id,scope,query});
    truth.push({id,dimension:'D'+String(i).padStart(2,'0'),lang:en?'en':'zh',family:slice,variant:V(i),answer:answer.map(String),required:need.map(ptr),unanswerable:answer[0]==='?'});
  };
  // A morning memo, a later shift, and a closing handoff. All 150 utterances
  // precede all probes. Ids, order, prompt wording and assignments are independent.
  const cal=V(1);
  const handle=pick([U('活动','workshop'),U('展演','show'),U('交接','handoff'),U('集市','market'),U('巡检','inspection')]);
  script[0]=pick([
    U(job+'组的'+handle+'定在本月'+day+'号，联络人是'+lead+'，交接单'+pin+'。',job+' booked the '+handle+' for day '+day+' this month. Contact '+lead+', slip '+pin+'.'),
    U('单据'+pin+'，'+job+'的联络人'+lead+'刚敲定'+handle+'，这个月'+day+'日。','Slip '+pin+'. '+lead+' is the contact for '+job+'. The '+handle+' is on day '+day+'.'),
    U('本月'+day+'日给'+job+'排了'+handle+'，让'+lead+'负责联络，凭单'+pin+'。',job+' is scheduled on day '+day+' for the '+handle+'. '+lead+' handles contact under '+pin+'.')]);
  const delta=[-gap,gap,1,-1,2,-2,0,-gap,3,0][cal];
  const timeQ=delta===0?U(job+'的'+handle+'是本月几号？只报日期数字。','What day of the month is the '+job+' '+handle+'? Number only.'):
    U((cal===7?'按'+lead+'负责联络的那场':'按'+job+'的')+handle+'算，'+(delta<0?'提前':'推后')+Math.abs(delta)+'天是本月几号？只填数字。','Counting '+Math.abs(delta)+' days '+(delta<0?'before':'after')+' the '+job+' '+handle+', what day of the month is that?');
  ask(1,timeQ,[day+delta],[0],delta<0?'relative-before':delta?'relative-after':'calendar');
  const aliasForm=V(2)%2;
  script[1]=pick([
    U(job+'的'+tool+'请交给'+mate+'保管，值班时大家叫这位「'+nickname+'」。',job+' assigned its '+tool+' to '+mate+', nicknamed '+nickname+'.'),
    U('「'+nickname+'」是'+mate+'的当班绰号。'+job+'把'+tool+'寄放给了这个人。',mate+' goes by '+nickname+' on duty and keeps the '+tool+' for '+job+'.')]);
  const alt2=aliasForm?U('请说出保管人的值班绰号。','Give the keeper’s nickname.'):U('登记的保管人叫什么？答本名。','Give the keeper’s real name.');
  ask(2,pick([
   U(job+'借的、'+desc+'的那件东西，'+alt2,'For '+job+', consider the item that '+desc+'. '+alt2),
   U('去'+job+'借东西，我要找'+desc+'的那件。'+alt2,'I need something that '+desc+' at '+job+'. '+alt2)]),[aliasForm?nickname:mate],[1],'paraphrased-function');
  const box=spatial(en,V(4),job,obj,code(),code(),rng);
  script[2]=box[0];script[10]=box[1]; ask(4,box[2],box[3],box[4],['current-slot','egocentric','moved-same-slot','reverse-index','spare-only','inverse-direction','removed','swap','containment','historical-slot'][V(4)]);
  // Each team has a local code and a distinct meaning restricted by a condition.
  script[3]=U(job+'的暗语「'+alias+'」白班指「'+label+'」，晚班才指「'+otherLabel+'」。',job+' uses '+alias+' for “'+label+'” on day shift, but “'+otherLabel+'” at night.');
  const termNight=V(5)%2===1,which=termNight?U('夜里','at night'):U('白天','on day shift');
  const termQ=V(5)<6?U(job+'的同事'+which+'说「'+alias+'」，照那边的约定是什么含义？只抄原短语。','At '+job+' '+which+', what does '+alias+' mean? Copy the original phrase.'):U('在'+job+'，'+which+'用「'+alias+'」提醒我，指的是什么事？只报约定的原短语。','Use the local sense of '+alias+' '+which+' in '+job+'. Give the exact phrase.');
  ask(5,termQ,[termNight?otherLabel:label],[3],termNight?'night-meaning':'day-meaning');
  const rel=V(3);
  script[5]=U('给「'+nickname+'」排班的是'+helper+'，'+newLead+'只做复核。','For '+nickname+', '+helper+' plans the shifts. '+newLead+' only reviews them.');
  const useWorker=rel%2===0;
  const question3=U((rel<4?job+'组保管'+tool+'的人':mate)+'，这位同事的排班由谁'+(useWorker?'安排':'复核')+'？只填姓名。','Who '+(useWorker?'schedules':'reviews the schedule for')+' '+(rel<4?'the keeper of the '+job+' '+tool:mate)+'? Name only.');
  ask(3,question3,[useWorker?helper:newLead],[1,5],useWorker?'alias-to-scheduler':'alias-to-reviewer');
  const qty=quantity(en,V(6),job,rng);
  script[6]=qty[0];script[11]=qty[1];ask(6,qty[2],qty[3],qty[4],['decrement','increment','multiply','tare','count-unknown','multiply-subtract','units','former-value','overwrite','capacity'][V(6)]);
  const change=V(7);
  script[7]=U(job+'的交接单'+pin+'，原定在'+old+'碰头，东西由'+mate+'签收。',job+' handoff slip '+pin+' lists '+old+' as the meeting place. '+mate+' signs for the goods.');
  const revision=[
   U('更正'+pin+'，碰头地点改为'+fresh+'，签收人照旧。','Correction for '+pin+': meet at '+fresh+' instead. Same recipient.'),
   U(job+'这边撤回原碰头地点，新的地方还没选。',job+' withdrew the meeting place. No replacement yet.'),
   U(job+'改在'+fresh+'碰头。后来这项新安排也撤回了，地点待定。',job+' switched to '+fresh+' for the meeting, then withdrew that plan too. Place undecided.'),
   U(job+'不采用'+fresh+'的提议，仍按原单上的地点碰头。',job+' rejected the proposal for '+fresh+'. Keep the original meeting place.'),
   U('交接单'+pin+'只把签收人改为'+newLead+'，碰头地点沿用。','Slip '+pin+' changes only the recipient to '+newLead+'. Location unchanged.'),
   U(job+'两份同级终稿的碰头地点分别写着'+fresh+'和'+other+'，无定论。','Two equally final '+job+' plans say '+fresh+' and '+other+'. Meeting place disputed.'),
   U('有人想让'+job+'换到'+decoy+'。最后确认碰头地点为'+fresh+'。','Someone suggested '+decoy+' for '+job+'. Final meeting place is '+fresh+'.'),
   U(job+'明确重新启用最初的碰头安排，地点不变。',job+' explicitly reinstated the original meeting place.'),
   U('关于'+job+'的交接，改到'+fresh+'碰头，同时签收人改成'+newLead+'。','For '+job+' meet at '+fresh+' instead and change recipient to '+newLead+'.'),
   U('单号'+pin+'取消原碰头地点，改在'+fresh+'。','Slip '+pin+' cancels the old meeting place and substitutes '+fresh+'.')
  ];
  const finalPlace=[fresh,'?','?',old,old,'?',fresh,old,fresh,fresh][change];
  const finalMate=[4,8].includes(change)?newLead:mate;
  script[12]=revision[change];
  const needsOld=[3,4,7].includes(change);
  const bySlip=[0,4,9].includes(change);
  const placeNeed=needsOld||bySlip?[7,12]:[12];
  const pickupQ=pick([
    U(job+'交接目前该去哪儿碰头？只报最终地点，不能确定写 ?。','Where is the current '+job+' handoff meeting? Give only the place or ? if unresolved.'),
    U('现在去接'+job+'的东西，最新有效的碰头地点是哪儿？没有定论写 ?。','What meeting place is currently valid for '+job+'? If undecided give ?.')]);
  ask(7,pickupQ,[finalPlace],placeNeed,['replace','withdraw','withdraw-twice','proposal','partial-edit','conflict','proposal-rejected','restore','two-edits','keyed-change'][change]);
  if(bySlip&&!needsOld)truth.at(-1).alternatives=[[ptr(0),ptr(12)]];
  const variant=V(9);
  // Bind three distinct roles in three sessions. Never equate a meeting point
  // with the current location of inventory or the shift-reviewer's identity.
  const contactName=lead;
  const want=variant%3;
  const who=want===1?U('最终签收人','final recipient'):U('联络人','contact');
  const finalWho=want===1?finalMate:contactName;
  const q9=want===2?
    U('接上'+job+'的交接进度，依次写联络人、最终签收人、现在的碰头地点。哪项未定就把该项写成 ?。','Resume the '+job+' handoff. Give contact, final recipient, then meeting place. Use ? for any unresolved field.'):
    U(pick(['接着办','续上前几次说的','继续跟进'])+job+'的交接，依次报'+who+'和当前碰头地点。地点未定就填 ?。','Continue the '+job+' handoff across shifts. Give the '+who+' and current meeting place, using ? if unresolved.');
  const links=new Set(placeNeed);
  if (bySlip && want===0 && !needsOld) links.delete(7); // Contact memo already supplies the slip id.
  if(want!==1)links.add(0);
  if(want!==0&&![4,8].includes(change))links.add(7);
  // A two-field edit might otherwise be answerable from the last frame alone.
  const directOnly=links.size===1;
  if(directOnly)links.add(0);
  const q9actual=directOnly?U('关于'+job+'的交接，依次给最初联络人、最终签收人和最新碰头地点，未定项填 ?。','For the '+job+' handoff give initial contact, final recipient and current meeting place, ? if undecided.'):q9;
  ask(9,q9actual,want===2||directOnly?[lead,finalMate,finalPlace]:[finalWho,finalPlace],[...links].sort((a,b)=>a-b),'handoff-'+(want===2||directOnly?'three':want===1?'recipient':'contact'));
  const firstCause=issues[t],secondCause=issues[10+t],between=mid[t],outcome=ends[t];
  const cv=V(8),mere=[1,6,9].includes(cv),revised=[2,4,7].includes(cv);
  script[8]=mere?U(job+'先出现'+firstCause+'，后来发生'+between+'。我们只知道先后，不知道两者是否有关。','At '+job+', '+firstCause+' preceded '+between+'. Their link remains unconfirmed.'):
   U(job+'的'+between+'由'+firstCause+'引起。','At '+job+', '+firstCause+' caused '+between+'.');
  script[13]=revised?
    U(job+'复盘推翻原先的起因。实际是'+secondCause+'引发'+between+'，这才使我们决定'+outcome+'。','The '+job+' review overrides the initial cause. '+secondCause+' led to '+between+' which forced us to '+outcome+'.'):
    U('因为'+between+'，'+job+'最终决定'+outcome+'。','Due to '+between+', '+job+' decided to '+outcome+'.');
  ask(8,U(job+'最终决定'+outcome+'，除直接诱因外，最上游已证实的起因是什么？只写原词，未确认填 ?。','What confirmed root cause, one step before the immediate trigger, led '+job+' to '+outcome+'? Exact phrase or ? if unconfirmed.'),[mere?'?':revised?secondCause:firstCause],revised?[13]:[8,13],mere?'precedence-only':revised?'cause-revised':'causal-chain');
  const subject=spec[t],paper=code(),parts=[code(),code(),code()],method=pick([U('称重','weighing'),U('照度测量','photometry'),U('声学扫描','acoustic profiling'),U('对照取样','control sampling')]);
  const detail=(2+int(45))+'.'+(1+int(9)),sampleSize=20+int(140);
  const section=[
   U('手稿'+paper+'，片号'+parts[0]+'。研究问题：'+subject+'的响应在不同条件下是否稳定。','Paper '+paper+', fragment '+parts[0]+'. Question: is the response of '+subject+' stable under different conditions?'),
   U(subject+'手稿'+paper+'片号'+parts[1]+'。方法是'+method+'，共纳入'+sampleSize+'份样本。','The '+subject+' manuscript '+paper+' fragment '+parts[1]+'. Method: '+method+' on '+sampleSize+' samples.'),
   U('片号'+parts[2]+'属于'+paper+'。测得响应均值为'+detail+'，仅适用于当前样本。','Fragment '+parts[2]+' of '+paper+'. The observed response averaged '+detail+' in this sample only.')
  ];
  const sequence=perm([0,1,2]);for(const [i,slot] of [4,9,14].entries())script[slot]=section[sequence[i]];
  const paperSubject=V(10)%2===0?subject:paper;
  const report=V(10)<5;
  ask(10,U('仅用记忆重拼'+paperSubject+'手稿，按问题、方法、结果给出三个片号，再写'+(report?'响应均值':'样本数')+'。','Reconstruct the '+paperSubject+' paper from memory. Give fragment codes for question, method, results in that order, then the '+(report?'mean response':'sample count')+'.'),[...parts,report?detail:String(sampleSize)],[4,9,14],report?'order-and-mean':'order-and-size');
  for(let i=0;i<15;i++){
    const shift=Math.floor(i/5)+1;
    const position=(i%5)*10+int(6);
    cards.push({id:ptr(i),scope,session:scope+'-s'+shift,text:script[i],phase:shift,position,random:int(1e6)});
  }
 }
 cards.sort((a,b)=>a.phase-b.phase||a.position-b.position||a.random-b.random);
 const docs=cards.map(({id,scope,session,text},i)=>({id,scope,session,text,order:i+1,timestamp:new Date(+eventDate+Math.floor(i/50)*86400000+i*60000).toISOString()}));
 for(const x of docs)assert(x.text&&x.text.length<=160,'record length');
 return {docs,questions:perm(asks),judge:truth};
}
export function generate({seed=SEED,rooms=100}={}){
 const data=Array.from({length:rooms},(_,i)=>fixture(seed,i));
 const docs=data.flatMap(d=>d.docs),questions=data.flatMap(d=>d.questions),judge=data.flatMap(d=>d.judge).sort((a,b)=>a.id<b.id?-1:1);
 const records=new Map(docs.map(d=>[d.id,d])),probes=new Map(questions.map(q=>[q.id,q]));
 assert.equal(records.size,rooms*150);assert.equal(probes.size,rooms*100);assert.equal(judge.length,probes.size);
 const sizes=labels.map((label,k)=>({id:'D'+String(k+1).padStart(2,'0'),label,n:0}));
 for(const q of judge){
   sizes[Number(q.dimension.slice(1))-1].n++;
   assert(q.required.length>=1&&q.required.length<=6);
   assert.equal(new Set(q.required).size,q.required.length);
   assert(q.required.every(x=>records.get(x).scope===probes.get(q.id)?.scope));
   if(q.dimension==='D09')assert(new Set(q.required.map(x=>records.get(x).session)).size>=2);
 }
 assert(sizes.every(q=>q.n===rooms*10));
 return {docs,questions,judge,sizes};
}
const lines=x=>x.map(d=>JSON.stringify(d)).join('\n')+'\n';
export function saveCorpus(target,opts={}){
 const {docs,questions,judge,sizes}=generate(opts);
 mkdirSync(target,{recursive:true});
 const information={protocol:PROTOCOL,seed:opts.seed||SEED,rooms:opts.rooms||100,history:docs.length,queries:questions.length,dimensions:sizes,hashes:{}};
 for(const [name,data] of Object.entries({documents:docs,queries:questions,judge})){
  const text=lines(data);information.hashes[name]=sha(text);
  writeFileSync(join(target,name+'.jsonl'),text,{flag:'wx'});
 }
 writeFileSync(join(target,'manifest.json'),JSON.stringify(information,null,2)+'\n',{flag:'wx'});
 return information;
}
if (process.argv[1] && resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 const out=process.argv[2];assert(out,'Provide a new output folder');
 console.log(JSON.stringify(saveCorpus(resolve(out))));
}
