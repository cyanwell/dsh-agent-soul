import SwiftUI

/// 设置 → 连接 → 远程灵魂（UI-CONTRACT §1.18 A，照安卓 RemoteConnectScreen.kt）：填电脑上 soul 的 ACP 地址，连上、断开，
/// 看连接状态和对方能力。
/// - 保护等级徽章常驻（明文 / 公共证书 / 已钉证书）；
/// - iOS 这一版没有「连接电脑」配对页，拿不到配对换来的设备凭证：页面写明这一点，凭证默认改用「专用凭证」（acp-token，remoteSetToken 存）；
/// - 连上以后调 onConnected（从对话页打开的这一页会借它收起自己）。
/// 这页只管连接本身；对话页用不用远程灵魂，由对话页顶上的 SoulModeSwitch 显式切换。
@MainActor
struct RemoteConnectScreen: View {
    @Environment(\.palette) private var p
    @ObservedObject private var store = RemoteSoulStore.shared
    var onConnected: (() -> Void)? = nil

    // 表单初值：上次连上时记下的参数（不含凭证）
    @State private var url: String
    @State private var pin: String
    @State private var header: String
    @State private var prefix: String
    @State private var source: String
    @State private var advanced: Bool
    // 专用凭证的明文：存完立刻清空，不回显
    @State private var token = ""
    @State private var connecting = false
    /// 存 / 清凭证后的一句提示（安卓是 Toast）。
    @State private var tokenNote: String? = nil

    init(onConnected: (() -> Void)? = nil) {
        self.onConnected = onConnected
        let saved = RemoteSoulStore.shared.prefs.endpoint
        _url = State(initialValue: saved?.url ?? "")
        _pin = State(initialValue: saved?.pin ?? "")
        _header = State(initialValue: saved?.header ?? RemoteEndpoint.defaultAuthHeader)
        _prefix = State(initialValue: saved?.prefix ?? RemoteEndpoint.defaultAuthPrefix)
        _source = State(initialValue: RemoteConnectScreen.initialSource(saved?.source))
        // 没连过（要选凭证、存专用凭证）或者改过默认值时，「高级」一开始就展开
        let custom = saved.map { s in
            !(s.pin ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                || s.header != RemoteEndpoint.defaultAuthHeader
                || s.prefix != RemoteEndpoint.defaultAuthPrefix
                || s.source != RemoteEndpoint.authSourceDevice
        } ?? true
        _advanced = State(initialValue: custom)
    }

    /// 「不带凭证」只在 debug 构建里给（#if DEBUG）。
    static var debugBuild: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    /// 凭证来源的初值：记下的优先；「不带凭证」只给 debug 构建，release 里读到它就退回专用凭证。
    /// 没记过时用专用凭证：iOS 没有「连接电脑」配对页，配对凭证拿不到。
    private static func initialSource(_ saved: String?) -> String {
        guard let s = saved else { return RemoteEndpoint.authSourceAcp }
        if s == RemoteEndpoint.authSourceNone && !debugBuild { return RemoteEndpoint.authSourceAcp }
        return s
    }

    var body: some View {
        let status = store.state.status
        let state = status?.state
        let code = status?.errorCode
        let connected = state == .connected
        let problem = remoteUrlProblem(url)
        let protection = status?.protection ?? remoteGuessProtection(url, pin)
        let pairingFailed = code == "LINK_NOT_PAIRED" || code == "LINK_UNPAIRED"
            || store.errorCode == "LINK_NOT_PAIRED" || store.errorCode == "LINK_UNPAIRED"
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                // —— 状态 ——
                SoulCard(accent: remoteStateColor(state, hasError: code != nil, p)) {
                    HStack {
                        Text("状态")
                            .font(.headline)
                            .foregroundStyle(p.textPrimary)
                        Spacer()
                        RemoteProtectionBadge(protection: protection, emptyText: "还没有地址")
                    }
                    RemoteRetryClock(status: status) { left in
                        Text("状态：" + remoteStateText(state, retryLeft: left))
                            .font(.body)
                            .foregroundStyle(remoteStateColor(state, hasError: code != nil, p))
                            .accessibilityIdentifier("remote_status")
                    }
                    if protection == .plaintext {
                        Text("局域网明文传输，只在自己信得过的网络里用。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                            .accessibilityIdentifier("remote_plaintext")
                    }
                    if connected, let name = store.state.desktopName ?? status?.agentName {
                        let version = store.state.info?.agentVersion ?? status?.agentVersion
                        Text("已连到「\(name)」" + (version.map { " · 版本 \($0)" } ?? ""))
                            .font(.body)
                            .foregroundStyle(p.textPrimary)
                            .accessibilityIdentifier("remote_connected_to")
                    }
                    if let u = status?.url {
                        Text("地址：\(u)")
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                    }
                    if let t = status?.lastOkAt {
                        Text("最近一次连上：\(t)")
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                    }
                    if let c = code {
                        Text(remoteCodeText(c, status?.errorDetail))
                            .font(.footnote)
                            .foregroundStyle(p.err)
                            .accessibilityIdentifier("remote_status_error")
                    }
                    if pairingFailed || source == RemoteEndpoint.authSourceDevice {
                        RemotePairingNote(failed: pairingFailed)
                    }
                    Text(store.prefs.remoteMode
                        ? "对话页现在用的是远程灵魂；到对话页顶上点「本机灵魂」切回，切回不会断开这条连接。"
                        : "对话页现在用的是本机灵魂：到对话页顶上点「远程灵魂」才会用这条连接。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                }

                // —— 地址和鉴权 ——
                SoulCard {
                    Text("电脑上的 soul")
                        .font(.headline)
                        .foregroundStyle(p.textPrimary)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("地址")
                            .font(.subheadline)
                            .foregroundStyle(p.textSecondary)
                        TextField("ws://局域网IP:端口/api/acp/ws", text: $url)
                            .textFieldStyle(.roundedBorder)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .overlay(RoundedRectangle(cornerRadius: 6).stroke(problem != nil ? p.err : Color.clear, lineWidth: 1))
                            .accessibilityIdentifier("remote_url")
                        Text(problem ?? remoteUrlHint(url, pin))
                            .font(.caption)
                            .foregroundStyle(problem != nil ? p.err : p.textMuted)
                    }
                    Button {
                        advanced.toggle()
                    } label: {
                        HStack {
                            Text("高级：证书指纹、鉴权")
                                .font(.body.weight(.medium))
                                .foregroundStyle(p.textPrimary)
                            Spacer()
                            Image(systemName: advanced ? "chevron.down" : "chevron.right")
                                .foregroundStyle(p.textMuted)
                                .accessibilityLabel(advanced ? "收起高级设置" : "展开高级设置")
                        }
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("remote_advanced")
                    if advanced {
                        advancedFields
                    }
                    HStack(spacing: 12) {
                        Button(connecting ? "连接中…" : (connected ? "重新连接" : "连接")) { doConnect() }
                            .buttonStyle(.borderedProminent)
                            .disabled(connecting || url.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || problem != nil)
                            .accessibilityIdentifier("remote_connect")
                        // 连着、在连、在重连、暂停都能断开（断开也停掉自动重连）
                        Button("断开") { store.disconnect() }
                            .buttonStyle(.bordered)
                            .disabled(state == nil || state == .disconnected)
                            .accessibilityIdentifier("remote_disconnect")
                    }
                    if let e = store.error {
                        HStack(alignment: .top) {
                            Text(e)
                                .font(.footnote)
                                .foregroundStyle(p.err)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .accessibilityIdentifier("remote_error")
                            Button("知道了") { store.dismissError() }
                                .font(.footnote)
                        }
                    }
                }

                // —— 对方是谁、能做什么（握手结果，断开后保留上一次的）——
                if let info = store.state.info {
                    RemoteInfoCard(info: info, desktopName: store.state.desktopName, connected: connected)
                }

                SoulCard {
                    Text("远程灵魂是什么")
                        .font(.headline)
                        .foregroundStyle(p.textPrimary)
                    Group {
                        Text("手机只当界面，经 ACP 连电脑上的 soul：灵魂、模型、费用、工具都在电脑那边，手机的供应商设置不参与。")
                        Text("和本机灵魂分开：在对话页顶上显式切换。电脑离线时只显示断开和重连，不会改由本机灵魂回答。")
                        Text("凭证只放在连接请求的头里，绝不进地址。iOS 这一版还没有「连接电脑」配对，拿不到配对换来的设备凭证：请用电脑端 ACP 适配器给的专用凭证。")
                        Text("切到后台超过 30 秒会断开，回到前台自动重连；电脑上在跑的回合不受影响。")
                    }
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                }
            }
            .padding(16)
        }
        .background(p.surface0.ignoresSafeArea())
        .navigationTitle("远程灵魂")
        .navigationBarTitleDisplayMode(.inline)
        .task { store.refreshStatus() }
        // 引擎记得上次连上的地址（config/link.json）；App 这边没记时拿来填
        .onChange(of: status?.url) { u in
            if url.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, let v = u { url = v }
        }
        // 地址、证书指纹去掉首尾空白（前缀不去：「Bearer 」末尾的空格是有意的）
        .onChange(of: url) { v in
            let t = v.trimmingCharacters(in: .whitespacesAndNewlines)
            if t != v { url = t }
        }
        .onChange(of: pin) { v in
            let t = v.trimmingCharacters(in: .whitespacesAndNewlines)
            if t != v { pin = t }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_connect_page")
    }

    /// 「高级」：证书指纹、鉴权头名、前缀、凭证来源（§1.18 A 的 pin 和 RemoteAuth）。
    private var advancedFields: some View {
        VStack(alignment: .leading, spacing: 10) {
            LabeledField(
                title: "证书指纹 pin（可不填）",
                text: $pin,
                id: "remote_pin",
                placeholder: "sha256/…",
                hint: "自签证书必须填：服务器证书公钥（SPKI）的 SHA-256，base64，可带 sha256/ 前缀；填了就只认这个公钥。Cloudflare Tunnel、Tailscale 这类隧道用公共证书、还会定期换，不用填。ws:// 不填。"
            )
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            LabeledField(
                title: "鉴权头名",
                text: $header,
                id: "remote_auth_header",
                placeholder: RemoteEndpoint.defaultAuthHeader,
                hint: "凭证放在连接请求的这个头里。不能是 Host、Origin、Connection、Upgrade、Content-Length，也不能以 Sec-WebSocket- 开头；空着用 \(RemoteEndpoint.defaultAuthHeader)。"
            )
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            LabeledField(
                title: "前缀（可不填）",
                text: $prefix,
                id: "remote_auth_prefix",
                placeholder: "比如 Bearer 加一个空格",
                hint: "放在凭证前面，最多 32 个字符，只能是英文字母、数字、符号和空格。"
            )
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            Text("凭证从哪来")
                .font(.footnote.weight(.medium))
                .foregroundStyle(p.textPrimary)
            RemoteFlow(spacing: 8) {
                RemoteChip(label: "配对凭证", selected: source == RemoteEndpoint.authSourceDevice) {
                    source = RemoteEndpoint.authSourceDevice
                }
                .accessibilityIdentifier("remote_source_device")
                RemoteChip(label: "专用凭证", selected: source == RemoteEndpoint.authSourceAcp) {
                    source = RemoteEndpoint.authSourceAcp
                }
                .accessibilityIdentifier("remote_source_acp")
                if RemoteConnectScreen.debugBuild {
                    RemoteChip(label: "不带", selected: source == RemoteEndpoint.authSourceNone, accent: p.warn) {
                        source = RemoteEndpoint.authSourceNone
                    }
                    .accessibilityIdentifier("remote_source_none")
                }
            }
            Text(sourceNote)
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            if source == RemoteEndpoint.authSourceAcp {
                VStack(alignment: .leading, spacing: 4) {
                    Text("专用凭证")
                        .font(.subheadline)
                        .foregroundStyle(p.textSecondary)
                    SecureField("粘贴电脑端给的凭证", text: $token)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("remote_token")
                    Text("明文只经过这一次，存进钥匙串加密；存过的不回显，重新存会覆盖。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
                HStack(spacing: 12) {
                    Button("存凭证") {
                        let t = token.trimmingCharacters(in: .whitespacesAndNewlines)
                        token = ""
                        tokenNote = nil
                        store.setToken(t) { tokenNote = "专用凭证已存（不回显）" }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("remote_token_save")
                    Button("清掉已存的") {
                        tokenNote = nil
                        store.setToken(nil) { tokenNote = "专用凭证已清掉" }
                    }
                    .buttonStyle(.borderless)
                    .accessibilityIdentifier("remote_token_clear")
                }
                if let n = tokenNote {
                    Text(n)
                        .font(.footnote)
                        .foregroundStyle(p.ok)
                        .accessibilityIdentifier("remote_token_note")
                }
            }
            // 定时同步间隔（FFI 20 §1.20 E）：UI/Ffi20/Ffi20Views.swift
            RemoteSyncIntervalSection(engine: AppModel.shared.engine)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_advanced_fields")
    }

    private var sourceNote: String {
        switch source {
        case RemoteEndpoint.authSourceAcp:
            return "专用凭证：电脑端 ACP 适配器单独给的凭证，存在这台手机的钥匙串里。"
        case RemoteEndpoint.authSourceNone:
            return "不带凭证：只在调试版里有，连本机测试用的 agent。"
        default:
            return "配对凭证：「连接电脑」配对时换来的设备凭证，和局域网手机通道同一份。iOS 这一版还没有「连接电脑」，这一项拿不到凭证，一般连不上。"
        }
    }

    private func doConnect() {
        store.dismissError()
        connecting = true
        let trimmedHeader = header.trimmingCharacters(in: .whitespacesAndNewlines)
        let ep = RemoteEndpoint(
            url: url.trimmingCharacters(in: .whitespacesAndNewlines),
            pin: pin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : pin.trimmingCharacters(in: .whitespacesAndNewlines),
            header: trimmedHeader.isEmpty ? RemoteEndpoint.defaultAuthHeader : trimmedHeader,
            // 前缀不去空格：「Bearer 」末尾的空格是有意的
            prefix: prefix,
            source: source
        )
        store.connect(ep) { ok in
            connecting = false
            if ok {
                onConnected?()
            } else {
                store.refreshStatus()
            }
        }
    }
}

/// 握手结果：电脑名、版本、对方声明的能力，以及缺能力时的降级说明（§1.18 A、H）。
struct RemoteInfoCard: View {
    @Environment(\.palette) private var p
    let info: RemoteAgentInfo
    let desktopName: String?
    let connected: Bool

    private var notes: [String] {
        var out: [String] = []
        if info.ext == nil {
            out.append("对方不是新版 soul（第三方 agent 或旧版电脑端）：不显示扩展功能；断线后要整份重新载入；手动重发前会先提示可能重复发送。")
        }
        if !info.loadSession && info.resume { out.append("对方只能接回会话、不回放历史：断线期间的内容要到电脑上看。") }
        if !info.loadSession && !info.resume { out.append("对方既不能载入历史也不能接回：只能看这次连接里新开的会话。") }
        if !info.listSessions { out.append("对方不能列出会话：会话列表里看不到电脑上已有的会话，但可以新建。") }
        return out
    }

    var body: some View {
        SoulCard(accent: connected ? p.ok : p.textMuted) {
            Text(connected ? "对方" : "对方（上次连上时）")
                .font(.headline)
                .foregroundStyle(p.textPrimary)
            Text(desktopName ?? info.agentName)
                .font(.body.bold())
                .foregroundStyle(p.textPrimary)
                .accessibilityIdentifier("remote_desktop_name")
            Text("版本 \(info.agentVersion) · ACP 协议 v\(info.protocolVersion)" + ((desktopName != nil && desktopName != info.agentName) ? " · \(info.agentName)" : ""))
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            capability(info.loadSession, "能载入历史", "不能载入历史", "remote_cap_load")
            capability(info.listSessions, "能列出电脑上的会话", "不能列出会话", "remote_cap_list")
            capability(info.resume, "能接回会话", "不能接回会话", "remote_cap_resume")
            capability(info.ext != nil, info.ext.map { "有 soul 扩展（第 \($0.version) 版）" } ?? "", "没有 soul 扩展", "remote_cap_ext")
            let n = notes
            if !n.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(n.enumerated()), id: \.offset) { _, t in
                        Text(t)
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("remote_degrade")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_info")
    }

    private func capability(_ on: Bool, _ yes: String, _ no: String, _ id: String) -> some View {
        HStack(spacing: 8) {
            RemoteDot(color: on ? p.ok : p.textMuted)
            Text(on ? yes : no)
                .font(.footnote)
                .foregroundStyle(on ? p.textPrimary : p.textMuted)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(id)
    }
}

/// 远程灵魂默认要用「连接电脑」配对换来的凭证；iOS 这一版没有配对页，只能写明原因、请用户改用专用凭证。
struct RemotePairingNote: View {
    @Environment(\.palette) private var p
    let failed: Bool

    var body: some View {
        Text(failed
            ? "这台手机没有可用的配对凭证：iOS 这一版还没有「连接电脑」配对页，没法在手机上配对。请到「高级」里改用「专用凭证」，存上电脑端 ACP 适配器给的凭证再连。"
            : "iOS 这一版还没有「连接电脑」配对页，拿不到配对凭证：用配对凭证一般连不上。请到「高级」里改用「专用凭证」。")
            .font(.footnote)
            .foregroundStyle(p.warn)
            .accessibilityIdentifier("remote_pairing")
    }
}

/// 保护等级徽章（§1.18 A：常驻标清楚）。没有地址时写 emptyText。
struct RemoteProtectionBadge: View {
    @Environment(\.palette) private var p
    let protection: RemoteProtectionLevel?
    var emptyText: String = "没有地址"

    var body: some View {
        Group {
            switch protection {
            case .plaintext?: RemoteBadge(text: "局域网明文", color: p.warn)
            case .publicCa?: RemoteBadge(text: "公共证书", color: p.ok)
            case .pinned?: RemoteBadge(text: "已钉证书", color: p.ok)
            case nil: RemoteBadge(text: emptyText, color: p.textMuted)
            }
        }
        .accessibilityIdentifier("remote_protection")
    }
}

/// Reconnecting 时「还有几秒重试」：retryInMs 是引擎推状态那一刻的值，这里按本地时钟往下数。
/// content 收到剩余秒数；不在重连时是 nil。
struct RemoteRetryClock<Content: View>: View {
    let status: RemoteLinkStatus?
    @ViewBuilder var content: (Int64?) -> Content
    @State private var deadline: Date? = nil

    var body: some View {
        Group {
            if let d = deadline {
                TimelineView(.periodic(from: Date(), by: 0.5)) { ctx in
                    content(Int64(max(0, d.timeIntervalSince(ctx.date)).rounded(.up)))
                }
            } else {
                content(nil)
            }
        }
        .onAppear { reset() }
        .onChange(of: status) { _ in reset() }
    }

    private func reset() {
        if let s = status, s.state == .reconnecting, let ms = s.retryInMs {
            deadline = Date().addingTimeInterval(Double(ms) / 1000)
        } else {
            deadline = nil
        }
    }
}

func remoteStateColor(_ state: RemoteLinkState?, hasError: Bool, _ p: SoulPalette) -> Color {
    guard let s = state else { return hasError ? p.err : p.textMuted }
    switch s {
    case .connected: return p.ok
    case .connecting, .reconnecting: return p.warn
    case .paused: return p.textMuted
    case .disconnected: return hasError ? p.err : p.textMuted
    }
}

func remoteStateText(_ state: RemoteLinkState?, retryLeft: Int64?) -> String {
    guard let s = state else { return "未连接" }
    switch s {
    case .disconnected: return "未连接"
    case .connecting: return "连接中…"
    case .connected: return "已连上"
    case .reconnecting:
        guard let left = retryLeft else { return "断线了，正在重连…" }
        return left > 0 ? "断线了，\(left) 秒后重试" : "断线了，正在重试…"
    case .paused: return "已暂停：切到后台时断开了，回到前台会自动重连"
    }
}

/// 按填的地址推保护等级（还没连过、或者正在改地址时用）。
func remoteGuessProtection(_ url: String, _ pin: String) -> RemoteProtectionLevel? {
    let u = url.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    if u.hasPrefix("ws://") { return .plaintext }
    if u.hasPrefix("wss://") {
        return pin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .publicCa : .pinned
    }
    return nil
}

func remoteUrlHint(_ url: String, _ pin: String) -> String {
    let pinGiven = !pin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    guard let g = remoteGuessProtection(url, pin) else {
        return "局域网写 ws://局域网IP:端口/api/acp/ws；隧道写 wss://主机名/api/acp/ws"
    }
    switch g {
    case .plaintext:
        return "局域网明文（ws://）：只收局域网 IP，只在自己信得过的网络里用" + (pinGiven ? "；ws:// 不用证书指纹，到「高级」里清掉" : "")
    case .publicCa:
        return "加密（wss://），按公共证书校验；自签证书要到「高级」里填证书指纹"
    case .pinned:
        return "加密（wss://），只认「高级」里填的证书指纹"
    }
}

/// 只做格式上的粗查（局域网 IP、pin 这些由引擎校验，报错再翻成人话）。
func remoteUrlProblem(_ url: String) -> String? {
    let u = url.trimmingCharacters(in: .whitespacesAndNewlines)
    if u.isEmpty { return nil }
    let lower = u.lowercased()
    if lower.hasPrefix("http://") || lower.hasPrefix("https://") { return "这一期只支持 ws:// 和 wss://，不支持 http(s)://" }
    if !lower.hasPrefix("ws://") && !lower.hasPrefix("wss://") { return "要以 ws:// 或 wss:// 开头" }
    if u.contains("?") || u.contains("#") { return "地址里不能带问号参数或 # 片段" }
    if let r = u.range(of: "://") {
        let afterScheme = u[r.upperBound...]
        let authority = afterScheme.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false).first ?? afterScheme[...]
        if authority.contains("@") { return "地址里不能带用户名密码：凭证走鉴权头，不进地址" }
    }
    return nil
}
