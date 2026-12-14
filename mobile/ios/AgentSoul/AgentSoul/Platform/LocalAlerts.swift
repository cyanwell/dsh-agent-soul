import Foundation
import UserNotifications

// 后台提醒（G13，同安卓 TurnService.notifyAttention + Notifier.postSystemNotification）：
// App 不在前台时，灵魂在等你回答 / 要你批准 / 回合做完了，发一条本地通知。
// - 声音：安卓的通知静音、声音只由 Notifier 放（UI-CONTRACT §1.7a）。iOS 的 App 在后台放不出声音
//   （没开 audio 后台模式），所以这里的通知只在后台发，引擎说该响时带系统提示音，不会和 Notifier 响两声；
// - 点通知回到 App：对话类的切到对话页并带上会话 id，收件箱类的切到「事件」页（AppModel.openFromNotification）；
// - 权限在第一次发消息时才问（§3.2「通知权限：第一次发消息时申请；用户拒了也照常能用」），由 Notifier 发起。

enum LocalAlerts {
    /// userInfo 里的键：kind（chat / inbox）、sessionId。
    static let kindKey = "kind"
    static let sessionKey = "sessionId"
    static let kindChat = "chat"
    static let kindInbox = "inbox"

    /// 现在有没有通知权限（临时授权也算）。
    static func granted() async -> Bool {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        switch settings.authorizationStatus {
        case .authorized, .provisional, .ephemeral:
            return true
        default:
            return false
        }
    }

    /// 还没问过就问一次。真的弹了询问（不管用户点了什么）返回 true，调用方据此重报平台事实。
    static func requestIfUndetermined() async -> Bool {
        let center = UNUserNotificationCenter.current()
        let settings = await center.notificationSettings()
        guard settings.authorizationStatus == .notDetermined else { return false }
        // 横幅加声音：App 在后台时声音只能由通知出（见文件头）
        _ = try? await center.requestAuthorization(options: [.alert, .sound])
        return true
    }

    /// 需要你处理：ask_user / 审批切回对应会话，收件箱过期切到「事件」页。
    static func postAttention(_ a: AttentionEvent, sound: Bool) {
        let title: String
        let kind: String
        switch a.type {
        case .askUser:
            title = "AgentSoul 在等你回答"
            kind = kindChat
        case .approval:
            title = "AgentSoul 需要你批准"
            kind = kindChat
        case .inboxOverdue:
            title = a.title.isEmpty ? "AgentSoul 收件箱有一条过期没处理" : a.title
            kind = kindInbox
        }
        // 同一个回合的提醒用同一个标识：后来的顶掉先前的，通知中心里不堆一串
        let key = a.turnId ?? a.id
        post(id: "attention-\(key)", title: title, body: a.preview, kind: kind, sessionId: a.sessionId, sound: sound)
    }

    /// 回合在后台结束（做完或停在半路）：标题和正文用引擎给的 cue。有 cue 就是引擎说该响。
    static func postTurnEnded(_ cue: SoundCue, _ event: TurnEndedEvent) {
        post(id: "turn-\(event.turnId)", title: cue.title, body: cue.text, kind: kindChat, sessionId: event.sessionId, sound: true)
    }

    private static func post(id: String, title: String, body: String, kind: String, sessionId: String?, sound: Bool) {
        let c = UNMutableNotificationContent()
        c.title = String(title.prefix(60))
        c.body = String(body.prefix(160))
        c.sound = sound ? .default : nil
        var info: [String: String] = [kindKey: kind]
        if let s = sessionId, !s.isEmpty { info[sessionKey] = s }
        c.userInfo = info
        c.threadIdentifier = kind
        let request = UNNotificationRequest(identifier: id, content: c, trigger: nil)
        // 没有权限时系统直接丢掉，不报错也没关系
        UNUserNotificationCenter.current().add(request, withCompletionHandler: nil)
    }
}

/// 通知中心的代理：点通知回到对应页面。UNUserNotificationCenter.delegate 是弱引用，所以用单例常驻。
/// 必须在「启动完成」之前接上（AppDelegate），否则从通知冷启动时收不到这次点击。
final class NotificationRouter: NSObject, UNUserNotificationCenterDelegate {
    static let shared = NotificationRouter()

    /// App 在前台时收到的（一般不会：只在后台才发）：只进通知中心，不弹横幅、不出声。
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.list])
    }

    /// 点了通知：取出 kind 和会话 id，回主线程交给 AppModel。
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        let kind = info[LocalAlerts.kindKey] as? String
        let sessionId = info[LocalAlerts.sessionKey] as? String
        completionHandler()
        Task { @MainActor in
            AppModel.shared.openFromNotification(kind: kind, sessionId: sessionId)
        }
    }
}
