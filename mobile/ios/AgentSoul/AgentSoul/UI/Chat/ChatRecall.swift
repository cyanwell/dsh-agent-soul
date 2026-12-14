import SwiftUI

// 主动想起（FFI 17 onMemoryRecall，UI-CONTRACT §1.17 C）在对话页上的线索卡，照安卓 ui/chat/RecallCard.kt。
//
// - 线索不走 TurnUpdate，走 EngineBus：bus.recalls[会话 id] 按会话留着（每个会话最多 20 条，重启引擎清空）。
// - 线索不落帧：回合结束、重读历史后引擎里就没有了。所以 ChatModel 记下每条线索挂在哪条用户消息下面
//   （recallAnchors，键是 RecallHint.id），回合结束、切会话再切回来、重读历史以后还挂在那一轮下面。
// - 还没对上号（这一轮的用户帧还没刷出来）时，先放在进行中的回合最上面：用户消息下面、回复上面。

enum ChatRecall {
    /// 徽章上的字（同安卓 RECALL_BADGE）：设置里这项叫「主动想起」，用同一个说法用户才对得上。
    static let badge = "想起了"
    /// 正文片段最多显示多少字（同电脑端 truncate_chars(snippet, 160)）。
    static let snippetMax = 160

    /// 这一页里最后一条用户发的消息的帧号（插话不算）。想起只在用户回合第 1 步推，这时它就是这一轮的那条。
    static func lastUserSeq(_ frames: [FrameItem]) -> UInt64? {
        frames.last(where: { $0.kind == "user" && !$0.steer })?.seq
    }

    /// 把线索分到各条用户消息下面。挂的那条用户消息不在已加载的页里（更早的历史）就先不显示，往前翻到了自然出来；
    /// 进行中的回合的线索还没对上号时，放到进行中回合的最上面。
    static func place(_ hints: [RecallHint], anchors: [String: UInt64], items: [ChatItem], liveTurnId: String?) -> ChatRecallPlacement {
        guard !hints.isEmpty else { return ChatRecallPlacement() }
        var users = Set<UInt64>()
        for item in items {
            if case let .single(f) = item, f.kind == "user" { users.insert(f.seq) }
        }
        var out = ChatRecallPlacement()
        for h in hints {
            if let a = anchors[h.id], users.contains(a) {
                out.under[a, default: []].append(h)
            } else if let live = liveTurnId, h.turnId == live {
                out.live.append(h)
            }
        }
        return out
    }

    /// 正文片段：空白和换行压成一个空格，最多 max 个字（按字符算，不把表情劈成两半），超出加「…」。
    static func snippet(_ text: String, max: Int = snippetMax) -> String {
        let flat = text.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        if flat.count <= max { return flat }
        return String(flat.prefix(max)).trimmingCharacters(in: .whitespaces) + "…"
    }

    /// 分值，两位小数。
    static func score(_ s: Double) -> String {
        String(format: "%.2f", s)
    }

    private static func nonBlank(_ s: String?) -> String? {
        guard let t = s?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else { return nil }
        return t
    }

    /// 线索从哪来：会话写会话名（sessionTitle 是本机看到的标题，没有就用引擎给的）、账本写「<账本名> 第 N 行」、书房写文件路径。
    static func source(_ h: RecallHint, ledgerName: String, sessionTitle: String?) -> String {
        switch h.surface {
        case .sessions:
            if let t = nonBlank(sessionTitle) ?? nonBlank(h.sessionTitle) {
                return "会话「\(t)」"
            }
            let sid = h.sessionId ?? ChatEcho.sessionOfPtr(h.ptr)?.sessionId ?? ""
            return "会话 " + String(sid.suffix(10))
        case .ledger:
            // 门牌 墨:12 照账本页的写法说成「<账本名> 第 12 行」
            let shown = displayRef(h.ptr, ledgerName: ledgerName)
            return shown != h.ptr ? shown : ledgerName
        case .docs:
            guard let d = ChatEcho.docOfPtr(h.ptr) else { return "书房" }
            return "书房 · " + ChatEcho.docDisplayPath(d.path) + (d.line.map { " 第 \($0) 行" } ?? "")
        }
    }

    /// 来源、谁同步来的、时间（换成本机时间；书房没有时间）连成一行。
    static func meta(_ h: RecallHint, ledgerName: String, sessionTitle: String?) -> String {
        var parts = [source(h, ledgerName: ledgerName, sessionTitle: sessionTitle)]
        // 引擎已经写成「来自 <电脑名>」；万一只给了电脑名，补上「来自」
        if let o = nonBlank(h.origin) {
            parts.append(o.hasPrefix("来自") ? o : "来自 \(o)")
        }
        if let t = ChatEcho.time(h.t) {
            parts.append(t)
        }
        return parts.joined(separator: " · ")
    }
}

/// 线索卡摆在哪：under 按用户帧的帧号挂在那条消息下面；live 摆在进行中回合的最上面。
struct ChatRecallPlacement: Equatable {
    var under: [UInt64: [RecallHint]] = [:]
    var live: [RecallHint] = []
}

/// 点了线索卡：要打开的门牌（门牌原文抽屉用）。
struct ChatEchoTarget: Identifiable, Equatable {
    let ptr: String
    let id = UUID()
}

/// 线索卡：徽章「想起了」、等宽门牌、分值；来源、时间；正文片段（最多 160 字）。整张卡可点，点开看门牌原文。
/// 门牌原样显示（这就是模型看到、能拿去回取的写法），账本行另在来源里说成「<账本名> 第 N 行」。
struct ChatRecallCard: View {
    @Environment(\.palette) private var p
    let hint: RecallHint
    /// 来源 · 来自谁 · 时间（ChatRecall.meta）。
    let meta: String
    let onOpen: () -> Void

    var body: some View {
        let snippet = ChatRecall.snippet(hint.snippet)
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    ChatEchoBadge(text: ChatRecall.badge, color: p.accentPrimary)
                    Text(hint.ptr)
                        .font(.caption2.monospaced())
                        .foregroundStyle(p.textSecondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text("分值 " + ChatRecall.score(hint.score))
                        .font(.caption2.monospaced())
                        .foregroundStyle(p.textSecondary)
                        .lineLimit(1)
                        .layoutPriority(1)
                    Spacer(minLength: 0)
                }
                Text(meta)
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                    .lineLimit(1)
                    .truncationMode(.tail)
                if !snippet.isEmpty {
                    Text(snippet)
                        .font(.footnote)
                        .foregroundStyle(p.textPrimary)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            // 内边距照电脑端：左 14、右 11、上下 7
            .padding(EdgeInsets(top: 7, leading: 14, bottom: 7, trailing: 11))
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                ZStack {
                    p.surface2
                    p.accentPrimary.opacity(0.08)
                }
                .clipShape(RoundedRectangle(cornerRadius: 10))
            )
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(p.accentPrimary, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: accessibilityText(snippet)))
        .accessibilityHint("点开看门牌原文")
        .accessibilityIdentifier("recall_card")
    }

    /// 读屏念的一整句：想起了、门牌、来源、片段。
    private func accessibilityText(_ snippet: String) -> String {
        var s = "\(ChatRecall.badge) \(hint.ptr)，\(meta)"
        if !snippet.isEmpty { s += "。" + snippet }
        return s
    }
}
