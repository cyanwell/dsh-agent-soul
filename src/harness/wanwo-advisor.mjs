// Local Wanwo workbench. Curated, task-relevant checks, no access to global
// private history, no model traffic and no authority to send or start work.
import {readFileSync} from 'node:fs';
import {planWork, inspectStep} from './wanwo-workflow.mjs';
const cards=JSON.parse(readFileSync(new URL('./wanwo-cards.json',import.meta.url),'utf8')).cards;
const dimensions=[
  {id:'goal',title:'结果',choices:['先说明可复核的结论和差距。','先验证最小可用流程。']},
  {id:'scope',title:'边界',choices:['只分析现状，暂不改动。','保留无关改动与原始资料。']},
  {id:'verify',title:'验收',choices:['在同样的条件下复测并列出实际结果。','给出正常、边界和失败场景的证据。']},
];

function chooseCards(input,preferred){
  const raw=input.normalize('NFKC').toLowerCase();
  return cards.map(card=>{
    const matched=card.keywords.filter(k=>raw.includes(k));
    return {card,weight:matched.length?matched.length*4+(preferred.includes(card.domain)?2:0):0};
  }).filter(x=>x.weight>0).sort((a,b)=>b.weight-a.weight||a.card.id.localeCompare(b.card.id))
    .slice(0,4).map(({card})=>({id:card.id,domain:card.domain,label:card.label,check:card.check}));
}

const rules=[
  ['live2d','角色与绑定',/live2d|立绘|骨骼|表情|角色绑定/iu,'用相同镜头对比静止、转头和眨眼时的轮廓与关节。','比较原画和动作帧，标出仍有遮挡或接缝的位置。'],
  ['3d_shader','实时图形',/3d|shader|glsl|webgl|材质|折射|着色器/iu,'分开记录画质、帧时间和资源占用，覆盖高低画质。','同一镜头下记录帧时间、显存和低功耗回退效果。'],
  ['ui_design','界面设计',/界面|预设|布局|主题|壁纸|动画|动效|前端|组件|可访问|ui\b|ux\b|css|交互/iu,'分别说明预设、主题、壁纸影响哪些内容，核对窄屏、键盘和减少动效。','实际切换主题和布局，检查焦点、文字可读性与草稿保留。'],
  ['agi_rsi','记忆与评估',/记忆|换气|因果|证据|e(?:cho|val)\b|rsi|上下文|召回|评测/iu,'区分找回原文、足以作答和最终答对。保留失败、冲突、误送与正常召回的对照。','复核原话、撤回与缺答情况，再报告跨会话变化。'],
  ['science_xrd','科研验证',/xrd|晶体|衍射|文献|科研|论文|误差|拟合|数据集/iu,'先核对样本来源、单位与假设，再用独立样本检查误差和反例。','列出数据来源、拟合残差、基线和无法解释的样本。'],
  ['agy_plugin','扩展与宿主',/插件|扩展|反重力|antigravity|\bmcp\b|插件商店/iu,'核对宿主提供的真实接口、权限、安装和卸载路径。','在空白配置下检查加载、调用、断开和恢复。'],
  ['backend_cf','服务与接口',/服务端|后端|接口|网关|\bapi\b|worker|cloudflare|数据库|sqlite|路由/iu,'列出输入契约、失败响应和兼容边界，验证重复请求不会重复写入。','核对一次成功、一次失败、一次重复请求和恢复结果。'],
  ['creative_media','创作与制作',/视频|运镜|分镜|音乐|配色|创作|插画|调色|壁纸|剪辑/iu,'对齐主体、镜头或段落节奏，先看代表性样例，再检查最终规格。','检查在最终输出尺寸下的层次、节奏和可读性。'],
  ['ops_perf','性能与运维',/延迟|性能|吞吐|占用|超时|内存|卡顿|部署|运维|并发|p95|fps|cpu|gpu/iu,'记录设备、负载、样本量和冷热状态，按相同条件比较耗时与资源峰值。','复测冷启动、稳态和繁忙分布，解释仍然存在的瓶颈。'],
  ['general_vibe','通用任务',/开发|修复|改进|计划|梳理|审计|写|做|build|fix|design|audit|implement|review|research/iu,'保留原始约束。把目标、下一步、产物和验证依据分开，未知信息明确标注。','核对已完成、未验证与下一步需要的输入。']
];

const zh=s=>/\p{Script=Han}/u.test(s);
const noExecution=s=>/(?:先不|暂不|别|不要|只读|不急|不用|等我).{0,16}(?:改|动|写|做|开发|执行|发布|上线)|(?:只|仅)(?:分析|讨论|研究|推演|审计|看看|给方案)|do not (?:change|write|edit|run)|read[- ]only/iu.test(s);
const intimate=s=>/^(?:(?:晚安|早安|早上好|谢谢|你好|辛苦了|好的|嗯嗯|哈哈|hi|hello|thanks|ok|bye)[\s呀喵啦哦～~。！!❤💙，,]*)+$/iu.test(s);
const tag='【万我建议】';
export function buildAdvisor(draft,{mode='balanced'}={}) {
  const original=String(draft??'');
  const raw=original.trim();
  const local=zh(raw);
  const input=raw.split(tag)[0].split('[Wanwo suggestions]')[0].trim();
  const planOnly=noExecution(input);
  const direct=rules.filter(([, ,re])=>re.test(input));
  const matches=direct.slice();
  const related=chooseCards(input,direct.map(row=>row[0]));
  if(!direct.length&&related.length){
    const owner=rules.find(([id])=>id===related[0].domain);
    if(owner)matches.push(owner);
  }
  const suitable=!!input&&!intimate(input)&&!!matches.length;
  const selected=(matches.length?matches:[rules.at(-1)]).slice(0,2);
  const main=selected[0];
  const design=selected.some(r=>['live2d','3d_shader','ui_design','creative_media'].includes(r[0]));
  const plan=planWork(input,{design});
  const steps=plan.steps.filter(s=>['E02','E03','E06','E07','R06','R13'].includes(s.id));
  const checks=(matches.length?matches:[main]).filter((r,i)=>i===0||r[0]!=='general_vibe').slice(0,2);
  const used=checks.map(r=>related.find(c=>c.domain===r[0])?.check||r[3]);
  const choices=dimensions.map(group=>({...group,
    choices:group.id==='goal'&&planOnly?[group.choices[0]]:group.choices.slice()}));
  const guide=local?[
    tag,
    planOnly?'只分析和列出可核实的方案，保留原文的停止边界。':'按原始范围推进，缺少必要信息时先标明，不擅自补造约束。',
    ...used,
    ...(mode==='compact'?[]:['交付时区分已验证结果、未解决项和下一步。'])
  ]:[
    '[Wanwo suggestions]',
    planOnly?'Keep this read-only. Explain the evidence, alternatives and unresolved questions.':'Preserve the original scope. Separate findings, changes and verification.',
    ...(mode==='compact'?[]:['State assumptions and report remaining uncertainty.']),
  ];
  // Never strip an original prefix/suffix or repeatedly rewrite a suggestion.
  const enhanced=!suitable||input!==raw?original:original+'\n\n'+guide.join('\n');
  return {
    local:true,suitable,planOnly,enhanced,
    domains:checks.map(([id,label])=>({id,label})),checks:used,
    suggestions:suitable&&local?related:[],dimensions:suitable&&local?choices:[],
    predictions:suitable?[local?main[4]:'Check the outcome against the original requirements.']:[],
    steps:steps.map(s=>inspectStep(s.id)).map(s=>({id:s.id,title:s.title})),
    roles:plan.roles,methods:plan.methods,modules:plan.modules,grantsPermission:false,
  };
}

export function predictLocally(turns) {
  const latest=turns?.findLast(x=>x.role==='user'&&x.text);
  if(!latest)return '';
  const advice=buildAdvisor(latest.text,{mode:'compact'});
  if(!advice.suitable)return '';
  if(advice.planOnly)return zh(latest.text)?'先复核假设与证据，列出还不能确定的部分。':'Check the evidence and uncertainties without making changes.';
  const suggestion=advice.suggestions[0]?.check||advice.predictions[0]||'';
  if(!suggestion||latest.text.includes(suggestion))return '';
  return suggestion;
}
