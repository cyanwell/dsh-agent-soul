import SwiftUI

/// 底栏「设置」（分组同安卓 Settings.kt SettingsScreen）：
/// - 模型：模型与供应商、模型价格；
/// - 灵魂：灵魂机制（自主思考、主动想起、换气）、心跳、提示与语音；
/// - 数据：用量与花费（右边挂花费胶囊）、灵魂方舟；
/// - 外观：12 套旗舰主题，默认跟随系统明暗；对话页显示伴随灵境；
/// - 关于：体检、关于与诊断。
@MainActor
struct SettingsScreen: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    /// 自主开没开（「灵魂机制」一行的说明用）；还没读到是 nil。
    @State private var autonomyOn: Bool? = nil
    @AppStorage(SoulThemePrefs.key) private var themeId = ""

    private var soulDetail: String {
        let state = autonomyOn.map { $0 ? "（已打开）" : "（关闭）" } ?? ""
        return "自主思考" + state + "、主动想起、换气与上下文压缩"
    }

    /// UI 测试（-ui-testing + 假引擎）时，方舟页多给「使用演示文件」按钮。
    private var arkDemoFiles: Bool { app.uiTesting && app.engine.kind == "fake" }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    NavigationLink {
                        ProvidersScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "模型与供应商", detail: "内置供应商、中转站和自建服务；Key 只存钥匙串加密后的密文")
                    }
                    .accessibilityIdentifier("open_providers")
                    NavigationLink {
                        PricingScreen()
                    } label: {
                        EntryLabel(title: "模型价格", detail: "每百万 token 的单价，花费按它估算；内置的可以覆盖")
                    }
                    .accessibilityIdentifier("open_pricing")
                } header: {
                    Text("模型")
                }
                Section {
                    NavigationLink {
                        SoulMechanismsScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "灵魂机制", detail: soulDetail)
                    }
                    .accessibilityIdentifier("open_soul")
                    NavigationLink {
                        HeartbeatScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "心跳", detail: "立即心跳、看每一步的结果；定时心跳由系统安排，不保证准时")
                    }
                    .accessibilityIdentifier("open_heartbeat")
                    NavigationLink {
                        NotifyScreen(engine: app.engine, notifier: app.notifier)
                    } label: {
                        EntryLabel(title: "提示与语音", detail: "需要你操作、任务完成时的提示音和语音播报")
                    }
                    .accessibilityIdentifier("open_notify")
                    // 语音输入（H-12）：本机开关，默认关
                    VoiceInputSettingRow()
                } header: {
                    Text("灵魂")
                }
                // 连接（同安卓 Settings 的「连接」组）：iOS 这一版只有远程灵魂，没有「连接电脑」配对和记忆同步
                Section {
                    NavigationLink {
                        RemoteConnectScreen()
                    } label: {
                        EntryLabel(title: "远程灵魂", detail: "连电脑上的 soul，手机只当界面（ACP）")
                    }
                    .accessibilityIdentifier("open_remote")
                } header: {
                    Text("连接")
                }
                Section {
                    NavigationLink {
                        UsageScreen()
                    } label: {
                        // 右边挂花费胶囊（E33），点哪儿都进用量页；胶囊限宽，字多时自己省略，不挤标题
                        HStack(spacing: 8) {
                            EntryLabel(title: "用量与花费", detail: "每次请求的 token、耗时和花费；按天、模型、供应商看")
                                .layoutPriority(1)
                            Spacer(minLength: 4)
                            SpendCapsule()
                                .frame(maxWidth: 160, alignment: .trailing)
                        }
                    }
                    .accessibilityIdentifier("open_usage")
                    NavigationLink {
                        ArkScreen(engine: app.engine, demoFiles: arkDemoFiles)
                    } label: {
                        EntryLabel(title: "灵魂方舟", detail: "导出、校验、还原书房、账本、会话；扫到密钥整个拦下")
                    }
                    .accessibilityIdentifier("open_ark")
                } header: {
                    Text("数据")
                }
                Section {
                    NavigationLink {
                        ThemePickerScreen()
                    } label: {
                        EntryLabel(title: "主题", detail: themeId.isEmpty ? "跟随系统明暗（深色「\(SoulPalette.abyssal.shortName)」、浅色「\(SoulPalette.celadon.shortName)」）" : p.name)
                    }
                    .accessibilityIdentifier("open_appearance")
                    // 对话页显示伴随灵境（D17）：开关组件在 Stage/Companion/CompanionStageView.swift
                    CompanionSettingCard()
                    // 低功耗（U-05）：开关在 UI/LowPower.swift
                    LowPowerSettingRow()
                } header: {
                    Text("外观")
                }
                Section {
                    NavigationLink {
                        DoctorScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "体检", detail: "快检 / 深检、诊断说明、六层、会话回看")
                    }
                    .accessibilityIdentifier("open_doctor")
                    NavigationLink {
                        AboutScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "关于与诊断", detail: "版本、引擎身份")
                    }
                    .accessibilityIdentifier("open_about")
                } header: {
                    Text("关于")
                }
            }
            .scrollContentBackground(.hidden)
            .background(p.surface0)
            .navigationTitle("设置")
            // 每次回到这一页、引擎重启（代数变了）都重读一次自主开关
            .task(id: bus.generation) {
                autonomyOn = await app.engine.autonomySettings().enabled
            }
        }
    }
}

/// 外观 → 主题：12 套旗舰主题（电脑端 ThemeId::ALL 的顺序），外加「跟随系统明暗」。选了立刻生效，存在 UserDefaults。
@MainActor
struct ThemePickerScreen: View {
    @Environment(\.palette) private var p
    @AppStorage(SoulThemePrefs.key) private var themeId = ""

    var body: some View {
        List {
            Section {
                row(id: "", title: "跟随系统明暗", detail: "深色用「\(SoulPalette.abyssal.name)」，浅色用「\(SoulPalette.celadon.name)」", swatch: nil)
            }
            Section {
                ForEach(SoulPalette.all) { t in
                    row(id: t.id, title: t.name, detail: t.isLight ? "浅色" : "深色", swatch: t)
                }
            } header: {
                Text("旗舰十二曜")
            }
            // 导入的社区主题（U-14）：Theme/CommunityThemes.swift
            CommunityThemeSection()
        }
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .navigationTitle("主题")
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("theme_picker")
    }

    private func row(id: String, title: String, detail: String, swatch: SoulPalette?) -> some View {
        Button {
            themeId = id
        } label: {
            HStack(spacing: 12) {
                if let s = swatch {
                    // 色样：底色 + 强调色 + 正文色
                    HStack(spacing: 0) {
                        s.surface1
                        s.accentPrimary
                        s.textPrimary
                    }
                    .frame(width: 48, height: 28)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(p.hairline, lineWidth: 1))
                } else {
                    Image(systemName: "circle.lefthalf.filled")
                        .frame(width: 48, height: 28)
                        .foregroundColor(p.accentPrimary)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).foregroundColor(p.textPrimary)
                    Text(detail).font(.caption).foregroundColor(p.textSecondary)
                }
                Spacer(minLength: 4)
                if themeId == id {
                    Image(systemName: "checkmark").foregroundColor(p.accentPrimary)
                }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id.isEmpty ? "theme_follow_system" : "theme_\(id)")
        .accessibilityAddTraits(themeId == id ? .isSelected : [])
    }
}

/// 关于与诊断：版本和引擎身份。
@MainActor
struct AboutScreen: View {
    let engine: EngineApi
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var info: AboutInfo? = nil
    private var appVersion: String {
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "?"
    }

    private var debugSuffix: String {
        #if DEBUG
        return "（调试版）"
        #else
        return ""
        #endif
    }

    var body: some View {
        List {
            Section {
                Text("AgentSoul 手机端 " + appVersion + debugSuffix)
                    .accessibilityIdentifier("about_version")
            } header: {
                Text("版本")
            }
            Section {
                if let i = info {
                    if i.engineKind == "fake" {
                        Text("演示模式：没接上引擎，数据是假的")
                            .foregroundStyle(p.warn)
                    } else {
                        Text("内核 " + i.coreVersion + " · FFI " + String(i.ffiApiVersion))
                        Text("构建 " + i.gitRev)
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                            .textSelection(.enabled)
                    }
                } else {
                    ProgressView()
                }
            } header: {
                Text("引擎")
            }
        }
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .navigationTitle("关于与诊断")
        // 引擎重启（代数变了）重读一次
        .task(id: bus.generation) { info = await engine.about() }
        .accessibilityIdentifier("about_page")
    }
}
