import Foundation

// FFI 20（UI-CONTRACT §1.20）界面要用的类型：聚焦态置顶（A）、盲区（B）、编译清单（D）。
// C（检索内容面）是 EchoSearchRequest / EchoSearchHit 上的新字段，E（远程定时同步）只有两个方法。

/// 聚焦态（对应 FocusStateView）。
struct FocusInfo: Equatable {
    var goal: FocusGoalItem?
    var constraints: [FocusConstraintItem]
    var activeFiles: [FocusFileItem]
    var currentStep: FocusStepItem?
    var notes: [FocusNoteItem]
    var updatedAt: String?
    /// 下一步包尾里这一段的估算；0 表示不渲染。
    var renderTokens: UInt32
    /// 有没置顶的项被预算挤掉了。
    var truncated: Bool
}

struct FocusGoalItem: Equatable {
    /// 恒为 goal，原样传回 focusUnpin。
    var pinId: String
    var text: String
    /// auto / manual。
    var source: String
    var pinned: Bool
}

struct FocusConstraintItem: Identifiable, Equatable {
    var pinId: String
    var text: String
    /// hard_constraint / high_surprise / manual。
    var source: String
    /// 出处门牌。
    var reference: String?
    var pinned: Bool
    var id: String { pinId }
}

struct FocusFileItem: Identifiable, Equatable {
    /// file:<path>。
    var pinId: String
    var path: String
    /// read / write。
    var op: String
    var pinned: Bool
    /// 毫秒时间戳。
    var touchedAt: UInt64
    var id: String { pinId }
}

struct FocusStepItem: Equatable {
    var title: String
    /// pending / running / done。
    var status: String
    var completed: UInt32
    var total: UInt32
}

struct FocusNoteItem: Identifiable, Equatable {
    var pinId: String
    var text: String
    var id: String { pinId }
}

/// 置顶的种类（对应 FocusPinKind）。
enum FocusPinWhat: Equatable {
    case goal, constraint, file, note
}

/// 置顶一项（对应 FocusPinInput）。
struct FocusPinRequest: Equatable {
    var kind: FocusPinWhat
    var id: String? = nil
    var text: String? = nil
    var path: String? = nil
}

/// 盲区总览（对应 BlindspotOverview）。
struct BlindspotSummary: Equatable {
    var openCount: UInt32
    var resolvedCount: UInt32
    var totalCount: UInt32
    var items: [BlindspotItem]
}

/// 一个盲区话题（对应 BlindspotView）。
struct BlindspotItem: Identifiable, Equatable {
    var topic: String
    /// open / resolved。
    var status: String
    var abstainCount: UInt32
    /// 内核给的中文句子，原样显示。
    var lastReason: String
    var firstSeenAt: String
    var lastAbstainAt: String
    var resolvedAt: String?
    var resolvedByPtr: String?
    /// 已脱敏，≤ 3 条。
    var samples: [String]
    var id: String { topic }
}

/// 一步的编译清单（对应 CompileManifestView），零正文。
struct CompileStep: Identifiable, Equatable {
    var manifestId: String
    /// 回合内第几步，从 1 数。
    var step: UInt32
    /// 回合锚点 user 帧；FFI 20 之前写的行为 nil。
    var anchorSeq: UInt64?
    var at: String
    var model: String
    var staticCore: UInt64
    var focusState: UInt64
    var compiledMemory: UInt64
    var hotDialog: UInt64
    var currentInput: UInt64
    var total: UInt64
    var budget: UInt64
    var prefixStable: Bool
    var prefixMatchRatio: Double
    var breakReason: String?
    var cacheReadTokens: UInt64
    var cacheWriteTokens: UInt64
    var trimmedRounds: UInt32
    var trimmedMaterials: UInt32
    var stepMaskedResults: UInt32
    var stepMaskSavedTokens: UInt64
    var id: String { manifestId }
}
