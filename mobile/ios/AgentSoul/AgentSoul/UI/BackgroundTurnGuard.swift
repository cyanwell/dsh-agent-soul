import UIKit

/// 回合进行中切到后台时，向系统多要一点时间把这一轮跑完（报告 dsh-Go解析.md §5.3 的最小版）。
/// - 只在有回合在跑时申请：回合开始 begin，回合结束 end；系统收回时间（到期回调）时也 end，不常驻；
/// - 在前台时这段时间不计时，切到后台才开始算（通常几十秒）；
/// - 拿不到或用完了，回合照旧可能被中断。内核能续跑被打断的回合，界面行为同安卓。
@MainActor
final class BackgroundTurnGuard {
    private var task: UIBackgroundTaskIdentifier = .invalid

    func begin() {
        guard task == .invalid else { return }
        task = UIApplication.shared.beginBackgroundTask(withName: "agentsoul.turn") { [weak self] in
            // 到期回调在主线程上：马上归还，免得应用被系统判超时杀掉
            MainActor.assumeIsolated {
                self?.end()
            }
        }
    }

    func end() {
        guard task != .invalid else { return }
        let t = task
        task = .invalid
        UIApplication.shared.endBackgroundTask(t)
    }
}
