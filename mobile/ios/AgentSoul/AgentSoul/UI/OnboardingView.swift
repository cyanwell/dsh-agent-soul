import SwiftUI

/// 首启三步（同安卓 OnboardingScreen，源自电脑端「首启 3 步引导」）：① 认识 → ② 配置模型 → ③ 启程。
/// 模型那一步可以跳过，以后在设置里配。
@MainActor
struct OnboardingView: View {
    @EnvironmentObject private var app: AppModel
    @Environment(\.palette) private var p
    @State private var step = 0
    @State private var name = ""
    @State private var call = ""
    @State private var ledger = ""
    @State private var llm: Readiness? = nil
    @State private var error: String? = nil
    @State private var busy = false
    @State private var defaultsLoaded = false

    private var namesFilled: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && !call.trimmingCharacters(in: .whitespaces).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("AgentSoul 首启 3 步引导")
                .font(.title3.bold())
                .foregroundStyle(p.textPrimary)
                .padding(.horizontal, 24)
                .padding(.top, 16)
            WizardStepper(step: step, labels: ["1 认识", "2 配置模型", "3 启程"])
                .padding(.horizontal, 24)
                .padding(.vertical, 12)
            Group {
                switch step {
                case 0:
                    meetStep
                case 1:
                    NavigationStack {
                        ProvidersScreen(engine: app.engine)
                    }
                default:
                    departStep
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            ErrorLine(text: error) { error = nil }
                .padding(.horizontal, 24)
            HStack(spacing: 8) {
                if step > 0 {
                    Button("上一步") { step -= 1 }
                        .buttonStyle(.bordered)
                        .accessibilityIdentifier("onboarding_back")
                }
                Spacer()
                switch step {
                case 0:
                    Button("下一步") { step = 1 }
                        .buttonStyle(.borderedProminent)
                        .disabled(!namesFilled)
                        .accessibilityIdentifier("onboarding_next")
                case 1:
                    Button("下一步") { step = 2 }
                        .buttonStyle(.borderedProminent)
                        .accessibilityIdentifier("onboarding_next_model")
                default:
                    Button(busy ? "启程中…" : "完成并启程") { finish() }
                        .buttonStyle(.borderedProminent)
                        .disabled(!namesFilled || busy)
                        .accessibilityIdentifier("onboarding_done")
                }
            }
            .padding(.horizontal, 24)
            .padding(.vertical, 12)
        }
        .background(p.surface0.ignoresSafeArea())
        .task {
            guard !defaultsLoaded else { return }
            defaultsLoaded = true
            let d = await app.engine.onboardingDefaults()
            if name.isEmpty { name = d.assistantName }
            if call.isEmpty { call = d.userCall }
        }
        .onChange(of: step) { s in
            if s == 2 {
                Task { await refreshLlm() }
            }
        }
    }

    private var meetStep: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                Text("第一次见面")
                    .font(.title2.bold())
                    .foregroundStyle(p.textPrimary)
                Text("给这个住在手机里的灵魂起个名字，再告诉它怎么称呼你。以后都可以在书房里改（hub/SELF.src.md）。")
                    .font(.body)
                    .foregroundStyle(p.textSecondary)
                LabeledField(title: "它叫什么", text: $name, id: "onboarding_name")
                LabeledField(title: "它怎么称呼你", text: $call, id: "onboarding_call")
                LabeledField(
                    title: "它的账本叫什么（可不填）",
                    text: $ledger,
                    id: "onboarding_ledger",
                    placeholder: "不填就叫「\(defaultLedgerName)」",
                    hint: "账本只追加、不能改，记着承诺、事实、得失。名字随时能在设置里改。"
                )
            }
            .padding(.horizontal, 24)
        }
    }

    private var departStep: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Text("一切准备就绪，即将启程")
                    .font(.title3.bold())
                    .foregroundStyle(p.textPrimary)
                SoulCard {
                    Text("它叫：\(name)")
                    Text("它称呼你：\(call)")
                    Text("账本：" + (ledger.trimmingCharacters(in: .whitespaces).isEmpty ? defaultLedgerName : ledger.trimmingCharacters(in: .whitespaces)))
                    Text(llmLine)
                        .foregroundStyle(llm?.ready == true ? p.ok : p.warn)
                        .accessibilityIdentifier("onboarding_llm")
                }
            }
            .padding(.horizontal, 24)
        }
    }

    private var llmLine: String {
        guard let r = llm else { return "对话模型：读取中…" }
        if r.ready { return "对话模型：\(r.provider) / \(r.model) · 可以对话" }
        return "对话模型：还不能用（\(r.reason ?? "没配好")），以后在「设置 → 模型与供应商」配"
    }

    private func refreshLlm() async {
        do {
            llm = try await app.engine.status().llm
        } catch {
            self.error = describeError(error)
        }
    }

    private func finish() {
        busy = true
        let l = ledger.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                try await app.engine.completeOnboarding(
                    assistantName: name.trimmingCharacters(in: .whitespacesAndNewlines),
                    userCall: call.trimmingCharacters(in: .whitespacesAndNewlines),
                    ledgerName: l.isEmpty ? nil : l
                )
                await app.refresh()
            } catch {
                self.error = describeError(error)
            }
            busy = false
        }
    }
}

/// 三节点进度条（电脑端 render_wizard_stepper）。
struct WizardStepper: View {
    @Environment(\.palette) private var p
    let step: Int
    let labels: [String]

    var body: some View {
        HStack(spacing: 6) {
            ForEach(Array(labels.enumerated()), id: \.offset) { i, label in
                let c = i <= step ? p.accentPrimary : p.textMuted
                Circle().fill(c).frame(width: 10, height: 10)
                Text(label)
                    .font(.caption)
                    .foregroundStyle(c)
                    .fixedSize()
                if i < labels.count - 1 {
                    Rectangle()
                        .fill(i < step ? p.accentPrimary : p.hairline)
                        .frame(height: 1)
                        .frame(maxWidth: .infinity)
                }
            }
        }
    }
}
