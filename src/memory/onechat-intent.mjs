// Shared with Android through tools/wanwo/sync.mjs. These rules describe a
// change of destination, never the truth or polarity of the topic contents.
// A route veto must not turn into an automatic send, even to a new transcript.
export const freshTopic = /^(?:(?:请|帮我|麻烦|现在|我们|咱们)\s*){0,3}(?:新(?:话题|会话|对话|聊天)|另(?:外)?一件事|另(?:外)?一?[个条段场](?:话题|会话|对话|聊天)|(?:换|另开|新开|新建|创建|打开|开)(?:一?[个条段场]|到)?新?(?:的)?(?:话题|会话|对话|聊天)|(?:start\s+|open\s+|create\s+)?(?:a\s+)?new\s+(?:topic|thread|conversation|chat))(?=$|[\s,.:;!?、。…])/iu;
export const routingPause = /(?:别|不(?:要|再|用|想|必)?|暂停|停止|跳过|避免|禁止|结束)(?:再|想|先|接着|继续|往下|直接|自动|接续|立刻|去){0,3}(?:聊|谈|讨论|说起|提(?!取|交|供|醒|示|升|出)|接着|继续|回复|转到|发到|发给|发送|切换|切到|进入|放进|接入|关联|写入|同步到|用这个话题)|(?:别|不要|不想|禁止|请勿|停止)(?:再|自动)?(?:向|往|将|把)[^。!?\n]{1,64}(?:发(?:给|到|送)|接(?:到|入)|写入|并入|放(?:到|进)|归入|转入|同步到|关联)|(?:话题|对话|会话|聊天|这件事|这个|先|暂时)(?:就|先|暂时)?(?:放一放|放下|搁置|暂停|到此为止|以后再说)|(?:don't|don’t|do\s+not|not|stop|avoid|never)\s+(?:send|route|put|talk|discuss|resume|continue|mention|switch|post|reopen|forward|write|open)|(?:换个话题|另开(?:一?个)?(?:新)?话题|换到别的会话)/iu;

export function topicAction(text) {
  const input=String(text??'').normalize('NFKC').trim();
  if(freshTopic.test(input))return 'new';
  if(routingPause.test(input))return 'confirm';
  return 'match';
}
// A topic title is an address, not a fact. Inspect the words governing the
// address separately from the content that follows its delimiter.
export const excludedBeforeTitle = /(?:不是(?:在说|在聊|在谈|说的|指的|关于|这个|说|指|要|选)?|不(?:涉及|包括|选择|需要|要|指)|并非|跳过|忽略|排除|别选|无需|放弃|(?:not|except|skip|exclude|ignore|excluding)\s+(?:the\s+)?(?:topic\s+)?)\s*["'“‘「《【(\[]?\s*$/iu;
export const addressSeparator = /^[\s,:;.!?、。…]/u;

export function titleUse(input,title) {
  if(title.length<2)return 'absent';
  let start=input.indexOf(title);
  if(start<0)return 'absent';
  const addressed=start===0&&(title.length===input.length||addressSeparator.test(input.slice(title.length)));
  for(let count=0;start>=0;count++){
    if(count>=4||excludedBeforeTitle.test(input.slice(Math.max(0,start-96),start)))return 'exclude';
    start=input.indexOf(title,start+title.length);
  }
  return addressed?'address':'mention';
}
