import SwiftUI

/// 底栏「设置」：模型与供应商、灵魂（心跳、提示与语音）、数据（灵魂方舟）、外观（先用默认主题）、关于。
@MainActor
struct SettingsScreen: View {
    @EnvironmentObject private var app: AppModel
    @Environment(\.palette) private var p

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
                } header: {
                    Text("模型")
                }
                Section {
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
                } header: {
                    Text("灵魂")
                }
                Section {
                    NavigationLink {
                        ArkScreen(engine: app.engine)
                    } label: {
                        EntryLabel(title: "灵魂方舟", detail: "导出书房、账本、会话；扫到密钥整个拦下")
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
        }
    }
}

/// 关于与诊断：版本和引擎身份。
@MainActor
struct AboutScreen: View {
    let engine: EngineApi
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
        .task { info = await engine.about() }
        .accessibilityIdentifier("about_page")
    }
}
