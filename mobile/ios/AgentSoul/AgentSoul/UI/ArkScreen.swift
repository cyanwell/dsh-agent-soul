import SwiftUI
import UniformTypeIdentifiers

// 设置 → 灵魂方舟：导出（G14，同安卓 Settings.kt ArkScreen；UI-CONTRACT §1.7、§3.1 第 5 条）。
// - 拦不拦由引擎的扫描决定：扫到密钥时一个字节都不写，这里只列出位置和类型（不给原文）；
// - 没被拦：引擎先打包到缓存目录，这里用系统的「存储到文件」（.fileExporter）让用户选位置；
//   不管存成、取消还是失败，都删掉缓存里那一份。
// 没用 ShareLink：它没有完成回调，没法在分享完之后删掉缓存。

/// 交给 .fileExporter 的导出包。写出时一次读进内存（.immediate），之后缓存里那份随时可以删。
struct ArkFile: FileDocument {
    static let tarType: UTType = UTType(filenameExtension: "tar") ?? .data
    static var readableContentTypes: [UTType] { [tarType] }

    let url: URL

    init(url: URL) {
        self.url = url
    }

    /// 只导出，不从文件读回来。
    init(configuration: ReadConfiguration) throws {
        throw CocoaError(.featureUnsupported)
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        try FileWrapper(url: url, options: .immediate)
    }
}

@MainActor
final class ArkModel: ObservableObject {
    let engine: EngineApi
    @Published var result: ExportResult? = nil
    @Published var working = false
    @Published var error: String? = nil
    @Published var notice: String? = nil
    /// 系统保存面板是否弹着。
    @Published var exporting = false
    @Published var document: ArkFile? = nil
    @Published var ledgerName = defaultLedgerName

    init(engine: EngineApi) {
        self.engine = engine
    }

    func load() async {
        if let s = try? await engine.status() { ledgerName = s.ledgerName }
    }

    /// 先导出到缓存目录；扫到密钥就整个拦下（result.blocked 非空），否则弹系统保存面板。
    func export() {
        cleanup()
        result = nil
        error = nil
        notice = nil
        working = true
        Task {
            do {
                let r = try await engine.exportBundle()
                result = r
                if !r.isBlocked, let url = r.fileURL {
                    document = ArkFile(url: url)
                    exporting = true
                }
            } catch {
                self.error = describeError(error)
            }
            working = false
        }
    }

    /// 保存面板的结果：存成了给提示，取消了说一声；都删掉缓存里那份。
    func finished(_ outcome: Result<URL, Error>) {
        switch outcome {
        case let .success(url):
            let files = result?.files ?? 0
            notice = "已导出 \(files) 个文件（\(Self.size(result?.bytes ?? 0))），存为「\(url.lastPathComponent)」"
        case let .failure(e):
            if let c = e as? CocoaError, c.code == .userCancelled {
                notice = "没有保存，这次打的包已经删掉"
            } else {
                error = "保存没成功：\(e.localizedDescription)"
            }
        }
        cleanup()
    }

    /// 保存面板关掉了（iOS 16 取消时不一定回调 finished）：删掉缓存里那份。重复调没关系。
    func panelClosed() {
        if document != nil && notice == nil && error == nil {
            notice = "没有保存，这次打的包已经删掉"
        }
        cleanup()
    }

    /// 删掉缓存里的导出包（不管存没存成）。
    func cleanup() {
        if let url = document?.url ?? result?.fileURL {
            try? FileManager.default.removeItem(at: url)
        }
        document = nil
    }

    static func size(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }

    var defaultFilename: String {
        document?.url.deletingPathExtension().lastPathComponent ?? "AgentSoul-方舟"
    }
}

@MainActor
struct ArkScreen: View {
    @StateObject private var model: ArkModel
    @Environment(\.palette) private var p

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: ArkModel(engine: engine))
    }

    private func kindLabel(_ kind: String) -> String {
        switch kind {
        case "api-key": return "API Key"
        case "bearer-token": return "Bearer 令牌"
        case "private-key": return "私钥"
        default: return kind
        }
    }

    /// 被拦时的说明（同安卓：一段文字，列出前几处位置）。
    private func blockedText(_ r: ExportResult) -> String {
        let shown = r.blocked.prefix(8).map { "· \(displayRef($0.location, ledgerName: model.ledgerName))（\(kindLabel($0.kind))）" }
        var s = "导出被拦下：在 \(r.blocked.count) 处发现疑似密钥，一个字节都没写。\n" + shown.joined(separator: "\n")
        if r.blocked.count > shown.count { s += "\n…… 另外还有 \(r.blocked.count - shown.count) 处" }
        return s
    }

    var body: some View {
        List {
            Section {
                Text("只打包书房、账本、会话、hub、事件层；config/（密钥）永不出包。扫到任何密钥会整个拦下。")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                Button(model.working ? "正在打包…" : "导出") { model.export() }
                    .disabled(model.working)
                    .accessibilityIdentifier("export_button")
            } header: {
                Text("导出（存到「文件」）")
            }
            if let r = model.result {
                Section {
                    if r.isBlocked {
                        Text(blockedText(r))
                            .font(.footnote)
                            .foregroundStyle(p.err)
                            .textSelection(.enabled)
                            .accessibilityIdentifier("export_blocked")
                        Text("怎么办：到上面这些位置把密钥删掉，或换成占位符，再导出一次。手机上配的 API Key 存在钥匙串里，本来就不出包；扫到的是写进了正文、笔记或配置文本里的。")
                            .font(.caption)
                            .foregroundStyle(p.textSecondary)
                    } else {
                        Text("打包好了：\(r.files) 个文件，\(ArkModel.size(r.bytes))")
                            .font(.footnote)
                            .foregroundStyle(p.textPrimary)
                            .accessibilityIdentifier("export_summary")
                        if !r.excluded.isEmpty {
                            Text("没打进包：" + r.excluded.joined(separator: "、"))
                                .font(.caption)
                                .foregroundStyle(p.textMuted)
                        }
                    }
                } header: {
                    Text("结果")
                }
            }
            if model.notice != nil || model.error != nil {
                Section {
                    if let n = model.notice {
                        Text(n)
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                            .accessibilityIdentifier("export_notice")
                    }
                    ErrorLine(text: model.error) { model.error = nil }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .navigationTitle("灵魂方舟")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .fileExporter(
            isPresented: $model.exporting,
            document: model.document,
            contentType: ArkFile.tarType,
            defaultFilename: model.defaultFilename
        ) { outcome in
            model.finished(outcome)
        }
        .onChange(of: model.exporting) { showing in
            if !showing { model.panelClosed() }
        }
    }
}
