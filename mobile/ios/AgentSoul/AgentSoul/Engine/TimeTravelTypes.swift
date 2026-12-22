import Foundation

// FFI 19（UI-CONTRACT §1.19）界面要用的类型：检查点时间旅行（A）、检索白盒归因（B）、行为监督体征（C）。
// 和绑定里的同名记录一一对应，名字换成 App 自己的，免得和 SoulCore 的类型撞名。

/// 时间轴上的一个检查点（对应 CheckpointInfo）。
struct CheckpointEntry: Identifiable, Equatable {
    /// cp_… 是书签；compact:<seq> 是换气压出来的；base 是会话开头。
    var checkpointId: String
    var seq: UInt64
    /// ISO 8601（本地时区）；会话开头为空串。
    var createdAt: String
    /// bookmark / safety / compaction / base。
    var kind: String
    /// manual / pre-rewind-safety / watermark …
    var reason: String
    /// 最多 180 字，已脱敏。
    var label: String
    var frameCount: UInt32
    var estimatedTokens: UInt64
    /// 当前活跃视图所在分支上最近的检查点（整条时间轴恰好一个）。
    var current: Bool
    var id: String { checkpointId }
}

/// 两个检查点的对比（对应 CheckpointDiff）。toId = "current" 是和当前比。
struct CheckpointCompare: Equatable {
    var fromId: String
    var toId: String
    var fromFrames: UInt32
    var fromTokens: UInt64
    var toFrames: UInt32
    var toTokens: UInt64
    var deltaFrames: Int64
    var deltaTokens: Int64
    var addedKinds: [String: UInt32]
    var removedKinds: [String: UInt32]
    /// 最多 20 条，每条最多 160 字，已脱敏。
    var addedPreviews: [CheckpointPreviewRow]
}

struct CheckpointPreviewRow: Identifiable, Equatable {
    var seq: UInt64
    var kind: String
    var preview: String
    var id: UInt64 { seq }
}

/// 回溯第一步的结果（对应 RewindPreview）：令牌 120 秒有效、只能用一次。
struct RewindTicket: Equatable {
    var checkpointId: String
    var targetSeq: UInt64
    var hiddenFrames: UInt32
    var hiddenTokens: UInt64
    var confirmToken: String
    var expiresInSec: UInt32
}

/// 回溯第二步的结果（对应 RewindResult）。撤销 = 对 safetyCheckpointId 再回溯一次。
struct RewindOutcome: Equatable {
    var safetyCheckpointId: String
    var activeFrameCount: UInt32
}

/// 对话页记下的「刚做完的一次回溯」：底部「撤销」条用。
struct RewindDone: Equatable {
    var sessionId: String
    var title: String
    var safetyCheckpointId: String
    var hiddenFrames: UInt32
}

/// 回溯控制帧的说明（对应 RewindMark）。
struct RewindNote: Equatable {
    var targetCheckpointId: String
    var label: String
    var hiddenFrames: UInt32
    var safetyCheckpointId: String
}

/// 一条命中的白盒归因（对应 EchoExplain）。最终分 = lexicalScore + temporalBoost。
struct EchoWhy: Equatable {
    /// phrase（整串命中）/ terms（按词命中）。
    var matchKind: String
    var matchedTerms: UInt32
    var totalTerms: UInt32
    /// 内核切出来、命中了的词；高亮和「命中 / 没中」都用它，不要自己再切。
    var matchedTermList: [String]
    var lexicalScore: Double
    var temporalBoost: Double
    /// in_window / outside_window / no_time；nil = 查询没有时间意图。
    var temporalReason: String?
    var rank: UInt32
    /// 这一版恒为 ["ngram"]，加上时间加分时多一个 "temporal"。
    var channels: [String]
}

/// 查询里解析出的时间窗（对应 EchoTemporal）。
struct EchoWindow: Equatable {
    var startMs: Int64?
    var endMs: Int64?
    var direction: String?
    var phrases: [String]
}

/// 最近一个回合的行为监督（对应 WatchdogVitals）。
struct WatchdogInfo: Equatable {
    var enabled: Bool
    var nudgeCount: UInt32
    var maxNudges: UInt32
    var noProgressSteps: UInt32
    /// error_loop / no_progress。
    var lastSignal: String?
    var lastSummary: String?
}
