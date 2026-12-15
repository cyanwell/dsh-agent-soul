import Foundation

// FFI 21（UI-CONTRACT §1.21）界面要用的类型：可逆自净（A）、情绪状态（B）。C（审批原因）是 ApprovalPrompt.reason。

/// 各类条数（对应 HygieneCounts）。
struct HygieneTally: Equatable {
    var injection: UInt32
    var secondhandTranscript: UInt32
    var duplicateLedger: UInt32
    var manual: UInt32
    /// 扫描出来的三类合计（手动隔离不在扫描结果里）。
    var scanned: Int { Int(injection) + Int(secondhandTranscript) + Int(duplicateLedger) }
}

/// 扫描样例（对应 HygieneSample）。
struct HygieneSampleItem: Identifiable, Equatable {
    var pointer: String
    /// injection / secondhand_transcript / duplicate_ledger。
    var kind: String
    /// 中文说明，原样显示。
    var reason: String
    /// 已脱敏，≤ 120 字。
    var preview: String
    var id: String { pointer }
}

/// 一页扫描（对应 HygieneScan）。
struct HygieneScanInfo: Equatable {
    var scannedUnits: UInt32
    var findings: HygieneTally
    var quarantined: HygieneTally
    var samples: [HygieneSampleItem]
    var nextCursor: String?
}

/// 已隔离的一条（对应 HygieneEntry）。
struct HygieneEntryItem: Identifiable, Equatable {
    var pointer: String
    var kind: String
    var reason: String
    var quarantinedAt: String
    var id: String { pointer }
}

/// 当前情绪（对应 EmotionStateView），读的时候按时间衰减过。
struct EmotionInfo: Equatable {
    /// -1..1
    var valence: Double
    /// 0..1
    var arousal: Double
    var intensity: Double
    /// neutral / happy / tease / warm / think / curious / shock / shy / pout / sleepy
    var dominant: String
    /// 中文，比如「温柔关切」。
    var dominantLabel: String
    var preset: String
}

/// 气质预设（对应 EmotionPresetInfo），文字由内核给。
struct EmotionPresetItem: Identifiable, Equatable {
    /// balanced / lively / gentle / tsundere / calm
    var code: String
    var label: String
    var description: String
    var current: Bool
    var id: String { code }
}
