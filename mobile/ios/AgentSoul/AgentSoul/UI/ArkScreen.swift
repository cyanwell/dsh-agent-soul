import SwiftUI
import UIKit
import UniformTypeIdentifiers

// 设置 → 灵魂方舟（G14 导出 + FFI 17 C22 校验与还原；同安卓 Settings.kt ArkScreen 和 ark/ArkRestore.kt；
// UI-CONTRACT §1.7、§1.17 E、§1.17 H、§3.1 第 5 条）。
//
// 导出：
// - 可以填备注（label，写进包里 manifest.json），调 exportBundle(label:)；
// - 拦不拦由引擎的扫描决定：扫到密钥时一个字节都不写，这里只列出位置和类型（不给原文）；
// - 没被拦：引擎先打包到缓存目录，这里用系统的「存储到文件」（.fileExporter）让用户选位置；
//   不管存成、取消还是失败，都删掉缓存里那一份。存成后显示清单的 sha256，可以复制。
// - 没用 ShareLink：它没有完成回调，没法在分享完之后删掉缓存。
//
// 校验和还原：
// - .fileImporter 选文件 → 复制进 engine.arkImportDirectory()（目录自己建，保留扩展名）→ arkVerify 显示报告
//   → 演练（dryRun）→ 确认框 → arkRestore；
// - 电脑端账本（desktopLedgerJsonl）当场并进，不用重启；
// - 手机导出包（restartRequired）接着调 AppModel.restartEngine()（不直接调 engine 的）：
//   正在重启 → 引擎已重开（附换根说明）；失败写原因、给「再试一次」，再不行提示彻底关掉 App 重开；
// - 复制进去的那份用完就删（ArkStagedFile 释放时删）。
// UI 测试点不了系统文件选择器：-ui-testing 下多两个按钮，直接用 FakeEngine 放好的演示文件。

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

/// 上一次导出成功的摘要（同安卓 SettingsVm.ExportDone）：留在页面上给人核对、复制。
struct ArkExportDone: Equatable {
    var files: UInt32
    var manifestSha256: String
    var label: String?
}

/// 手机导出包还原后重启引擎的进度（同安卓 ArkRestart）。
enum ArkRestartPhase: Equatable {
    case running
    /// note 是新引擎打开时的换根说明（可能为 nil）。
    case done(note: String?)
    case failed(message: String)
}

/// 复制进 ark-import/ 的那一份：释放时删掉（换文件、用完、校验不过、点「不还原了」、离开页面都会释放）。
final class ArkStagedFile {
    let url: URL

    init(url: URL) {
        self.url = url
    }

    deinit {
        // 删不掉也不用告诉用户：下次选文件时会把目录里剩下的一并清掉
        try? FileManager.default.removeItem(at: url)
    }
}

/// 把用户选的文件复制进 ark-import/。不在主线程上调（大文件也不卡界面）。
enum ArkImportFiles {
    /// 目录不在就建；上次没删干净的（比如复制到一半 App 被杀）一并清掉。文件名只留安全字符，保留扩展名。
    static func copyIn(_ src: URL, to dir: URL, scoped: Bool) throws -> URL {
        let fm = FileManager.default
        // 系统文件选择器给的是沙盒外的文件，要先申请访问
        let accessing = scoped && src.startAccessingSecurityScopedResource()
        defer {
            if accessing { src.stopAccessingSecurityScopedResource() }
        }
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        if let leftovers = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) {
            for old in leftovers {
                try? fm.removeItem(at: old)
            }
        }
        let dest = dir.appendingPathComponent(safeName(src.lastPathComponent))
        try fm.copyItem(at: src, to: dest)
        return dest
    }

    /// 「import-<名字>.<扩展名>」：名字和扩展名都只留 ASCII 字母、数字、点、下划线、横线。
    static func safeName(_ name: String) -> String {
        let ns = name as NSString
        let ext = clean(ns.pathExtension, limit: 16)
        var base = clean(ns.deletingPathExtension, limit: 60)
        if base.isEmpty { base = "file" }
        return "import-" + base + (ext.isEmpty ? "" : "." + ext)
    }

    private static func clean(_ s: String, limit: Int) -> String {
        let mapped = String(s.unicodeScalars.map { u -> Character in
            let ok = u.isASCII && (CharacterSet.alphanumerics.contains(u) || u == "." || u == "_" || u == "-")
            return ok ? Character(u) : "_"
        })
        let trimmed = mapped.trimmingCharacters(in: CharacterSet(charactersIn: "._"))
        return String(trimmed.suffix(limit))
    }
}

/// 种类的中文名（同安卓 bundleKindLabel）。
func arkKindLabel(_ kind: ArkFileKind) -> String {
    switch kind {
    case .mobileExport: return "手机导出包"
    case .desktopLedgerJsonl: return "电脑端账本文件（mo-ledger.jsonl）"
    case .unknown: return "认不出来"
    }
}

@MainActor
final class ArkModel: ObservableObject {
    let engine: EngineApi

    // —— 导出 ——
    /// 备注（可不填）。
    @Published var label = ""
    /// 引擎点名 label 不合规时的原因。
    @Published var labelError: String? = nil
    @Published var result: ExportResult? = nil
    @Published var working = false
    @Published var error: String? = nil
    @Published var notice: String? = nil
    /// 系统保存面板是否弹着。
    @Published var exporting = false
    @Published var document: ArkFile? = nil
    @Published var exported: ArkExportDone? = nil
    @Published var shaCopied = false
    @Published var ledgerName = defaultLedgerName
    /// 这次导出填的备注，导出成功后跟 sha256 一起显示。
    private var exportLabel: String? = nil

    // —— 校验和还原 ——
    /// 系统文件选择器是否弹着。
    @Published var picking = false
    /// 选中文件的显示名。
    @Published var picked: String? = nil
    /// 正在复制进 App 的文件名。
    @Published var copying: String? = nil
    @Published var verify: ArkCheck? = nil
    @Published var dryRun: ArkRestoreResult? = nil
    @Published var restored: ArkRestoreResult? = nil
    @Published var restart: ArkRestartPhase? = nil
    /// 重启失败了几次（第二次起提示彻底关掉 App 重开）。
    @Published var restartFailures = 0
    @Published var restoreBusy = false
    @Published var restoreError: String? = nil
    @Published var restoreNotice: String? = nil
    /// 「确认还原」的确认框。
    @Published var confirming = false
    /// 「删掉这份备份」的确认框。
    @Published var confirmDeleteBackup = false
    @Published var backupDeleted = false
    /// 复制进缓存的那份；置 nil 就删掉。
    private var staged: ArkStagedFile? = nil
    /// 每选一次文件换一个；复制 / 校验回来时对不上，说明用户已经换了文件或点了「不还原了」，结果丢掉。
    private var flow = UUID()

    init(engine: EngineApi) {
        self.engine = engine
    }

    func load() async {
        if let s = try? await engine.status() { ledgerName = s.ledgerName }
    }

    // —— 导出 ——

    /// 先导出到缓存目录；扫到密钥就整个拦下（result.blocked 非空），否则弹系统保存面板。
    func export() {
        cleanup()
        result = nil
        exported = nil
        shaCopied = false
        error = nil
        notice = nil
        labelError = nil
        let l = label.trimmingCharacters(in: .whitespacesAndNewlines)
        let tag: String? = l.isEmpty ? nil : l
        exportLabel = tag
        working = true
        Task {
            do {
                let r = try await engine.exportBundle(label: tag)
                result = r
                if !r.isBlocked, let url = r.fileURL {
                    document = ArkFile(url: url)
                    exporting = true
                }
            } catch {
                if let e = error as? EngineError, e.field == "label" {
                    labelError = e.message
                } else {
                    self.error = describeError(error)
                }
            }
            working = false
        }
    }

    /// 保存面板的结果：存成了给提示、留下 sha256，取消了说一声；都删掉缓存里那份。
    func finished(_ outcome: Result<URL, Error>) {
        switch outcome {
        case let .success(url):
            let files = result?.files ?? 0
            notice = "已导出 \(files) 个文件（\(Self.size(result?.bytes ?? 0))），存为「\(url.lastPathComponent)」"
            if let r = result {
                exported = ArkExportDone(files: r.files, manifestSha256: r.manifestSha256, label: exportLabel)
            }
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

    func copySha() {
        guard let sha = exported?.manifestSha256, !sha.isEmpty else { return }
        UIPasteboard.general.string = sha
        shaCopied = true
    }

    static func size(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }

    var defaultFilename: String {
        document?.url.deletingPathExtension().lastPathComponent ?? "AgentSoul-方舟"
    }

    // —— 校验和还原 ——

    /// 系统文件选择器的结果。
    func pickFinished(_ outcome: Result<URL, Error>) {
        switch outcome {
        case let .success(url):
            stage(url, scoped: true)
        case let .failure(e):
            if let c = e as? CocoaError, c.code == .userCancelled { return }
            restoreError = "没能打开这个文件：\(e.localizedDescription)"
        }
    }

    /// UI 测试用：直接拿假引擎放好的演示文件（不经过系统文件选择器），流程和选文件一样。
    func useDemo(_ url: URL) {
        stage(url, scoped: false)
    }

    /// 复制进 ark-import/ → arkVerify 只读检查。认不出来或校验没过：复制的那份用不上，删掉。
    private func stage(_ src: URL, scoped: Bool) {
        resetRestore()
        let token = UUID()
        flow = token
        let name = src.lastPathComponent
        picked = name
        copying = name
        restoreBusy = true
        let dir = engine.arkImportDirectory()
        Task {
            let copied = await Task.detached(priority: .userInitiated) { () -> Result<URL, Error> in
                Result(catching: { try ArkImportFiles.copyIn(src, to: dir, scoped: scoped) })
            }.value
            guard flow == token else {
                // 用户已经换了文件：这份不要了
                if case let .success(u) = copied { try? FileManager.default.removeItem(at: u) }
                return
            }
            copying = nil
            switch copied {
            case let .failure(e):
                restoreError = "没能把文件复制进来：\(e.localizedDescription)"
            case let .success(dest):
                staged = ArkStagedFile(url: dest)
                do {
                    let report = try await engine.arkVerify(path: dest.path)
                    guard flow == token else { return }
                    verify = report
                    if !report.restorable { staged = nil }
                } catch {
                    guard flow == token else { return }
                    staged = nil
                    restoreError = describeError(error)
                }
            }
            restoreBusy = false
        }
    }

    /// 演练：只校验、只统计，一个字节都不写。
    func runDryRun() {
        guard let f = staged else { return }
        let path = f.url.path
        let token = flow
        restoreBusy = true
        restoreError = nil
        dryRun = nil
        Task {
            do {
                let r = try await engine.arkRestore(path: path, dryRun: true)
                if flow == token { dryRun = r }
            } catch {
                if flow == token { restoreError = describeError(error) }
            }
            // 演练途中换了文件：忙不忙归新的那一趟管
            if flow == token { restoreBusy = false }
        }
    }

    /// 真的还原（用户在确认框里点了确认才调）。复制进来的那份随后就删；导出包接着重启引擎。
    func restore(using app: AppModel) {
        guard let f = staged else { return }
        let path = f.url.path
        restoreBusy = true
        restoreError = nil
        restoreNotice = nil
        Task {
            do {
                let r = try await engine.arkRestore(path: path, dryRun: false)
                restored = r
                // 写成了也好，校验没过什么都没写也好，复制进来的那份都用不上了
                staged = nil
                if r.problems.isEmpty && r.restartRequired {
                    restartNow(using: app)
                }
            } catch {
                // 没写成（比如整体只读）：留着那份，处理好可以再试
                restoreError = describeError(error)
            }
            restoreBusy = false
        }
    }

    /// 关掉引擎再打开（§1.17 H）：新引擎打开时才把现在的数据挪去备份、换上包里的。
    /// 在跑的回合会被取消；别的页面收到 EngineBus.generation 变化会自己整页重载。失败可以再调一次。
    func restartNow(using app: AppModel) {
        guard restart != .running else { return }
        restart = .running
        Task {
            do {
                let note = try await app.restartEngine()
                restart = .done(note: note)
            } catch {
                restartFailures += 1
                restart = .failed(message: describeError(error))
            }
        }
    }

    /// 不还原了：删掉复制的那份，清掉报告。
    func clearRestore() {
        flow = UUID()
        resetRestore()
    }

    private func resetRestore() {
        staged = nil
        picked = nil
        copying = nil
        verify = nil
        dryRun = nil
        restored = nil
        restart = nil
        restartFailures = 0
        restoreBusy = false
        restoreError = nil
        restoreNotice = nil
        backupDeleted = false
    }

    /// 引擎重启了（这页自己还原触发的，或者别处）：重读账本名。
    /// 自己还原的那一趟结果留着；还没还原的，旧引擎上的演练作废，要重新演练。
    func engineRestarted() async {
        await load()
        if restored == nil { dryRun = nil }
    }

    /// 换根以后旧数据的备份目录：只认数据根旁边的 `<数据根>.before-restore-…`，重启成功了、目录真的在才给删。
    var deletableBackup: URL? {
        guard !backupDeleted, case .done? = restart, let raw = restored?.backupPath, !raw.isEmpty else { return nil }
        let url = URL(fileURLWithPath: raw, isDirectory: true)
        guard url.lastPathComponent.contains(".before-restore-") else { return nil }
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue else { return nil }
        return url
    }

    /// 删掉旧数据的备份（用户在确认框里点了「删掉」才调）。在后台删，大目录也不卡界面。
    func deleteBackup() {
        guard let url = deletableBackup else { return }
        restoreError = nil
        Task {
            let outcome = await Task.detached(priority: .utility) { () -> Result<Void, Error> in
                Result(catching: { try FileManager.default.removeItem(at: url) })
            }.value
            switch outcome {
            case .success:
                backupDeleted = true
                restoreNotice = "旧数据的备份已经删掉"
            case let .failure(e):
                restoreError = "备份没删掉：\(e.localizedDescription)"
            }
        }
    }
}

@MainActor
struct ArkScreen: View {
    @EnvironmentObject private var app: AppModel
    @StateObject private var model: ArkModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    /// UI 测试（-ui-testing + 假引擎）：多给「使用演示文件」按钮，绕开系统文件选择器。
    private let demoFiles: Bool

    init(engine: EngineApi, demoFiles: Bool = false) {
        _model = StateObject(wrappedValue: ArkModel(engine: engine))
        self.demoFiles = demoFiles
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

    /// 校验时扫到的密钥（同导出被拦的写法）。
    private func verifyBlockedText(_ hits: [SecretHit]) -> String {
        let shown = hits.prefix(8).map { "· \(displayRef($0.location, ledgerName: model.ledgerName))（\(kindLabel($0.kind))）" }
        var s = "扫到 \(hits.count) 处疑似密钥，整个拦下：\n" + shown.joined(separator: "\n")
        if hits.count > shown.count { s += "\n…… 另外还有 \(hits.count - shown.count) 处" }
        return s
    }

    /// 整体只读时不让还原（引擎也会拒绝，这里提前说清楚）。
    private var wholeReadOnly: ReadOnlyInfo? {
        bus.readOnly?.scope == .whole ? bus.readOnly : nil
    }

    private func readOnlyText(_ ro: ReadOnlyInfo) -> String {
        "引擎现在是只读的（\(ro.code)：\(ro.reason)），不让写任何东西，所以不能还原。只读一般是数据目录出了问题，原因见页面顶部的只读横幅。照它处理好，再把 App 彻底关掉再打开；只读解除了再来还原。"
    }

    private func manifestText(_ ok: Bool?) -> String {
        switch ok {
        case .none: return "没有清单"
        case .some(true): return "每个文件的 sha256 都对得上"
        case .some(false): return "对不上：包可能坏了或被改过"
        }
    }

    private var isMobileExport: Bool { model.verify?.kind == .mobileExport }

    private var confirmTitle: String {
        isMobileExport ? "用这个包换掉现在的数据？" : "把电脑端账本并进来？"
    }

    /// 确认框里写清楚会发生什么（同安卓 ArkRestoreSection 的确认框）。
    private var confirmMessage: String {
        if isMobileExport {
            return [
                "· 现在这台手机上的数据（书房、账本、会话等）会整个挪到一个备份目录，再换上包里的。备份目录在哪，还原后会写出来。",
                "· 确认后会自动重启引擎（几秒钟），正在跑的回合会被取消。",
                "· 本机的供应商、密钥和设置照旧，不跟着包走。",
                "· 包要是从别的手机导出的，里面不带 API Key：换机还原后要在这台手机上重新输入。",
            ].joined(separator: "\n")
        }
        return [
            "· 只追加：按导入批次并进本机账本，原有的条目一条不动。",
            "· 同一个文件导第二次什么都不写。",
            "· 导进来的行不参与主导和承诺的判定。",
            "· 账本只能追加，导进来的撤不掉。不用重启，当场生效。",
        ].joined(separator: "\n")
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    exportCard
                    restoreCard
                }
                .padding(16)
                .alert(confirmTitle, isPresented: $model.confirming) {
                    Button("先不", role: .cancel) {}
                    Button("确认还原") { model.restore(using: app) }
                } message: {
                    Text(confirmMessage)
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .background(p.surface0)
            // 选文件和存文件挂在不同的视图上：同一个视图挂两个文件面板，iOS 16 上可能只认一个
            .fileImporter(isPresented: $model.picking, allowedContentTypes: [.data]) { outcome in
                model.pickFinished(outcome)
            }
        }
        .navigationTitle("灵魂方舟")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .onChange(of: bus.generation) { _ in
            Task { await model.engineRestarted() }
        }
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

    // —— 导出 ——

    private var exportCard: some View {
        SoulCard {
            SysCardTitle(text: "导出（存到「文件」）")
            Text("只打包书房、账本、会话、hub、事件层；config/（密钥）永不出包。扫到任何密钥会整个拦下。")
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            LabeledField(
                title: "备注（可不填）",
                text: $model.label,
                id: "export_label",
                placeholder: "比如：换机前",
                hint: "最多 80 字，写进包里的清单；还原时能看到"
            )
            if let e = model.labelError {
                Text(e)
                    .font(.caption)
                    .foregroundStyle(p.err)
                    .accessibilityIdentifier("export_label_error")
            }
            Button(model.working ? "正在打包…" : "导出") { model.export() }
                .buttonStyle(.borderedProminent)
                .disabled(model.working)
                .accessibilityIdentifier("export_button")
            if let r = model.result {
                exportResult(r)
            }
            if let d = model.exported {
                exportedView(d)
            }
            if let n = model.notice {
                Text(n)
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("export_notice")
            }
            ErrorLine(text: model.error) { model.error = nil }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ark_export")
    }

    @ViewBuilder
    private func exportResult(_ r: ExportResult) -> some View {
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
    }

    @ViewBuilder
    private func exportedView(_ d: ArkExportDone) -> some View {
        Text("已导出 \(d.files) 个文件" + (d.label.map { "，备注「\($0)」" } ?? "") + "。")
            .font(.footnote)
            .foregroundStyle(p.ok)
        if !d.manifestSha256.isEmpty {
            Text("清单 manifest.json 的 sha256（还原时用它核对包有没有被改过）：")
                .font(.caption)
                .foregroundStyle(p.textSecondary)
            Text(d.manifestSha256)
                .font(.caption.monospaced())
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
                .accessibilityIdentifier("export_manifest_sha")
            Button(model.shaCopied ? "已复制" : "复制") { model.copySha() }
                .font(.footnote)
                .accessibilityIdentifier("export_sha_copy")
        }
    }

    // —— 校验和还原 ——

    private var restoreCard: some View {
        SoulCard {
            SysCardTitle(text: "从文件还原")
            Text("认得两种文件：本 App 导出的方舟包；电脑端方舟里的账本文件 mo-ledger.jsonl。先只读检查，再演练一遍看会写什么，你确认了才真的写。")
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            pickRow
            if let name = model.copying {
                HStack(spacing: 8) {
                    ProgressView()
                    Text("正在把「\(name)」复制进 App…")
                        .font(.caption)
                        .foregroundStyle(p.textSecondary)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("ark_copying")
            }
            ErrorLine(text: model.restoreError) { model.restoreError = nil }
            if let n = model.restoreNotice {
                Text(n)
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("ark_notice")
            }
            if let ro = wholeReadOnly {
                Text(readOnlyText(ro))
                    .font(.caption)
                    .foregroundStyle(p.err)
                    .accessibilityIdentifier("ark_readonly")
            }
            if let v = model.verify {
                verifyView(v)
            }
            restoreSteps
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ark_restore")
        .alert("删掉旧数据的备份？", isPresented: $model.confirmDeleteBackup) {
            Button("先不", role: .cancel) {}
            Button("删掉", role: .destructive) { model.deleteBackup() }
        } message: {
            Text("还原前的书房、账本、会话都在这份备份里，删了就找不回来了。")
        }
    }

    /// 选文件、换文件、不还原了；UI 测试下多两个演示文件按钮。
    @ViewBuilder
    private var pickRow: some View {
        let started = model.verify != nil || model.restored != nil
        let restarting = model.restart == .running
        HStack(spacing: 12) {
            Button(started ? "换一个文件" : "选文件") { model.picking = true }
                .buttonStyle(.bordered)
                .disabled(model.restoreBusy || restarting)
                .accessibilityIdentifier("ark_pick")
            if started {
                Button("不还原了") { model.clearRestore() }
                    .disabled(model.restoreBusy || restarting)
                    .accessibilityIdentifier("ark_clear")
            }
        }
        if demoFiles {
            HStack(spacing: 12) {
                Button("使用演示文件") { model.useDemo(FakeEngine.demoExportFile) }
                    .disabled(model.restoreBusy || restarting)
                    .accessibilityIdentifier("ark_use_demo")
                Button("使用演示账本") { model.useDemo(FakeEngine.demoLedgerFile) }
                    .disabled(model.restoreBusy || restarting)
                    .accessibilityIdentifier("ark_use_demo_ledger")
            }
            .font(.footnote)
            Text("只在 UI 测试里出现：系统文件选择器点不了，直接用假引擎放好的演示文件。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
    }

    /// 演练 → 确认还原；演练结果；还原结果。
    @ViewBuilder
    private var restoreSteps: some View {
        if let v = model.verify, v.restorable, model.restored == nil {
            HStack(spacing: 12) {
                Button("先演练一遍") { model.runDryRun() }
                    .buttonStyle(.bordered)
                    .disabled(model.restoreBusy)
                    .accessibilityIdentifier("ark_dry_run")
                Button("确认还原") { model.confirming = true }
                    .buttonStyle(.borderedProminent)
                    // 先演练、看过会写什么，才能确认；整体只读时不给
                    .disabled(model.restoreBusy || model.dryRun == nil || wholeReadOnly != nil)
                    .accessibilityIdentifier("ark_restore_button")
            }
            if model.dryRun == nil {
                Text("先演练一遍，看过会写什么，才能确认还原。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
        if let d = model.dryRun, model.restored == nil {
            dryRunView(d)
        }
        if let r = model.restored {
            resultView(r)
        }
    }

    /// arkVerify 的报告。
    private func verifyView(_ v: ArkCheck) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Divider()
            HStack(spacing: 8) {
                Text("检查结果")
                    .font(.subheadline.bold())
                    .foregroundStyle(p.textPrimary)
                SysBadge(text: v.restorable ? "可以还原" : "不能还原", color: v.restorable ? p.ok : p.err)
            }
            if let n = model.picked {
                SysField(label: "文件", value: n)
            }
            SysField(label: "种类", value: arkKindLabel(v.kind))
            if v.kind == .unknown {
                Text("认不出这个文件。只认本 App 导出的方舟包，和电脑端方舟里的 mo-ledger.jsonl。")
                    .font(.caption)
                    .foregroundStyle(p.err)
            }
            verifyFields(v)
            if !v.problems.isEmpty {
                Text("问题（\(v.problems.count)）：")
                    .font(.caption)
                    .foregroundStyle(p.err)
                ForEach(Array(v.problems.prefix(20).enumerated()), id: \.offset) { _, line in
                    Text("· " + line)
                        .font(.caption)
                        .foregroundStyle(p.err)
                }
                if v.problems.count > 20 {
                    Text("……还有 \(v.problems.count - 20) 条")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            }
            if !v.blocked.isEmpty {
                Text(verifyBlockedText(v.blocked))
                    .font(.caption)
                    .foregroundStyle(p.err)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("ark_verify_blocked")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ark_verify")
    }

    @ViewBuilder
    private func verifyFields(_ v: ArkCheck) -> some View {
        SysField(label: "备注", value: (v.label?.isEmpty == false ? v.label : nil) ?? "（没写）")
        SysField(label: "创建时间", value: v.createdAt.map { SysTime.text($0) } ?? "—")
        SysField(label: "大小", value: "\(ArkModel.size(v.bytes))，\(v.files) 个文件")
        SysField(label: "账本", value: "\(v.ledgerRows) 行")
        if v.kind != .desktopLedgerJsonl {
            SysField(label: "会话", value: "\(v.sessions) 个")
        }
        SysField(label: "清单", value: manifestText(v.manifestOk))
    }

    /// 演练结果：会写什么，一个字节都还没写。
    private func dryRunView(_ d: ArkRestoreResult) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Divider()
            Text("演练结果（什么都还没写）")
                .font(.subheadline.bold())
                .foregroundStyle(p.textPrimary)
            switch d.kind {
            case .desktopLedgerJsonl:
                Text("会并进 \(d.importedRows) 行，跳过 \(d.skippedRows) 行。")
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
                if d.importedRows == 0 {
                    Text("没有新东西：这个文件之前导过了，再导一次什么都不会写。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            case .mobileExport, .unknown:
                Text("会换上包里的 \(d.restoredFiles) 个文件；账本整个换掉，不是逐行导入。")
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
                Text("还原后要重启引擎才生效（确认后会自动重启）。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
            }
            ForEach(Array(d.problems.prefix(20).enumerated()), id: \.offset) { _, line in
                Text("· " + line)
                    .font(.caption)
                    .foregroundStyle(p.warn)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ark_dry_run_report")
    }

    /// 真还原之后的结果。导出包写重启进度、换机要重输 Key、备份在哪；电脑端账本写并进了几行。
    private func resultView(_ r: ArkRestoreResult) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Divider()
            if !r.problems.isEmpty {
                Text("没有还原：校验没过，什么都没写。")
                    .font(.subheadline)
                    .foregroundStyle(p.err)
                ForEach(Array(r.problems.prefix(20).enumerated()), id: \.offset) { _, line in
                    Text("· " + line)
                        .font(.caption)
                        .foregroundStyle(p.err)
                }
            } else if r.restartRequired {
                restartView
                Text("换了手机还原的话，API Key 要在「模型与供应商」里重新输入。")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                backupView(r)
            } else {
                Text("已并进 \(r.importedRows) 行，跳过 \(r.skippedRows) 行。不用重启，当场生效。")
                    .font(.subheadline)
                    .foregroundStyle(p.ok)
                    .accessibilityIdentifier("ark_merged")
                if r.importedRows == 0 {
                    Text("这个文件之前导过了，这次什么都没写。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ark_result")
    }

    /// 重启引擎的进度：正在重启 → 已重开（附换根说明）；失败写原因、给「再试一次」，第二次起提示彻底关掉 App 重开。
    @ViewBuilder
    private var restartView: some View {
        switch model.restart {
        case .none, .some(.running):
            HStack(spacing: 8) {
                ProgressView()
                Text("还原已经备好，正在重启引擎（几秒钟）……")
                    .font(.subheadline)
                    .foregroundStyle(p.textPrimary)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("ark_restarting")
        case let .some(.done(note)):
            Text("引擎已经重开，换上了包里的数据。")
                .font(.subheadline)
                .foregroundStyle(p.ok)
                .accessibilityIdentifier("ark_restarted")
            if let n = note, !n.isEmpty {
                Text(n)
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("ark_restore_note")
            }
        case let .some(.failed(message)):
            Text("引擎没能重开：\(message)")
                .font(.footnote)
                .foregroundStyle(p.warn)
                .accessibilityIdentifier("ark_restart_failed")
            Button("再试一次") { model.restartNow(using: app) }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("ark_restart_retry")
            if model.restartFailures >= 2 {
                Text("还是不行的话：把 App 彻底关掉再打开（在多任务界面上滑划掉）。包里的数据已经备好，打开时会接着换上。")
                    .font(.footnote)
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("ark_restart_hint")
            }
        }
    }

    /// 旧数据挪去了哪（只写目录名，不写本机绝对路径）；重启成功、备份目录真的在时可以删。
    @ViewBuilder
    private func backupView(_ r: ArkRestoreResult) -> some View {
        if let raw = r.backupPath, !raw.isEmpty {
            let name = (raw as NSString).lastPathComponent
            let swapped: Bool = {
                if case .done? = model.restart { return true }
                return false
            }()
            Text(swapped
                 ? "原来的数据挪到了数据目录旁边的「\(name)」，不会自动删。"
                 : "重启时原来的数据会挪到数据目录旁边的「\(name)」，不会自动删。")
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("ark_backup")
            Text(model.backupDeleted
                 ? "这份备份已经删掉了。"
                 : "用一阵、确认还原的数据没问题以后，可以把这份备份删掉，腾出空间。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            if model.deletableBackup != nil {
                Button("删掉这份备份", role: .destructive) { model.confirmDeleteBackup = true }
                    .font(.footnote)
                    .accessibilityIdentifier("ark_backup_delete")
            }
        }
    }
}
