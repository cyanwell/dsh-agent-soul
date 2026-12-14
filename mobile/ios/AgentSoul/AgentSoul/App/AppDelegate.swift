import UIKit
import UserNotifications

/// UIKit 的启动钩子（SwiftUI 经 @UIApplicationDelegateAdaptor 接上）。放在这里而不放进 SwiftUI 的 .task，是因为：
/// - 系统周期任务（BGTaskScheduler）必须在「启动完成」之前登记，晚了系统直接抛异常；
/// - 通知中心的代理也要在这之前接上，从通知冷启动时才收得到这次点击。
/// 系统在后台叫醒 App 跑心跳时可能不建界面，所以引擎从 AppModel.shared 拿，不依赖哪个页面。
@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = NotificationRouter.shared
        HeartbeatScheduler.shared.register(engine: AppModel.shared.engine)
        return true
    }
}
