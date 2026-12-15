import Foundation

/// 检查点时间轴（U-24，UI-CONTRACT §1.19 A）的纯文字规则；照安卓 ui/chat/TimelineText.kt，单测用例相同。
enum TimelineText {
    /// 检查点种类的中文名：bookmark / safety / compaction / base；认不出的原样。
    static func kindLabel(_ kind: String) -> String {
        switch kind {
        case "bookmark": return "书签"
        case "safety": return "保护点"
        case "compaction": return "换气"
        case "base": return "会话开头"
        default: return kind
        }
    }

    /// 原因的中文说法。
    static func reasonLabel(_ reason: String) -> String {
        switch reason {
        case "manual": return "手动"
        case "pre-rewind-safety": return "回溯前自动保护"
        case "watermark": return "到水位自动换气"
        default: return reason
        }
    }

    /// 一行标题：有 label 用 label，没有就用种类名。
    static func title(kind: String, label: String) -> String {
        let l = label.trimmingCharacters(in: .whitespacesAndNewlines)
        return l.isEmpty ? kindLabel(kind) : l
    }

    /// 「N 帧 · 约 T token」。
    static func statLine(frames: Int64, tokens: Int64) -> String {
        "\(frames) 帧 · 约 \(compactNum(tokens)) token"
    }

    /// 带正负号的差值：+12 / −3 / 0（负号用 U+2212）。
    static func signed(_ n: Int64) -> String {
        if n > 0 { return "+" + compactNum(n) }
        if n < 0 { return "\u{2212}" + compactNum(-n) }
        return "0"
    }

    /// 1234567 → 1.23M；45678 → 45.7K；其余原样。
    static func compactNum(_ n: Int64) -> String {
        if n >= 1_000_000 { return String(format: "%.2fM", Double(n) / 1_000_000) }
        if n >= 1_000 { return String(format: "%.1fK", Double(n) / 1_000) }
        return String(n)
    }

    /// 帧类型的中文名。
    static func frameKindLabel(_ kind: String) -> String {
        switch kind {
        case "user": return "用户"
        case "assistant": return "回复"
        case "tool_call": return "工具调用"
        case "tool_result": return "工具结果"
        case "summary": return "检查点"
        case "event": return "事件"
        case "error": return "错误"
        case "system": return "系统"
        default: return kind
        }
    }

    /// 种类计数的一行：按次数降序、同次数按名字；空的给「无」。
    static func kindsLine(_ m: [String: Int64]) -> String {
        let s = m.filter { $0.value > 0 }
            .sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
            .map { "\(frameKindLabel($0.key)) \($0.value)" }
            .joined(separator: " · ")
        return s.isEmpty ? "无" : s
    }

    /// 回溯预览的确认文字。
    static func rewindConfirm(title: String, hiddenFrames: Int64, hiddenTokens: Int64) -> String {
        "回溯到「\(title)」：之后的 \(hiddenFrames) 帧（约 \(compactNum(hiddenTokens)) token）会被跳过，不再进模型的上下文。" +
            "原话一帧不删，还能检索、导出；回溯前会自动打一个保护点，随时可以撤销。"
    }

    /// 对话里回溯分隔线的文字。
    static func rewindDivider(label: String, hiddenFrames: Int64) -> String {
        let l = label.trimmingCharacters(in: .whitespacesAndNewlines)
        return "回溯到「\(l.isEmpty ? "检查点" : l)」（跳过 \(hiddenFrames) 帧）"
    }

    /// 时间轴相关错误的中文说法（§1.19 A 规则）；按错误码分支，其余用引擎原话。
    static func describe(_ error: Error) -> String {
        if let e = error as? EngineError {
            switch e.code {
            case "TURN_ACTIVE": return "这个会话有回合在跑，或者正在换气：等它结束再来"
            case "REWIND_STALE": return "中间有了新内容，这次确认作废了：请重新确认"
            case "REWIND_TOKEN_INVALID": return "确认已过期或已经用过：请重新确认"
            default: return e.message
            }
        }
        return describeError(error)
    }

    /// 令牌作废（要重新预览）。
    static func isStale(_ error: Error) -> Bool {
        guard let e = error as? EngineError else { return false }
        return e.code == "REWIND_STALE" || e.code == "REWIND_TOKEN_INVALID"
    }
}
