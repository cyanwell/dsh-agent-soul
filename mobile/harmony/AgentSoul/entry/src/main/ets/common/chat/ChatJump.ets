// 别的页面让对话页打开某个会话（并滚到某一帧）：记忆页、检索页、体检页里门牌抽屉的「到对话里看」用。
// 用法：调用方先切到底栏「对话」，再调 requestChatOpen(会话 id, 帧号)；帧号不知道就传 -1（只打开会话）。
// 对话页（ChatView）用 @StorageProp('chatOpenRequest') + @Watch 接住：打开那个会话，命中的帧不在已加载的页里就往前翻（最多 5 页）再滚过去。
// 每次请求都带一个递增的序号，同一个会话连点两次也会再跳一次。对话页还没起来时收到的请求，等它第一次打开会话时照办。
export const CHAT_OPEN_REQUEST_KEY: string = 'chatOpenRequest';

let requestSeq: number = 0;

/** 一次「打开会话」请求。 */
export class ChatOpenRequest {
  sessionId: string;
  /** 门牌指的第一帧；不知道是 -1。 */
  seq: number;

  constructor(sessionId: string, seq: number) {
    this.sessionId = sessionId;
    this.seq = seq;
  }
}

/** 让对话页打开这个会话（seq ≥ 0 时滚到那一帧）。调用方自己负责切到「对话」那一页。 */
export function requestChatOpen(sessionId: string, seq: number): void {
  if (sessionId.trim().length === 0) {
    return;
  }
  requestSeq += 1;
  AppStorage.setOrCreate<string>(CHAT_OPEN_REQUEST_KEY, `${requestSeq}\n${sessionId.trim()}\n${seq >= 0 ? seq : -1}`);
}

/** 拆开 AppStorage 里的请求；空串或格式不对返回 null。 */
export function parseChatOpen(raw: string): ChatOpenRequest | null {
  const parts = raw.split('\n');
  if (parts.length < 3 || parts[1].length === 0) {
    return null;
  }
  const seq = parseInt(parts[2], 10);
  return new ChatOpenRequest(parts[1], Number.isNaN(seq) ? -1 : seq);
}
