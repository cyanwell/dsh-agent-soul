// 系统通知（G13，照安卓 TurnService.notifyAttention 和 Notifier.postSystemNotification）：
// - App 不在前台时，灵魂在等你回答 / 要你批准 / 收件箱审核超时，发一条系统通知；回合在后台做完（引擎说该响）也发一条；
// - 点通知回到 App（WantAgent 拉起 EntryAbility）；
// - 通知本身静音：用「内容资讯」渠道（只进通知栏和锁屏，不响铃不振动），声音只由 Notifier 按「提示与语音」放，免得响两声（契约 §1.7a 末尾）；
// - 权限：第一次有回合开始（人在前台）时申请一次，拿到结果后经 PlatformFacts 报给引擎；设置页也能手动再申请。
import notificationManager from '@ohos.notificationManager';
import wantAgent, { WantAgent } from '@ohos.app.ability.wantAgent';
import common from '@ohos.app.ability.common';
import Want from '@ohos.app.ability.Want';
import { BusinessError } from '@ohos.base';
import { AttentionEvent, AttentionType, NotifyCueView } from '../../engine/EngineApi';
import { setNotificationsGranted } from './PlatformFacts';

/** 「等你回答 / 批准」那条通知的编号（同安卓 ATTENTION_NOTIFICATION_ID）；同一编号再发会覆盖旧的。 */
const ATTENTION_ID: number = 42;
/** 后台做完那条通知的编号（同安卓 DONE_NOTIFICATION_ID）。 */
const DONE_ID: number = 43;
/** 通知正文最多放这么多字（引擎给的预览可能很长）。 */
const BODY_MAX: number = 160;

/** 申请过通知权限没有（boolean，由 pages/Index.ets 的 PersistentStorage 落盘）：自动申请只做一次，用户拒了不反复弹。 */
export const NOTIFY_ASKED_KEY: string = 'notifyPermissionAsked';

let abilityCtx: common.UIAbilityContext | null = null;
let agent: WantAgent | null = null;
let slotReady: boolean = false;
let asking: boolean = false;

/** EntryAbility 起来后调一次：记下上下文，备好「点通知回到 App」的 WantAgent 和静音渠道。 */
export function initSystemNotice(ctx: common.UIAbilityContext): void {
  abilityCtx = ctx;
  prepareAgent(ctx);
  prepareSlot();
}

function prepareAgent(ctx: common.UIAbilityContext): void {
  if (agent !== null) {
    return;
  }
  const want: Want = {
    bundleName: ctx.abilityInfo.bundleName,
    abilityName: ctx.abilityInfo.name
  };
  const info: wantAgent.WantAgentInfo = {
    wants: [want],
    actionType: wantAgent.OperationType.START_ABILITY,
    requestCode: 0,
    actionFlags: [wantAgent.WantAgentFlags.UPDATE_PRESENT_FLAG]
  };
  wantAgent.getWantAgent(info).then((a: WantAgent) => {
    agent = a;
  }).catch((err: BusinessError) => {
    console.warn(`AgentSoul 通知的跳转没备好：${err.code} ${err.message}`);
  });
}

function prepareSlot(): void {
  if (slotReady) {
    return;
  }
  notificationManager.addSlot(notificationManager.SlotType.CONTENT_INFORMATION).then(() => {
    slotReady = true;
  }).catch((err: BusinessError) => {
    // 渠道建不了也照样发（系统会用默认渠道），只记日志
    console.warn(`AgentSoul 通知渠道没建好：${err.code} ${err.message}`);
  });
}

/** 现查一次通知是否允许，结果报给引擎。返回是否允许。 */
export async function refreshNotificationPermission(): Promise<boolean> {
  try {
    const ok = await notificationManager.isNotificationEnabled();
    setNotificationsGranted(ok);
    return ok;
  } catch (e) {
    console.warn(`AgentSoul 查通知权限出错：${(e as BusinessError).code}`);
    setNotificationsGranted(false);
    return false;
  }
}

/**
 * 申请通知权限（设置页的按钮直接调；自动申请走 askNotificationPermissionOnce）。
 * 已经允许就不弹；用户拒了也照常能用，只是后台提醒看不到。返回最终是否允许。
 */
export async function requestNotificationPermission(): Promise<boolean> {
  const ctx = abilityCtx;
  if (ctx === null || asking) {
    return refreshNotificationPermission();
  }
  if (await refreshNotificationPermission()) {
    return true;
  }
  asking = true;
  AppStorage.setOrCreate<boolean>(NOTIFY_ASKED_KEY, true);
  try {
    await notificationManager.requestEnableNotification(ctx);
  } catch (e) {
    // 1600004：用户拒了；1600013：弹窗已经在了。都不算错，下面再查一次就知道结果
    console.warn(`AgentSoul 申请通知权限：${(e as BusinessError).code}`);
  }
  asking = false;
  return refreshNotificationPermission();
}

/** 第一次需要时（有回合开始、人在前台）自动申请一次；申请过（含上次运行）就不再自动弹。 */
export function askNotificationPermissionOnce(): void {
  const asked = AppStorage.get<boolean>(NOTIFY_ASKED_KEY) ?? false;
  if (asked || asking || abilityCtx === null) {
    return;
  }
  requestNotificationPermission();
}

/** 等你处理的事的通知标题（同安卓渠道「需要你回应」的说法）。 */
function attentionTitle(e: AttentionEvent): string {
  if (e.kind === AttentionType.Ask) {
    return 'AgentSoul 在等你回答';
  }
  if (e.kind === AttentionType.Approval) {
    return 'AgentSoul 需要你批准';
  }
  return e.title.trim().length > 0 ? `AgentSoul：${e.title.trim()}` : 'AgentSoul 收件箱有事等你看';
}

function clip(s: string): string {
  const t = s.trim();
  return t.length > BODY_MAX ? t.substring(0, BODY_MAX - 1) + '…' : t;
}

function publish(id: number, title: string, body: string): void {
  const req: notificationManager.NotificationRequest = {
    id: id,
    notificationSlotType: notificationManager.SlotType.CONTENT_INFORMATION,
    content: {
      notificationContentType: notificationManager.ContentType.NOTIFICATION_CONTENT_BASIC_TEXT,
      normal: {
        title: title,
        text: body
      }
    },
    tapDismissed: true
  };
  const a = agent;
  if (a !== null) {
    req.wantAgent = a;
  }
  notificationManager.publish(req).catch((err: BusinessError) => {
    // 1600004：通知没允许。回合照常跑，只是通知栏看不到
    console.warn(`AgentSoul 系统通知没发出去：${err.code} ${err.message}`);
  });
}

/** App 在后台时，灵魂在等你回答 / 要你批准 / 收件箱超时：发一条静音通知，正文是预览。 */
export function postAttentionNotice(e: AttentionEvent): void {
  const body = e.preview.trim().length > 0 ? e.preview : e.title;
  publish(ATTENTION_ID, attentionTitle(e), clip(body));
}

/** App 在后台时回合做完（引擎说该响）：发一条静音通知，标题正文用引擎给的。 */
export function postCueNotice(cue: NotifyCueView): void {
  const title = cue.title.trim().length > 0 ? cue.title : 'AgentSoul';
  publish(DONE_ID, title, clip(cue.text));
}
