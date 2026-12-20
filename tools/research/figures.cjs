// Vector artwork and figures are generated locally. Every chart includes text.
const series=(n,f)=>Array.from({length:n},(_,i)=>f(i)).join('');
const fmt=x=>(+x).toFixed(2);
const mark=(x,y,r,c)=>'<circle cx="'+fmt(x)+'" cy="'+fmt(y)+'" r="'+r+'" fill="'+c+'"/>';
function sky(){
  const rings=series(44,i=>{
    const a=(i-20)*1.4;
    return '<ellipse cx="748" cy="431" rx="'+(191+i*5.8)+'" ry="'+(73+i*3.3)+'" fill="none" stroke="url(#orbit)" stroke-width="'+(i%9===0?1.85:.74)+'" opacity="'+(.34+.25*Math.sin(i*.25))+'" transform="rotate('+(-30+a)+' 748 431)"/>';
  });
  const dots=series(156,i=>{
    const a=i*2.39996323, k=480*Math.sqrt((i+.6)/156);
    return mark(750+k*Math.cos(a),400+.88*k*Math.sin(a),i%9?1:2,i%14?'#a4d4ff':'#fff');
  });
  const tides=series(35,i=>'<path d="M-50 '+(740+i*3)+' C295 '+(540+i*6)+' 605 '+(930+i*4)+' 1290 '+(330+i*12)+'" fill="none" stroke="url(#orbit)" stroke-width="1.1" opacity=".27"/>');
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 880" preserveAspectRatio="xMidYMid meet">'+
  '<defs><linearGradient id="orbit" x2="95%" y2="40%"><stop stop-color="#4f71dc"/><stop offset=".55" stop-color="#66faef"/><stop offset="1" stop-color="#e0e2ff"/></linearGradient>'+
  '<radialGradient id="halo"><stop stop-color="#44ceff" stop-opacity=".36"/><stop offset="1" stop-color="#4c56e5" stop-opacity="0"/></radialGradient>'+
  '<radialGradient id="moon" cx="26%" cy="13%" r="80%"><stop stop-color="#f4ffff"/><stop offset=".42" stop-color="#9dedff"/><stop offset=".81" stop-color="#6c8cfb"/><stop offset="1" stop-color="#303baf"/></radialGradient>'+
  '<mask id="phase"><rect width="1200" height="880" fill="white"/><circle cx="815" cy="365" r="148" fill="black"/></mask></defs>'+
  '<circle cx="752" cy="414" r="441" fill="url(#halo)"/><g opacity=".50">'+dots+'</g>'+rings+
  '<circle cx="756" cy="415" r="150" stroke="#c5f8ff" opacity=".45" stroke-width=".75" fill="none"/>'+
  '<circle cx="756" cy="415" r="149" fill="url(#moon)" mask="url(#phase)"/>'+
  '<path d="M803 192v74m-37-37h74m-49-12 24 24m-24 0 24-24" stroke="white" stroke-width="1.2"/>'+
  '<path d="M803 199l5 25 25 5-25 4-5 26-5-26-25-4 25-5Z" fill="white"/>'+
  mark(994,509,6,'#68fff2')+mark(802,229,3,'#fff')+mark(563,569,3,'#fff')+tides+'</svg>';
}
function slider(id,text,min,max,v,step=1){
 return '<label>'+text+' <output id="'+id+'-value">'+v+'</output><input type="range" min="'+min+'" max="'+max+'" value="'+v+'" step="'+step+'" id="'+id+'"></label>';
}
function bars(rows){
  return '<div class="bars">'+rows.map(([label,v,value,shade=''])=>'<div class="barrow '+shade+'"><span>'+label+'</span><div><i style="width:'+v+'%"></i></div><b>'+value+'</b></div>').join('')+'</div>';
}
function chain(steps){
 return '<div class="flow">'+steps.map(([a,b],i)=>'<div><small>0'+(i+1)+'</small><b>'+a+'</b><span>'+b+'</span></div>').join('')+'</div>';
}
function chart(key){
 let body,cap,number;
 switch(key){
 case 'flow':
   number=1;cap='从来源到行动，任一步都可能丢掉必要区别。';
   body=chain([['原件','谁说过'],['关系','何时成立'],['交接','保住什么'],['效果','改变了什么']]);break;
 case 'lineage':
   number=2;cap='旧身份一经退役，撤回后继者也不会自动恢复旧效力。';
   body=chain([['A · 北厅','有效'],['B · 南厅','明确更正 A'],['撤回 B','现行地点待核'],['C · 北厅','须有新决定']]);break;
 case 'loss':
   number=3;cap='稀有约束的权重为 1%。拖动滑块可复算最坏单项损失。';
   body='<div class="lab">'+slider('retain','平均保留率（%）',97,100,99,.01)+'<div><span>单项损失上界</span><b id="lost">100%</b></div></div>';break;
 case 'separation':
   number=4;cap='四个可能世界，五对不同答案。先查生效状态可以排除更多分歧。';
   body=bars([['拍照通知',0,'0 / 5'],['原单方向',60,'3 / 5'],['生效回执',80,'4 / 5','violet'],['两者齐备',100,'5 / 5']]);break;
 case 'credit':
   number=5;cap='对“证据足够直接作答”的贡献。三份材料共同分摊一次成功。';
   body='<div class="shares"><div>方向 b<br><b>1/6</b></div><div>状态 c<br><b>1/6</b></div><div>独立完整凭据 d<br><b>2/3</b></div></div>';break;
 case 'weights':
   number=6;cap='按需读取成本 4，预取成本 1。采用 1 − 成本 / 4 为单次效用，学习率取 ln 2，初始各半。';
   body='<div class="lab">'+slider('needs','八次独立机会中的实际需求',0,8,3)+'<div><span>提前准备策略的份额</span><b id="warm">66.7%</b></div></div>';break;
 case 'bounds':
   number=7;cap='同一人群中，达标率可识别时的受益比例范围。它不说明某个人是否遗忘。';
   body='<div class="lab double">'+slider('internal','仅内部准备（%）',0,100,25)+slider('reminded','具体提醒（%）',0,100,60)+'<div><span>受益比例范围</span><b id="benefit">35% – 60%</b></div></div>';break;
 case 'cold':
   number=8;cap='假设一万组资料，每轮检查十组。静态轮转在第一千轮达到全覆盖。';
   body='<div class="lab">'+slider('cycles','内部复核轮数',0,3000,1000)+'<div><span>随机抽查覆盖概率</span><b id="prob">63.23%</b></div></div>';break;
 case 'delivery':
   number=9;cap='“送进上下文”与“用户看到了”之间仍有独立的交付步骤。';
   body=chain([['召回','获得候选'],['预备','送进上下文'],['呈现','实际可见'],['进展','核实任务结果']]);break;
 case 'audit':
   number=10;cap='相同段落与预算。通用补片增加了六次参考片段覆盖，同时增加七次无答案正文暴露。';
   body=bars([['可答 · 基线',31.43,'31.4%'],['可答 · 补片',35.71,'35.7%'],['缺答 · 基线',55,'55.0%','violet'],['缺答 · 补片',60,'60.0%','violet']]);break;
 case 'binding':
   number=11;cap='同样的两个名字和一个动词，反转边的两个端点就改变了答案资格。';
   body=chain([['问题','谁收购海庭'],['原文甲','林舟 → 海庭'],['原文乙','海庭 → 林舟'],['判断','乙需核查方向']]);break;
 case 'bridge':
   number=12;cap='谁给画册绘制了插图？切换前段可见的句子。两种情况下，被截掉的后文相同。';
   body='<div class="bridge-demo"><div class="choose-frame" role="group" aria-label="选择可见片段">'+
     '<button type="button" aria-pressed="true" id="linked">有人名</button><button type="button" aria-pressed="false" id="separate">无人名</button></div>'+
     '<div class="sample-rows"><span>摘录</span><b id="excerpt-text">林岚保管着画笔。</b>'+
     '<span>后文</span><b>林岚给画册绘制了插图。</b></div>'+
     '<div id="link-result" aria-live="polite">两个句子都提到“林岚”，可以沿姓名回读。仅凭摘录仍不能断言由谁绘制。</div>'+
     '<div class="paper-only">若摘录是“画笔平放在桌上”，两个句子之间缺少独立联系。需打开原文核对。</div></div>';break;
 case 'auditflags':
   number=13;cap='保真回放的 77 次缺答正文。横条表示同一分母下的构成，待核实的片段仍计入送达。';
   body=bars([['送达正文',100,'77'],['其中有提示',100*20/77,'20'],['其中无提示',100*57/77,'57','violet']]);break;
 default: throw Error('unknown chart '+key);
 }
 return '<figure data-chart="'+key+'">'+body+'<figcaption><b>图 '+String(number).padStart(2,'0')+'</b> '+cap+'</figcaption></figure>';
}
module.exports={sky,chart};
