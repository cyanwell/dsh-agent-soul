/*
 * 灵境的本机偏好：只存手机本地，不和电脑端同步。照安卓 ui/stage/StagePrefs.kt 翻译。
 * - companionInChat：对话页显示伴随灵境，默认开。入口在「外观」页（CompanionSettingCard）。
 * - companionExpanded：伴随条展开成小舞台，默认收起；用户展开过就记住。
 *
 * 和 Kotlin 不一样的地方：
 * - 存储：安卓 SharedPreferences（文件 "stage"）；这里用 AppStorage + PersistentStorage 落盘（同鸿蒙其他偏好：主题、步数档），
 *   键名和安卓一致：companion_in_chat、companion_expanded。界面可以直接 @StorageLink / @StorageProp 这两个键，
 *   也可以用 StagePrefs.get().state() 读、setXxx 写。
 * - Kotlin 的 StateFlow<StageUiPrefs> 改成 state() 现读 + subscribe 回调。
 * - StagePrefs.get() 不要 Context；第一次调用时登记落盘（PersistentStorage 要在 UI 起来以后调，比如 aboutToAppear 里，
 *   或者在 pages/Index.ets 模块顶层调 persistStagePrefs()）。
 */

/** 安卓 StageUiPrefs。 */
export class StageUiPrefs {
  readonly companionInChat: boolean;
  readonly companionExpanded: boolean;

  constructor(companionInChat: boolean = true, companionExpanded: boolean = false) {
    this.companionInChat = companionInChat;
    this.companionExpanded = companionExpanded;
  }
}

/** AppStorage / PersistentStorage 的键（同安卓 SharedPreferences 的键）。 */
export const STAGE_PREFS_K_IN_CHAT: string = 'companion_in_chat';
export const STAGE_PREFS_K_EXPANDED: string = 'companion_expanded';

let stagePrefsPersisted: boolean = false;

/** 登记要落盘的两个键（可以重复调，只登记一次）。 */
export function persistStagePrefs(): void {
  if (stagePrefsPersisted) {
    return;
  }
  stagePrefsPersisted = true;
  PersistentStorage.persistProp(STAGE_PREFS_K_IN_CHAT, true);
  PersistentStorage.persistProp(STAGE_PREFS_K_EXPANDED, false);
}

export class StagePrefs {
  /** 安卓 SharedPreferences 的文件名（这里只作记录）。 */
  static readonly FILE: string = 'stage';
  static readonly K_IN_CHAT: string = STAGE_PREFS_K_IN_CHAT;
  static readonly K_EXPANDED: string = STAGE_PREFS_K_EXPANDED;

  private static instance: StagePrefs | null = null;

  private listeners: Array<(p: StageUiPrefs) => void> = [];

  private constructor() {
    persistStagePrefs();
  }

  static get(): StagePrefs {
    let p = StagePrefs.instance;
    if (p === null) {
      p = new StagePrefs();
      StagePrefs.instance = p;
    }
    return p;
  }

  /** 当前值（安卓 state.value）。 */
  state(): StageUiPrefs {
    const inChat = AppStorage.get<boolean>(STAGE_PREFS_K_IN_CHAT);
    const expanded = AppStorage.get<boolean>(STAGE_PREFS_K_EXPANDED);
    return new StageUiPrefs(inChat === undefined ? true : inChat, expanded === undefined ? false : expanded);
  }

  /** 订阅经由本类写入的变化；返回取消订阅的函数。（界面直接 @StorageLink 的话不需要这个。） */
  subscribe(listener: (p: StageUiPrefs) => void): () => void {
    this.listeners.push(listener);
    return () => {
      const i = this.listeners.indexOf(listener);
      if (i >= 0) {
        this.listeners.splice(i, 1);
      }
    };
  }

  setCompanionInChat(on: boolean): void {
    AppStorage.setOrCreate<boolean>(STAGE_PREFS_K_IN_CHAT, on);
    this.notify();
  }

  setCompanionExpanded(on: boolean): void {
    AppStorage.setOrCreate<boolean>(STAGE_PREFS_K_EXPANDED, on);
    this.notify();
  }

  private notify(): void {
    const s = this.state();
    const ls = this.listeners.slice();
    for (const l of ls) {
      l(s);
    }
  }
}
