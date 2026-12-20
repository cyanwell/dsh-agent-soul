// An orientation test for binary relations. Parsing an edge never grants
// evidence. We may only reopen an automatic excerpt on an explicit reversal.
// Direct and inverse forms use one argument order, including passive voice.
const lexicon=[
  ['purchase','acquir(?:e|ed|es)|buy|bought|buys','acquired by|bought by'],
  ['employ','employ(?:s|ed)?|hir(?:e|es|ed)','employed by|hired by|works? for'],
  ['create','found(?:ed|s)|establish(?:ed|es)?|buil[td]s?|created?|creates','founded by|established by|built by|created by'],
  ['write','write|writes|wrote|authored','written by|authored by'],
  ['lead','lead|leads|led|heads|manages|managed','led by|headed by|managed by'],
  ['successor','succeed(?:s|ed)?|follow(?:s|ed)?|replace(?:s|d)?|preceded by','succeeded by|followed by|replaced by|preced(?:e|es|ed)'],
  ['contain','contain(?:s|ed)?|include(?:s|d)?|encompass(?:es|ed)?','(?:a |an )?(?:member|part|portion|component|subset|subdivision) of|belongs? to|included in|contained in'],
  ['inside','located (?:in|within)|situated (?:in|within)|lies? (?:in|within)|is (?:in|within)|are (?:in|within)','is home to'],
  ['cause','caused?|causes|leads? to|led to|results? in|resulted in|triggers?|triggered','caused by|results? from|resulted from|triggered by|due to'],
  ['help','helps?|helped|assisted|assists','helped by|assisted by'],
  ['transfer','(?:issued|sent|gave|delivered|donated|granted) [^,.!?;:]+? to','(?:received|obtained|accepted) [^,.!?;:]+? from'],
  ['size','(?:larger|bigger) than','smaller than'],
  ['height','(?:taller|higher) than','(?:shorter|lower) than'],
  ['distance','(?:farther|further|longer) than','(?:nearer|closer|shorter) than'],
  ['age','older than','younger than'],
  ['count','(?:greater|more)(?: [a-z-]+){0,3} than','(?:less|fewer)(?: [a-z-]+){0,3} than'],
  ['speed','faster than','slower than'],
].map(([relation,direct,inverse])=>({relation,
  pattern:new RegExp('\\b(?:('+inverse+')|('+direct+'))\\b','iu'),
}));
const comparable=new Set(['size','height','distance','age','count','speed']);
const ignore=/^(?:when|why|who|where|whom|what|which|how|whose|a|an|the|are|was|were|is|has|did|do|can|does|by|during|in|for|to|on|of|at|as|then|it|they|he|she|there|before|after|from|this|that|and|but|or|another|some|among|all)$/iu;
const words=s=>s.toLowerCase().match(/[\p{L}\d'-]+/gu)??[];
const fold=s=>words(s).join(' ');
const has=(text,phrase)=>(' '+fold(text)+' ').includes(' '+phrase+' ');
function anchors(raw) {
  const names=[];
  let current=[];
  function finish(){
    if(current.length)names.push(current.join(' ').toLowerCase());
    current=[];
  }
  for(const w of raw.match(/[\p{L}\d'-]+/gu)??[]){
    if(/^\p{Lu}/u.test(w)&&!ignore.test(w))current.push(w);
    else finish();
  }
  finish();
  return names;
}
function English(row,entry,question) {
  const m=entry.pattern.exec(row);
  if(!m)return null;
  const left=row.slice(0,m.index).trim(),right=row.slice(m.index+m[0].length).trim();
  if(!question&&(!right||!left||/[,;:()]/u.test(left)||!words(left).some(t=>!ignore.test(t))))return null;
  if(question&&!m[1]&&/(?:ed|ought|uilt)$/u.test(m[0])&&/\b(?:was|were|is|are|been)\b/iu.test(left)&&
    !/[\p{L}\d]/u.test(right))return [right,left];
  if(!m[1]&&/(?:ed|ought|uilt)$/u.test(m[0])&&/\b(?:been|being|is|are|was|were|be)\s*(?:also|first|later|then)?$/iu.test(left))return null;
  if(entry.pattern.test(right))return null;
  return m[1]?[right,left]:[left,right];
}
function chinese(row) {
  const passive=/^([^。！？?，,]{1,36}?)被([^。！？?，,]{1,36}?)(收购|聘用|管理|创建|替代|引起|导致|帮助)(?:了)?$/u.exec(row);
  if(passive)return {relation:passive[3],sides:[passive[2],passive[1]]};
  const m=/^([^。！？?，,]{1,36}?)(属于|包含|收购|聘用|管理|创建|替代|引起|导致|帮助)(?:了)?([^。！？?，,]{1,36})$/u.exec(row);
  if(!m)return null;
  if(m[2]==='属于')return {relation:'包含',sides:[m[3],m[1]]};
  return {relation:m[2],sides:[m[1],m[3]]};
}
const split=s=>s.split(/[。！？?;；!]|(?<!\b[A-Z])\.\s+|,\s+(?:but|whereas|although)\s+/iu,256)
  .map(x=>x.trim().replace(/[.。]$/u,'')).filter(Boolean);

export function relationQuestion(raw,isChinese) {
  if(isChinese){
    const frame=chinese(raw.replace(/[?？]$/u,''));
    if(!frame)return null;
    const side=frame.sides.findIndex(x=>/谁|什么|哪/u.test(x));
    const anchor=frame.sides[1-side];
    if(side<0||anchor.length<2||/谁|什么|哪|被|曾经|目前|所|如何/u.test(anchor))return null;
    return {zh:true,relation:frame.relation,side:1-side,anchor};
  }
  if(/\bhow (?:many|long|much|often)\b/iu.test(raw))return null;
  const names=anchors(raw);
  if(!names.length)return null;
  for(const entry of lexicon){
    const sides=English(raw.toLowerCase(),entry,true);
    if(!sides)continue;
    const fixed=names.flatMap(anchor=>{
      const a=has(sides[0],anchor),b=has(sides[1],anchor);
      return a===b?[]:[{anchor,side:a?0:1}];
    });
    if(fixed.length===1)return {entry,...fixed[0],comparable:comparable.has(entry.relation)};
  }
  return null;
}

export function reversedRelation(frame,source){
  if(!frame)return false;
  let opposed=false;
  for(const row of split(source)){
    let sides;
    if(frame.zh){
      const edge=chinese(row);
      if(edge?.relation!==frame.relation)continue;
      sides=edge.sides.map(x=>x===frame.anchor);
    }else{
      const args=English(row.toLowerCase(),frame.entry,false);
      if(!args){
        // Elliptical second comparisons may invert the roles again.
        if(frame.comparable && /\b(?:higher|lower|longer|shorter|larger|smaller|less|more|bigger|taller|younger|older|fewer|faster|slower)\b/iu.test(row))return false;
        continue;
      }
      sides=args.map(x=>has(x,frame.anchor));
    }
    if(sides[frame.side])return false;
    if(sides[1-frame.side]&&!/\b(?:it|he|she|they|not|never|neither|except)\b|不|没|未|它们|他们/iu.test(row))opposed=true;
  }
  return opposed;
}
