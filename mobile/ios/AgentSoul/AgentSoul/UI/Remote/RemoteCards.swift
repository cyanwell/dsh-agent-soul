import SwiftUI
import UIKit

/*
 * 远程回合的审批卡和提问卡（UI-CONTRACT §1.18 E，照安卓 RemoteCards.kt）。
 * - 审批：只有「允许一次」「拒绝」，不给「总是允许 / 总是拒绝」（那会改电脑端的策略，只能在电脑上点）。
 * - 提问：form 模式按平铺的受限 JSON Schema 画表单，先在本地校验（必填、范围、枚举、格式）再交给引擎，
 *   引擎还会再校验一遍（解析和校验在 RemoteForm.swift）；url 模式先给用户看主机名和完整网址，
 *   同意并二次确认后才交给系统浏览器打开（UIApplication.open），不用 App 内的 WebView，也不预取。
 */

// —— 审批卡 ——

/// 远程审批卡。点了任一按钮就先把两个按钮都置灰（防连点），卡片由状态中心收起。
/// - onAnswer：true = 允许一次；false = 拒绝（对方没给「拒绝一次」时，引擎改走「停下这一轮」）。
/// - onLocate：有 toolKey 且时间线里找得到那一项时给：滚到那个工具调用。
@MainActor
struct RemotePermissionCard: View {
    @Environment(\.palette) private var p
    let request: RemoteApproval
    let onAnswer: (Bool) -> Void
    var onLocate: (() -> Void)? = nil
    @State private var answered = false

    var body: some View {
        let high = request.level == "L3"
        let accent = high ? p.err : p.warn
        VStack(alignment: .leading, spacing: 6) {
            RemoteFlow {
                RemoteBadge(text: "电脑上的灵魂要你批准", color: accent)
                // 第三方 agent 不给等级（level = nil）：照常显示，只是没有这个徽章
                if let level = request.level {
                    levelBadge(level)
                        .accessibilityIdentifier("remote_permission_level")
                }
                if let kind = request.toolKind {
                    RemoteBadge(text: remoteToolKindLabel(kind), color: p.accentSecondary)
                        .accessibilityIdentifier("remote_permission_kind")
                }
            }
            Text(request.title)
                .font(.body.bold())
                .foregroundStyle(p.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("remote_permission_title")
            if high {
                Text("L3：高风险操作，看清楚再批。")
                    .font(.footnote.bold())
                    .foregroundStyle(p.err)
            }
            RemoteFlow(spacing: 8) {
                Button("允许一次") {
                    answered = true
                    onAnswer(true)
                }
                .buttonStyle(.borderedProminent)
                .disabled(!request.canAllow || answered)
                .accessibilityIdentifier("remote_allow")
                Button {
                    answered = true
                    onAnswer(false)
                } label: {
                    if request.canReject {
                        Text("拒绝")
                    } else {
                        Text("拒绝并停下这一轮")
                            .foregroundStyle(answered ? p.textMuted : p.err)
                    }
                }
                .buttonStyle(.bordered)
                .disabled(answered)
                .accessibilityIdentifier("remote_reject")
                if let locate = onLocate {
                    Button("看是哪一步", action: locate)
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("remote_locate_tool")
                }
            }
            if !request.canAllow {
                Text("对方没给「允许一次」选项：只能拒绝，或者到电脑上处理。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                    .accessibilityIdentifier("remote_allow_note")
            }
            if !request.canReject {
                Text("对方没给「拒绝一次」选项：在这里拒绝会停下这一轮（和点「停止」一样）。")
                    .font(.caption2)
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("remote_reject_note")
            }
            Text("「总是允许 / 总是拒绝」会改电脑端的策略，只能在电脑上点。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
        .padding(.leading, 15)
        .padding(.trailing, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 10).fill(accent.opacity(high ? 0.14 : (p.isLight ? 0.06 : 0.09))))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(high ? accent : Color.clear, lineWidth: 1.5))
        .overlay(alignment: .leading) {
            Rectangle().fill(accent).frame(width: high ? 4 : 3)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_permission")
    }

    @ViewBuilder
    private func levelBadge(_ level: String) -> some View {
        switch level {
        case "L3": RemoteBadge(text: "L3 高风险", color: p.err)
        case "L2": RemoteBadge(text: "L2", color: p.warn)
        case "L1": RemoteBadge(text: "L1", color: p.accentSecondary)
        default: RemoteBadge(text: level, color: p.textMuted)
        }
    }
}

// —— 提问卡 ——

/// 远程提问卡（form / url 两种模式）。
/// - onAnswer：用户点了提交 / 同意并打开（accept）、拒绝（decline）、取消（cancel）。表单模式 accept 时带 contentJson。
/// - error：上一次答复失败的说明（比如引擎报 REMOTE_FORM_INVALID）：卡片留着，写在按钮上面，改好可以再交。
/// - busy：答复正在送出：按钮置灰，防连点。
/// - form：表单的填写状态（页面按 requestKey 留着它，卡片滚出屏幕再滚回来，填的东西不丢）。
@MainActor
struct RemoteElicitationCard: View {
    @Environment(\.palette) private var p
    let request: RemoteQuestion
    let onAnswer: (RemoteElicitReply, String?) -> Void
    var error: String? = nil
    var busy: Bool = false
    @ObservedObject var form: RemoteFormState
    /// url 模式的二次确认框。
    @State private var consent = false
    /// 交给系统浏览器没成功时的说明。
    @State private var openFailed: String? = nil

    var body: some View {
        let isForm = request.mode == "form"
        let isUrl = request.mode == "url"
        let link = remoteParseElicitUrl(request.url)
        VStack(alignment: .leading, spacing: 8) {
            RemoteBadge(text: isUrl ? "电脑上的灵魂想让你打开一个网页" : "电脑上的灵魂在问你", color: p.accentPrimary)
            if !request.message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(request.message)
                    .font(.body)
                    .foregroundStyle(p.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("remote_elicit_message")
            }
            if isForm {
                RemoteFormBody(form: form, enabled: !busy)
            } else if isUrl {
                RemoteUrlBody(link: link)
            } else {
                Text("手机看不懂这种提问（\(request.mode)）：只能拒绝或取消，或者到电脑上答。")
                    .font(.footnote)
                    .foregroundStyle(p.warn)
            }
            if let e = error {
                Text(e)
                    .font(.footnote)
                    .foregroundStyle(p.err)
                    .accessibilityIdentifier("remote_elicit_error")
            }
            if let e = openFailed {
                Text(e)
                    .font(.footnote)
                    .foregroundStyle(p.err)
            }
            RemoteFlow(spacing: 8) {
                if isForm {
                    Button("提交") {
                        // 本地先校验，不合格就不发，错误挂到各字段上
                        if let json = form.submit() {
                            onAnswer(.accept, json)
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(busy || form.schema == nil)
                    .accessibilityIdentifier("remote_elicit_accept")
                }
                if isUrl {
                    Button("同意并打开") {
                        openFailed = nil
                        consent = true
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(busy || !link.openable)
                    .accessibilityIdentifier("remote_url_consent")
                }
                Button("拒绝") { onAnswer(.decline, nil) }
                    .buttonStyle(.bordered)
                    .disabled(busy)
                    .accessibilityIdentifier("remote_elicit_decline")
                Button("取消") { onAnswer(.cancel, nil) }
                    .buttonStyle(.borderless)
                    .disabled(busy)
                    .accessibilityIdentifier("remote_elicit_cancel")
            }
            Text("拒绝＝明确不给；取消＝这次先不答。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
        .padding(.leading, 15)
        .padding(.trailing, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.accentPrimary.opacity(p.isLight ? 0.05 : 0.08)))
        .overlay(alignment: .leading) {
            Rectangle().fill(p.accentPrimary).frame(width: 3)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_elicitation")
        // 二次确认：主机名和完整网址再给一遍，点「打开」才交给系统浏览器
        .alert("用浏览器打开 \(link.host ?? "")？", isPresented: $consent) {
            Button("打开") { openLink(link) }
                .accessibilityIdentifier("remote_url_open")
            Button("算了", role: .cancel) {}
                .accessibilityIdentifier("remote_url_back")
        } message: {
            Text("会用系统浏览器打开这个主机：\n\(link.host ?? "")\n\(link.url)\n不在 App 里打开。网页那边办完以后，电脑会自己收到结果。")
        }
    }

    /// 交给系统浏览器。打开了才算同意；打不开就不答，卡片留着。
    private func openLink(_ link: RemoteElicitUrl) {
        guard link.openable, let url = link.launchURL else {
            openFailed = "没找到能打开网址的浏览器"
            return
        }
        Task { @MainActor in
            let ok = await UIApplication.shared.open(url, options: [:])
            if ok {
                onAnswer(.accept, nil)
            } else {
                openFailed = "没找到能打开网址的浏览器"
            }
        }
    }
}

/// url 模式：主机名醒目、完整网址照原样；不是 http(s) 的不给打开。只是文字，不预取。
struct RemoteUrlBody: View {
    @Environment(\.palette) private var p
    let link: RemoteElicitUrl

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("要打开的网站")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            Text(link.host ?? "（看不出主机名）")
                .font(.title3.bold())
                .foregroundStyle(link.openable ? p.textPrimary : p.err)
                .textSelection(.enabled)
                .accessibilityIdentifier("remote_url_host")
            // 国际化域名：给出编码后的样子，提防长得像的仿冒网站
            if let ascii = link.asciiHost, ascii != link.host {
                Text("主机名里有非英文字符，编码后是 \(ascii)，留意长得像的仿冒网站。")
                    .font(.footnote)
                    .foregroundStyle(p.warn)
            }
            if link.hasUserInfo {
                Text("网址里带了「@」前面的一段：真正打开的是上面这个主机。")
                    .font(.footnote)
                    .foregroundStyle(p.warn)
            }
            Text(link.url.isEmpty ? "（没给网址）" : link.url)
                .font(.footnote.monospaced())
                .foregroundStyle(p.textSecondary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("remote_url_full")
            if !link.openable {
                Text("这不是 http(s) 网页地址，手机不打开。")
                    .font(.footnote)
                    .foregroundStyle(p.err)
            } else if !link.secure {
                Text("不是 https：传输不加密。")
                    .font(.footnote)
                    .foregroundStyle(p.warn)
            }
            Text("同意后用系统浏览器打开，不在 App 里打开，也不会预先加载。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
    }
}

/// 表单本体：标题、说明、各字段、必填说明和错误汇总。
@MainActor
struct RemoteFormBody: View {
    @Environment(\.palette) private var p
    @ObservedObject var form: RemoteFormState
    let enabled: Bool

    var body: some View {
        if let schema = form.schema {
            VStack(alignment: .leading, spacing: 10) {
                if let t = schema.title {
                    Text(t)
                        .font(.subheadline.bold())
                        .foregroundStyle(p.textPrimary)
                }
                if let d = schema.description {
                    Text(d)
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                }
                if schema.fields.isEmpty {
                    Text("这张表没有要填的项，点「提交」就是同意。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                }
                ForEach(Array(schema.fields.enumerated()), id: \.offset) { _, f in
                    RemoteFormFieldView(field: f, form: form, enabled: enabled)
                }
                if schema.fields.contains(where: { $0.required }) {
                    Text("带 * 的是必填项。看一遍、改好再提交。")
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                if !form.errors.isEmpty {
                    Text("有 \(form.errors.count) 项要改，改好再提交（没有发出去）。")
                        .font(.footnote)
                        .foregroundStyle(p.err)
                        .accessibilityIdentifier("remote_form_errors")
                }
            }
        } else {
            Text("表单格式看不懂：只能拒绝或取消，或者到电脑上答。")
                .font(.footnote)
                .foregroundStyle(p.err)
                .accessibilityIdentifier("remote_form_unreadable")
        }
    }
}

/// 表单的一项。输入控件的无障碍标识是 remote_field_<字段名>；选项是 remote_field_<字段名>_<值>。
@MainActor
struct RemoteFormFieldView: View {
    @Environment(\.palette) private var p
    let field: RemoteFormField
    @ObservedObject var form: RemoteFormState
    let enabled: Bool

    private var tag: String { "remote_field_\(field.name)" }

    private var textBinding: Binding<String> {
        Binding(
            get: { form.texts[field.name] ?? "" },
            set: { form.setText(field.name, $0) }
        )
    }

    private var boolBinding: Binding<Bool> {
        Binding(
            get: { form.bools[field.name] ?? false },
            set: { form.bools[field.name] = $0 }
        )
    }

    var body: some View {
        let err = form.errors[field.name]
        switch field.type {
        case .text, .number, .integer:
            // 普通文字可以多行；有格式要求的、数字都是单行
            let multi = field.type == .text && field.format == nil
            let hint = err ?? remoteFieldHint(field)
            VStack(alignment: .leading, spacing: 4) {
                Text(field.required ? "\(field.label) *" : field.label)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(p.textSecondary)
                Group {
                    if multi {
                        TextField(field.label, text: textBinding, axis: .vertical)
                            .lineLimit(1...5)
                    } else {
                        TextField(field.label, text: textBinding)
                    }
                }
                .textFieldStyle(.roundedBorder)
                .keyboardType(keyboard)
                .textInputAutocapitalization(field.type == .text && field.format == nil ? .sentences : .never)
                .autocorrectionDisabled(field.format != nil || field.type != .text)
                .disabled(!enabled)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(err != nil ? p.err : Color.clear, lineWidth: 1))
                .accessibilityIdentifier(tag)
                if let h = hint {
                    Text(h)
                        .font(.caption2)
                        .foregroundStyle(err != nil ? p.err : p.textMuted)
                }
            }
        case .choice, .multi:
            VStack(alignment: .leading, spacing: 4) {
                label
                RemoteFlow(spacing: 6, lineSpacing: 6) {
                    ForEach(Array(field.choices.enumerated()), id: \.offset) { _, c in
                        RemoteChip(label: c.label, selected: picked(c.value), enabled: enabled) {
                            form.pick(field, c.value)
                        }
                        .accessibilityIdentifier("\(tag)_\(c.value)")
                    }
                }
                if let note = err ?? (field.type == .multi ? remoteRangeHint(field) : nil) {
                    Text(note)
                        .font(.caption2)
                        .foregroundStyle(err != nil ? p.err : p.textMuted)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(tag)
        case .boolean:
            HStack {
                VStack(alignment: .leading, spacing: 2) { label }
                Spacer(minLength: 8)
                Toggle(field.label, isOn: boolBinding)
                    .labelsHidden()
                    .disabled(!enabled)
                    .accessibilityIdentifier(tag)
            }
        case .unsupported:
            VStack(alignment: .leading, spacing: 2) {
                label
                Text("这一项的类型手机上填不了" + (field.required ? "（必填：只能拒绝、取消，或者到电脑上答）" : "（选填，不填就是）"))
                    .font(.footnote)
                    .foregroundStyle(p.warn)
                if let e = err {
                    Text(e)
                        .font(.caption2)
                        .foregroundStyle(p.err)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(tag)
        }
    }

    /// 字段名（必填带红色 *）和说明。
    @ViewBuilder
    private var label: some View {
        HStack(spacing: 2) {
            Text(field.label)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(p.textPrimary)
            if field.required {
                Text("*")
                    .font(.subheadline.bold())
                    .foregroundStyle(p.err)
            }
        }
        if let d = field.description {
            Text(d)
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
    }

    private func picked(_ value: String) -> Bool {
        if field.type == .multi {
            return (form.multis[field.name] ?? []).contains(value)
        }
        return form.texts[field.name] == value
    }

    private var keyboard: UIKeyboardType {
        if field.type == .integer || field.type == .number { return .numbersAndPunctuation }
        switch field.format ?? "" {
        case "email": return .emailAddress
        case "uri": return .URL
        default: return .default
        }
    }
}
