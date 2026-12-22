import SwiftUI
import UniformTypeIdentifiers

/*
 * 导入的社区主题（U-14），照安卓 ui/theme/community/CommunityThemes.kt：
 * - 存在 Application Support/community-themes/<id>.json（审核通过后的色值和几样元数据，不存原文件），最多 8 套；
 * - 选中时 soul.themeId 存「community:<id>」（和旗舰主题同一个键：点回任何一套旗舰或「跟随系统」就自然不用社区主题了）；
 * - 色板映射：有的槽位用主题包的颜色，没有的用底子主题（深色深海鲸歌、浅色视界瓷白）；圆角用 radiusPx（夹到 0..36）。
 * - 带 -ui-testing 启动时用单独的目录，每次启动清空，不碰真实数据。
 * 无障碍标识见 CommunityThemeSection。
 */

@MainActor
final class CommunityThemeStore: ObservableObject {
    static let shared = CommunityThemeStore()
    /// 最多存几套。
    static let max = 8
    /// soul.themeId 里社区主题的前缀。
    static let prefix = "community:"

    @Published private(set) var list: [CommunityTheme] = []
    private let dir: URL

    private init() {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let uiTesting = ProcessInfo.processInfo.arguments.contains("-ui-testing")
        dir = base.appendingPathComponent(uiTesting ? "community-themes-uitest" : "community-themes", isDirectory: true)
        if uiTesting { try? FileManager.default.removeItem(at: dir) }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        list = load()
    }

    func find(_ id: String) -> CommunityTheme? { list.first { $0.id == id } }

    func exists(_ id: String) -> Bool { find(id) != nil }

    /// 存一套（同 id 覆盖）。满了而且不是覆盖，返回 false。
    @discardableResult
    func save(_ t: CommunityTheme) -> Bool {
        let replacing = exists(t.id)
        if !replacing && list.count >= Self.max { return false }
        guard let data = try? JSONEncoder().encode(t) else { return false }
        do {
            try data.write(to: file(t.id), options: .atomic)
        } catch {
            return false
        }
        list = (list.filter { $0.id != t.id } + [t]).sorted { $0.name < $1.name }
        return true
    }

    func delete(_ id: String) {
        try? FileManager.default.removeItem(at: file(id))
        list = list.filter { $0.id != id }
    }

    private func file(_ id: String) -> URL { dir.appendingPathComponent("\(id).json") }

    private func load() -> [CommunityTheme] {
        let urls = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        // 坏了的文件（手改过、写到一半断电）跳过，不让整页打不开
        let items = urls.filter { $0.pathExtension == "json" }
            .compactMap { (try? Data(contentsOf: $0)).flatMap { try? JSONDecoder().decode(CommunityTheme.self, from: $0) } }
        return Array(items.prefix(Self.max)).sorted { $0.name < $1.name }
    }

    /// soul.themeId 指的是社区主题而且还在：给它的色板。
    func palette(forThemeId themeId: String) -> SoulPalette? {
        guard themeId.hasPrefix(Self.prefix) else { return nil }
        let id = String(themeId.dropFirst(Self.prefix.count))
        return find(id).map(Self.palette)
    }

    /// 社区主题 → 色板。
    nonisolated static func palette(_ t: CommunityTheme) -> SoulPalette {
        let b: SoulPalette = t.isLight ? .horizonPorcelain : .abyssal
        func c(_ slot: String, _ fallback: Color) -> Color {
            guard let v = t.colors[slot] else { return fallback }
            return Color(hex: v & 0xFFFFFF, alpha: Double((v >> 24) & 0xFF) / 255)
        }
        let canvas = c(ThemeSlots.canvas, b.surface1)
        let card = c(ThemeSlots.card, b.surface2)
        let primary = c(ThemeSlots.accentPrimary, b.accentPrimary)
        let textPrimary = c(ThemeSlots.textPrimary, b.textPrimary)
        return SoulPalette(
            id: prefix + t.id, name: t.name, shortName: t.shortLabel.isEmpty ? t.name : t.shortLabel, isLight: t.isLight,
            surface0: c(ThemeSlots.void, canvas), surface1: canvas, surface2: card,
            bgInput: c(ThemeSlots.input, card), hairline: c(ThemeSlots.borderSubtle, c(ThemeSlots.borderDefault, b.hairline)),
            accentPrimary: primary, accentSecondary: c(ThemeSlots.accentSecondary, primary), accentHighlight: c(ThemeSlots.accentHighlight, primary),
            ok: c(ThemeSlots.ok, b.ok), warn: c(ThemeSlots.warn, b.warn), err: c(ThemeSlots.err, b.err), info: c(ThemeSlots.info, b.info),
            codeBg: c(ThemeSlots.codeBg, card), codeText: c(ThemeSlots.textCode, textPrimary),
            textPrimary: textPrimary, textSecondary: c(ThemeSlots.textSecondary, b.textSecondary), textMuted: c(ThemeSlots.textMuted, b.textMuted),
            cardRadius: CGFloat(Swift.min(36, Swift.max(0, t.radiusPx)))
        )
    }
}

/// 内置样本（调试包「从内置样本导入」用）：一套能过审的浅色主题。和安卓 SAMPLE_SOULTHEME 一样。
let sampleSoultheme = """
{
  "schema": "agentsoul.soultheme/v1",
  "manifest": {
    "schema": "agentsoul.theme/v1",
    "id": "sample-paper",
    "name": "样本纸页 · Sample Paper",
    "shortLabel": "纸页",
    "author": "agentsoul-sample",
    "version": "1.0.0",
    "colorScheme": "light",
    "tokens": {
      "surface": { "void": "#F4F1EA", "canvas": "#F4F1EA", "card": "#FFFFFF", "elevated": "#FFFFFF", "input": "#FFFFFF", "code": "#F7F3EB" },
      "text": { "primary": "#1D232C", "secondary": "#3B4656", "muted": "#5D6878", "code": "#1D232C" },
      "accent": { "primary": "#00557A", "secondary": "#6A3E8C", "highlight": "#00557A", "warm": "#8A4B12" },
      "semantic": { "ok": "#1E6B3A", "warn": "#8A5A00", "err": "#A12B2B", "info": "#2B5A8A" },
      "border": { "subtle": "#C9CFD8", "default": "#8C97A6" }
    },
    "surface": { "style": "paper", "radiusPx": 10, "borderWidthPx": 1 },
    "backdrop": { "mode": "minimal", "image": null }
  },
  "assets": {},
  "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
}
"""

/// 主题页里的「社区主题」一节：列表（应用 / 删除）、导入主题包…、调试包的「从内置样本导入」、审核报告。
/// 无障碍标识：community_section、community_import、community_sample、community_report、community_report_ok、
/// community_overwrite、community_item_<id>、community_delete_<id>。
@MainActor
struct CommunityThemeSection: View {
    @Environment(\.palette) private var p
    @AppStorage(SoulThemePrefs.key) private var themeId = ""
    @ObservedObject private var store = CommunityThemeStore.shared
    @State private var importing = false
    @State private var report: SoulthemeReport? = nil
    @State private var showReport = false
    @State private var overwrite: CommunityTheme? = nil
    @State private var showOverwrite = false
    @State private var note: String? = nil

    private static let builtin = Set(SoulPalette.all.map(\.id))

    var body: some View {
        Section {
            ForEach(store.list) { t in
                row(t)
            }
            Button("导入主题包…") { importing = true }
                .accessibilityIdentifier("community_import")
            #if DEBUG
            Button("从内置样本导入") { runAudit(sampleSoultheme) }
                .accessibilityIdentifier("community_sample")
            #endif
            if let n = note {
                Text(n).font(.caption).foregroundColor(p.textSecondary)
            }
        } header: {
            Text("社区主题（\(store.list.count) / \(CommunityThemeStore.max)）")
        } footer: {
            Text("导入别人做的主题包（.soultheme 或 manifest.json）。导入前在本机审核文字对比度和结构，过了才能用；手机只用色板和圆角，背景图、字体、立绘不加载。")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("community_section")
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json, .data, .item]) { result in
            guard case let .success(url) = result else { return }
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            guard let h = try? FileHandle(forReadingFrom: url) else {
                note = "读不出这个文件"
                return
            }
            // 多读 1 字节：超过 256 KB 的直接按「太大」处理，不把大文件整个读进内存
            let data = (try? h.read(upToCount: SoulthemeAudit.maxBytes + 1)) ?? Data()
            try? h.close()
            runAudit(String(decoding: data, as: UTF8.self))
        }
        .alert(report?.ok == true ? "审核通过" : "没有通过审核", isPresented: $showReport, presenting: report) { r in
            if r.ok, let t = r.theme {
                Button("导入") {
                    if store.exists(t.id) {
                        overwrite = t
                        showOverwrite = true
                    } else {
                        save(t)
                    }
                }
                .accessibilityIdentifier("community_report_ok")
                Button("算了", role: .cancel) {}
            } else {
                Button("知道了", role: .cancel) {}
            }
        } message: { r in
            Text(Self.reportText(r))
        }
        .alert("覆盖已导入的主题？", isPresented: $showOverwrite, presenting: overwrite) { t in
            Button("覆盖") { save(t) }
                .accessibilityIdentifier("community_overwrite")
            Button("算了", role: .cancel) {}
        } message: { t in
            Text("已经有一套 id 为「\(t.id)」的社区主题。覆盖后用新导入的色板，原来那套不保留。")
        }
    }

    private func row(_ t: CommunityTheme) -> some View {
        let pal = CommunityThemeStore.palette(t)
        let selected = themeId == CommunityThemeStore.prefix + t.id
        return HStack(spacing: 12) {
            HStack(spacing: 0) {
                pal.surface1
                pal.accentPrimary
                pal.textPrimary
            }
            .frame(width: 48, height: 28)
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.hairline, lineWidth: 1))
            VStack(alignment: .leading, spacing: 2) {
                Text(t.name).foregroundColor(p.textPrimary)
                Text(([t.isLight ? "浅色" : "深色", "社区", t.author, t.version].filter { !$0.isEmpty }).joined(separator: " · "))
                    .font(.caption)
                    .foregroundColor(p.textSecondary)
            }
            Spacer(minLength: 4)
            if selected {
                Image(systemName: "checkmark").foregroundColor(p.accentPrimary)
            }
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .onTapGesture { themeId = CommunityThemeStore.prefix + t.id }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button("删除", role: .destructive) { delete(t) }
                .accessibilityIdentifier("community_delete_\(t.id)")
        }
        .contextMenu {
            Button("删除", role: .destructive) { delete(t) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("community_item_\(t.id)")
    }

    /// 审核很快（文件最多 256 KB），直接在主线程做。
    private func runAudit(_ raw: String) {
        report = SoulthemeAudit.audit(raw, builtinIds: Self.builtin)
        showReport = true
    }

    private func save(_ t: CommunityTheme) {
        note = store.save(t) ? "已导入「\(t.name)」，点一下就能用" : "社区主题最多存 \(CommunityThemeStore.max) 套：先删掉一套再导入"
    }

    private func delete(_ t: CommunityTheme) {
        // 删掉正在用的：回到跟随系统
        if themeId == CommunityThemeStore.prefix + t.id { themeId = "" }
        store.delete(t.id)
        note = "已删除「\(t.name)」"
    }

    /// 审核报告的正文：拦下 / 提醒 / 已忽略 / 未校验完整性。
    static func reportText(_ r: SoulthemeReport) -> String {
        var lines: [String] = []
        if let t = r.theme {
            lines.append("「\(t.name)」 · \(t.isLight ? "浅色" : "深色")" + (t.author.isEmpty ? "" : " · \(t.author)"))
        }
        if !r.blockers.isEmpty {
            lines.append("拦下（\(r.blockers.count)）：")
            lines += r.blockers.prefix(12).map { "· \($0.message)（\($0.code)）" }
        }
        if !r.advisories.isEmpty {
            lines.append("提醒（\(r.advisories.count)）：")
            lines += r.advisories.prefix(8).map { "· \($0.message)" }
        }
        if !r.ignored.isEmpty {
            lines.append("已忽略（手机不加载）：" + r.ignored.joined(separator: "、"))
        }
        if r.isPackage { lines.append("未校验完整性：这一版不核对主题包的 sha256。") }
        return lines.joined(separator: "\n")
    }
}
