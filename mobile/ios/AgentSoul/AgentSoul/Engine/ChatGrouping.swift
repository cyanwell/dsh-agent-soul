import Foundation

// 对话帧 → 界面条目（纯逻辑，照安卓 ui/chat/ChatItems.kt 的 shownFrame / groupFrames / toolGroupSummary）。

enum ChatItem: Identifiable, Equatable {
    case single(FrameItem)
    /// 连续的工具帧合成一组。
    case tools(firstSeq: UInt64, calls: [ToolRun])

    var id: String {
        switch self {
        case let .single(f): return "f\(f.seq)"
        case let .tools(firstSeq, _): return "t\(firstSeq)"
        }
    }

    /// 这一条从哪一帧开始（单条就是它自己，工具组是组里第一帧）。
    var startSeq: UInt64 {
        switch self {
        case let .single(f): return f.seq
        case let .tools(firstSeq, _): return firstSeq
        }
    }
}

/// 加载更早以后滚回原位用：原来最上面那条（从 seq 开始）现在落在哪个条目里。
/// 条目按 seq 升序、互不重叠，所以是「最后一个起点不晚于 seq 的条目」；工具组可能和新翻出来的帧并成一组，起点会变早。
func chatItemId(covering seq: UInt64, in items: [ChatItem]) -> String? {
    var found: String? = nil
    for item in items {
        if item.startSeq <= seq {
            found = item.id
        } else {
            break
        }
    }
    return found
}

/// 换气结果的一句话（同安卓 ChatViewModel.compact）。
func compactSummary(_ r: CompactResult, useModel: Bool) -> String {
    if !r.compacted {
        switch r.reason {
        case "below-min-frames": return "内容还少，不用换气"
        case "no-safe-cut-point": return "现在找不到安全的切分点，稍后再试"
        default: return "没有换气：\(r.reason)"
        }
    }
    var s = "换气完成：整理了 \(r.compactedFrames) 帧，省下约 \(r.savedTokens) token"
    if useModel && !r.usedModel {
        s += "（模型提炼没成功：\(r.degradeReason ?? "原因不明")，用了规则版）"
    }
    return s
}

private let shownEvents: Set<String> = ["step-limit", "loop-repeat-break", "huanqi-native-compact", "huanqi-break"]

/// 界面上要显示的帧（其余帧类型不显示）。
func shownFrame(_ f: FrameItem) -> Bool {
    switch f.kind {
    case "user", "tool_call", "tool_result", "error":
        return true
    case "assistant":
        return !f.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    case "summary":
        return f.subKind == "native-checkpoint"
    case "event":
        return shownEvents.contains(f.subKind ?? "")
    case "rewind":
        // 回溯控制帧（U-24，§1.19 A）：画一条分隔线「回溯到 <label>（跳过 N 帧）」
        return f.rewind != nil
    default:
        return false
    }
}

/// 把帧序列分成「单条」和「工具组」：一串连续的 tool_call / tool_result 合成一组，结果按工具名配给最近一个还没结果的调用。
func groupFrames(_ frames: [FrameItem]) -> [ChatItem] {
    var out: [ChatItem] = []
    var calls: [ToolRun] = []
    var first: UInt64 = 0
    var inGroup = false

    func close() {
        if inGroup && !calls.isEmpty {
            // 历史里只有调用、没有结果的（回合被打断）：不算在跑
            let done = calls.map { c -> ToolRun in
                var x = c
                if x.status == .running { x.status = .done }
                return x
            }
            out.append(.tools(firstSeq: first, calls: done))
        }
        calls = []
        inGroup = false
    }

    for f in frames where shownFrame(f) {
        let isTool = f.kind == "tool_call" || f.kind == "tool_result"
        if !isTool {
            close()
            out.append(.single(f))
            continue
        }
        if !inGroup {
            inGroup = true
            first = f.seq
        }
        let name = f.toolName ?? "?"
        if f.kind == "tool_call" {
            calls.append(ToolRun(id: "c\(f.seq)", name: name, args: f.text, result: nil, status: .running, durationMs: nil, level: nil))
        } else if let i = calls.lastIndex(where: { $0.name == name && $0.result == nil }) {
            calls[i].result = f.text
            calls[i].status = .done
        } else {
            calls.append(ToolRun(id: "r\(f.seq)", name: name, args: "", result: f.text, status: .done, durationMs: nil, level: nil))
        }
    }
    close()
    return out
}

/// 进行中回合的工具事件按 callId 合并（后来的覆盖先来的）。
func mergeTool(_ list: [ToolRun], _ e: ToolRun) -> [ToolRun] {
    var out = list
    if let i = out.firstIndex(where: { $0.id == e.id }) {
        var merged = e
        if merged.args.isEmpty { merged.args = out[i].args }
        out[i] = merged
    } else {
        out.append(e)
    }
    return out
}

/// 工具组标题（电脑端 tool_group.rs:236-257）。
func toolGroupSummary(_ calls: [ToolRun]) -> String {
    let running = calls.filter { $0.status == .running }.count
    let errs = calls.filter { $0.status == .failed || $0.status == .denied }.count
    let durations = calls.compactMap { $0.durationMs }
    let dur: String
    if running > 0 {
        dur = "执行中"
    } else if durations.isEmpty {
        dur = "已完成"
    } else {
        let total = durations.reduce(0, +)
        dur = total >= 1000 ? String(format: "%.1fs", Double(total) / 1000.0) : "\(total)ms"
    }
    if running > 0 { return "正在执行工具 · \(calls.count) 次调用（进行中 \(running)）" }
    if errs > 0 { return "执行耗时 \(dur) · \(calls.count) 次工具调用（\(errs) 异常）" }
    return "执行耗时 \(dur) · \(calls.count) 次工具调用"
}

func toolStatusLabel(_ s: ToolRunStatus) -> String {
    switch s {
    case .running: return "运行中"
    case .ok: return "成功"
    case .done: return "已完成"
    case .failed: return "异常"
    case .denied: return "被拒"
    }
}

/// 回合状态的中文（安卓 ChatScreen 同款）。
func phaseLabel(_ p: TurnPhase) -> String {
    switch p {
    case .queued: return "排队"
    case let .requesting(step): return "第 \(step) 步：请求中"
    case let .streaming(step): return "第 \(step) 步：输出中"
    case let .runningTool(step, tool): return "第 \(step) 步：执行 \(tool)"
    case .waitingUser: return "等你回答"
    case .waitingApproval: return "等你批准"
    case .finishing: return "收尾"
    }
}

/// 事件帧的中文。
func eventLabel(_ subKind: String?) -> String {
    switch subKind {
    case "step-limit": return "步数到了本轮上限"
    case "loop-repeat-break": return "检测到重复调用，已熔断"
    case "huanqi-native-compact": return "上下文换气整理"
    case "huanqi-break": return "已触发换气熔断"
    default: return "事件"
    }
}

/// 账本条目类型的中文名（类型代码是协议，照旧）。
func ledgerTypeLabel(_ type: String) -> String {
    switch type {
    case "fact": return "事实"
    case "gain": return "得"
    case "loss": return "失"
    case "promise": return "承诺"
    case "lead": return "主导"
    case "shelved": return "搁置"
    case "persona": return "人格"
    case "container": return "容器"
    default: return type
    }
}

/// 门牌给人看：`墨:12` 显示成「<账本名> 第 12 行」，别的门牌原样。
func displayRef(_ ref: String, ledgerName: String) -> String {
    let s = ref.trimmingCharacters(in: .whitespaces)
    let prefix = "墨:"
    guard s.hasPrefix(prefix) else { return ref }
    let digits = s.dropFirst(prefix.count)
    guard let first = digits.first, first != "0", digits.allSatisfy({ $0.isASCII && $0.isNumber }) else { return ref }
    return "\(ledgerName) 第 \(digits) 行"
}

/// 默认账本名（同安卓 DEFAULT_LEDGER_NAME）。
let defaultLedgerName = "记忆账本"
