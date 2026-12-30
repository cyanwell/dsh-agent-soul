// Final, post-freeze check. Small hand-written cases, unrelated to the
// benchmark templates. Only the set of required originals is evaluated.
import {run} from './holdout.mjs';
import {createHash} from 'node:crypto';
const rows=[
 ['zh','id','接着上次的猫砂试用，找谁领，带几袋，去哪里？','猫砂试用由裴佩登记。现场取货码 FC-823。','FC-823，东门自提柜放两袋就好。','FC-823 你拿三袋吧，地点没动。','FC-8230 预留的那箱安排退回。'],
 ['zh','alias','早前做木刻那件事继续吧，哪位师傅教，材料放哪儿，最后预算多少？','木刻课拜托了温老师，项目代号「木犀」。','「木犀」材料存在老剧场后台，预算六百。','「木犀」经费改为四百五，场地照旧。','“木樨”的木材进校了，一共花了一千。'],
 ['zh','loose','回到渡轮摆摊的事，摊位号、证件和最后的到场时间帮我接上。','渡轮摆摊的申请刚批了，给了我们四号位。','去渡轮摆摊记得带上身份证，早上六点就能进。','明天渡轮摆摊推迟半小时入场，其他不动。','上回渡轮摆摊没批，原本想订七号。'],
 ['zh','loose','帮我汇总社区电影夜，选哪块幕布，去哪个院子，谁保管钥匙？','社区电影夜定了旧礼堂，选灰幕。','社区电影夜挪到砖院，钥匙放在阿彤那边。','社区电影夜还是用白幕，砖院和钥匙那边都不用改了。','社区演讲活动订的白幕还没送到。'],
 ['zh','id','继续看看露营车的年检，谁开车，去哪，带什么？','露营车年检让唐叔去，预约编号 RV811。','RV811 在平湖站，带行驶证。','RV811 站点改到北港，证件不变。','RV811B 北港周日不开门。'],
 ['zh','no-shared-link','上次两份晚餐的单子，后来的补差价和改菜是给哪份的？','晚餐两单同时在订，周五和周六都准备了四人桌。','其中一份差价八十。','那份加菜，不放洋葱。','另一家店没接这笔单。'],
 ['zh','alias','接续排练厅预约，谁在跟，调音台放哪，开门时间改了吗？','排练厅预约找徐嘉，简称“蓝天”。','“蓝天”的门两点开，调音台放在窗下。','“蓝天”从三点半开始，设备照老样子。','蓝天广场有一场彩排。'],
 ['zh','loose','继续校对观鸟手册，谁画封面，印几份，送哪里？','观鸟手册的封面由颜可画。','观鸟手册请印七十份，送到南舍。','观鸟手册追加了十五份，地址没动。','观鸟队活动通知印一百份就好。'],
 ['zh','id','刚才聊的花圃改造，接着核一下苗木、数量和现在的收货人。','花圃改造选紫藤，单号 HZ-220。','HZ-220 要九株，麻烦付姨收一下。','HZ-220 改让小汪收，九株不变。','HZ-2204 的牵牛花退订了。'],
 ['zh','alias','前几次羊毛展的事，负责人、当天装车点和车牌是什么？','羊毛展请林桐负责，内部称作「隼鸟」。','「隼鸟」装车在市场西门，车牌是南临三号。','「隼鸟」换成南临四号车，装车点不换。','「隼马」不用派车了。'],
 ['zh','no-shared-link','接续一下，上次两个沙龙都约到周二了，后来哪个换到周三？','小提琴和大提琴沙龙碰巧都在下周二。','有一场得变更，老师请假。','已经和那边说好了，周三挪过去。','下周四的篆刻课正常。'],
 ['zh','loose','桥下书摊的事，接着说，谁守早班，进货几箱，遮阳篷什么颜色？','桥下书摊明早阿良值班，进三箱。','桥下书摊用米色的篷子，进货加到五箱。','桥下书摊最后换成蓝篷子了，其他安排没问题。','体育场旁的书摊也要蓝色。'],
 ['en','id','Continue our orchard visit. Who has the keys, where do we meet and at what time now?','Kaya has the orchard keys. Keep the visit slip OR-358.','For OR-358 meet outside the pharmacy at noon.','OR-358 starts at two instead. Venue unchanged.','OR-3582 meets in the lobby.'],
 ['en','alias','Pick up where we left off on the lantern parade. Which crew, collection point and battery size?','The north crew runs the lantern parade. Its codename is “Junco”.','For “Junco”, leave AA batteries at the fountain.','Make that AAA for “Junco”, same spot.','The junior crew calls its rehearsal “Juno”.'],
 ['en','loose','Resume the museum loan. Who signs, what must be packed and which door should we use?','Thomas will sign the museum loan. Pack both plates.','For the museum loan, use the west entrance and bring the bowl too.','The museum loan goes through the loading door now, same contents.','The theater loan needs the bowl.'],
 ['en','loose','Follow up on the school mural. Which class paints it, how long have they got and which wall now?','Class B is doing the school mural.','The school mural has six days on the east wall.','Move the school mural to the back wall. The deadline stays.','Class A paints the theatre sign.'],
 ['en','no-shared-link','Last time we had two shuttle buses. Which one is now departing early?','The lake and ridge shuttles both leave at eight.','They said one of those should set off early.','The driver just texted that the new time is seven.','The concert bus will leave later.'],
 ['en','id','Carry on with the microphone hire. Who booked, which size and what total?','Mika booked the microphone hire on HIRE619.','HIRE619, small size, total sixty.','HIRE619 now costs seventy. Keep the small ones.','HIRE619X was cancelled.'],
 ['en','alias','Resume the seed exchange. Who labels packets, which tray and how many envelopes?','Rafa labels the seed exchange packets. It is called “Sunup”.','“Sunup” gets tray eight with nine envelopes.','There will be twelve envelopes for “Sunup”. Same tray.','“Sunset” gets twenty envelopes.'],
 ['en','id','Follow up on the violin repair. Whose instrument, which shop and what final fee?','Sasha brought the violin for repair. Ticket VIO-774.','VIO-774 was left at Oaks, quote 90.','The fee on VIO-774 is down to 65, no shop change.','VIO-7741 goes to Lyons.'],
 ['en','loose','Continue the reading circle plans. Who leads, how many chairs and which room?','Rumi leads the reading circle now.','For the reading circle put twelve chairs in room five.','The reading circle moved to room eight. Take the same chairs.','The choir needs twelve stands.'],
 ['en','no-shared-link','Resume the two gallery tours. Which one changed guides?','Oak Gallery and Port Gallery have tours on Sunday.','One of those bookings has a new guide.','They told us that guide is named Priya.','The garden guide is Simon.'],
 ['en','alias','Continue the shelter fundraiser. Who collects, which bank and when is the deposit?','Leah collects for the shelter fundraiser, known as “Gale”.','“Gale” deposits go to Lotus Bank on Fridays.','Move the “Gale” deposit to Monday, same bank.','The account for “Gala” was closed.'],
 ['en','loose','Last time we discussed the ferry picnic. Who cooks, what dessert and how many plates?','Noah cooks for the ferry picnic.','Pack eight plates and apple pie for the ferry picnic.','At the ferry picnic we need ten plates now, the dessert stays.','A lunch on the other ferry needs ten bowls.']
];
const hash=v=>createHash('sha256').update(v).digest('hex').slice(0,18);
function episode(reverse){
 const scope=hash('panel:'+reverse);
 const session=[[],[],[]],queries=[],answers={};
 const add=(n,text)=>{
  const id=hash(scope+'#'+n+'#'+session[n].length);
  session[n].push({id,text});return id;
 };
 for(const [i,[language,mode,query,a,b,c,clue]] of rows.entries()){
  const id=hash('private synthetic'+scope+i);
  const parents=[add(0,a),add(1,b),add(2,c)];
  const clash=add(i%3,clue);
  queries.push({id,query,scope});
  answers[id]={language,mode,first:parents[0],parents,clash,answerable:mode!=='no-shared-link'};
 }
 const docs=[];
 for(const [n,bucket] of session.entries()){
  while(bucket.length<50)add(n,(n%2?'Library maintenance log ':'器材检修表已归档 ')+(n*100+bucket.length));
  if(reverse)bucket.reverse();
  for(let i=0;i<50;i++){
    const v=bucket[(i*17+9)%50],order=docs.length+1;
    docs.push({...v,scope,order,session:scope+'-'+n,timestamp:new Date(Date.UTC(2039,2,1+n,8,i)).toISOString()});
  }
 }
 return {docs,queries,answers};
}
// Same 24 questions twice, original and reversed within-session positions.
// Report separately. They are paired, not 48 independent observations.
await run(process.argv.slice(2),[episode(false),episode(true)],['benchmarks/decathlon/season2/field-check.mjs']);
