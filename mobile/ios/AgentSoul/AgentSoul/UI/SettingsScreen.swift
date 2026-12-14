import SwiftUI

/// 底栏「设置」（分组同安卓 Settings.kt SettingsScreen）：
/// - 模型：模型与供应商、模型价格；
/// - 灵魂：灵魂机制（自主思考、主动想起、换气）、心跳、提示与语音；
/// - 数据：用量与花费（右边挂花费胶囊）、灵魂方舟；
/// - 外观（先用默认主题）；
/// - 关于：体检、关于与诊断。
@MainActor
struct SettingsScreen: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    /// 自主开没开（「灵魂机制」一行的说明用）；还没读到是 nil。
    @State private var autonomyOn: Bool? = nil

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
                    EntryLabel(
                        title: "默认主题 · 跟随系统明暗",
                        detail: "深色用「\(SoulPalette.abyssal.name)」，浅色用「\(SoulPalette.celadon.name)」。更多主题以后再做。"
                    )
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
