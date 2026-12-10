import SwiftUI

// 设置 → 提示与语音（V-13，同安卓 ui/settings/NotifyScreen.kt；电脑端 notify/panel.rs；UI-CONTRACT §1.7a）。
// 该不该响由引擎判，这里只改设置、测试和试听（都交给 Notifier 放）。设置整份读、整份存；
// 有一项不合规引擎报 Invalid，field 是点分字段名，对应的输入框下面标红。
// 语音密钥规则同 API Key：只在输入框里待到点「保存密钥」，交出去立刻清空，不回显明文。
// 和电脑端有意不同：没有 Edge 引擎、没有常用语音库、没有播放端选择（只有本机）。

/// 保存被拒时引擎点名的字段和原因。
struct NotifyFieldProblem: Equatable {
    var field: String
    var message: String
}

@MainActor
final class NotifyModel: ObservableObject {
    let engine: EngineApi
    let notifier: Notifier
    /// 引擎里存着的设置（nil = 还没读到）。
    @Published var saved: NotifyPrefs? = nil
    /// 正在改的那份。
    @Published var draft = NotifyPrefs.defaults
    @Published var keys: NotifyKeys? = nil
    @Published var voices: [LocalVoiceOption] = []
    @Published var notice: String? = nil
    @Published var error: String? = nil
    @Published var fieldError: NotifyFieldProblem? = nil
    @Published var working = false

    init(engine: EngineApi, notifier: Notifier) {
        self.engine = engine
        self.notifier = notifier
    }

    var dirty: Bool { saved != nil && draft != saved }

    func load() async {
        let s = await engine.notifySettings()
        saved = s
        draft = s
        keys = await engine.notifyStatus()
        voices = notifier.localVoices()
    }

    func save() {
        let d = draft
        working = true
        error = nil
        notice = nil
        fieldError = nil
        Task {
            do {
                let s = try await engine.setNotifySettings(d)
                saved = s
                draft = s
                notice = "已保存"
            } catch {
                if let e = error as? EngineError, let f = e.field {
                    fieldError = NotifyFieldProblem(field: f, message: e.message)
                } else {
                    self.error = describeError(error)
                }
            }
            working = false
        }
    }

    func revert() {
        if let s = saved { draft = s }
        fieldError = nil
    }

    /// 引擎点名这个字段时的原因。
    func problem(_ field: String) -> String? {
        fieldError?.field == field ? fieldError?.message : nil
    }

    /// 密钥进密钥柜，不回显明文（规则同 API Key）。
    func setKey(_ voice: VoiceEngine, _ key: String) {
        runKey("密钥已加密保存") { try await self.engine.setTtsKey(voice, key: key) }
    }

    func clearKey(_ voice: VoiceEngine) {
        runKey("已清除密钥") { try await self.engine.clearTtsKey(voice) }
    }

    private func runKey(_ done: String, _ body: @escaping () async throws -> Void) {
        working = true
        error = nil
        notice = nil
        Task {
            do {
                try await body()
                notice = done
            } catch {
                self.error = describeError(error)
            }
            keys = await engine.notifyStatus()
            working = false
        }
    }

    func test(_ kind: CueKind) {
        notifier.test(kind)
        notice = kind == .attention ? "已试响「需要你操作」" : "已试响「任务完成」"
    }

    func preview(_ text: String) {
        notice = "正在试听…"
        error = nil
        Task {
            let why = await notifier.preview(text)
            notice = why.map { "试听没成功：\($0)" } ?? "试听已播放"
        }
    }

    /// 套用在线语音的一键模板（只填地址、模型、音色、格式；协议不变，密钥另存）。
    func applyPreset(_ preset: VoicePreset) {
        draft.tts.api.baseUrl = preset.baseUrl
        draft.tts.api.model = preset.model
        draft.tts.api.voice = preset.voice
        draft.tts.api.format = preset.format
    }
}

fileprivate func voiceEngineLabel(_ e: VoiceEngine) -> String {
    switch e {
    case .local: return "本机语音"
    case .breezeblue: return "BreezeBlue"
    case .api: return "在线 API"
    }
}

fileprivate func voiceEngineTag(_ e: VoiceEngine) -> String {
    switch e {
    case .local: return "local"
    case .breezeblue: return "breezeblue"
    case .api: return "api"
    }
}

fileprivate func voiceApiLabel(_ k: VoiceApiKind) -> String {
    switch k {
    case .openai: return "OpenAI 兼容"
    case .fish: return "Fish Audio"
    case .cosyvoice: return "CosyVoice"
    case .gptsovits: return "GPT-SoVITS"
    case .doubao: return "豆包语音"
    }
}

fileprivate func voiceFormatLabel(_ f: VoiceFormat) -> String {
    switch f {
    case .wav: return "wav"
    case .mp3: return "mp3"
    case .auto: return "自动"
    }
}

/// 0...100 的整数 ↔ 滑块。
fileprivate func percentBinding(_ b: Binding<UInt32>) -> Binding<Double> {
    Binding(
        get: { Double(b.wrappedValue) },
        set: { b.wrappedValue = UInt32(max(0, min(100, $0.rounded()))) }
    )
}

/// -10...10 的语速 ↔ 滑块。
fileprivate func rateBinding(_ b: Binding<Int32>) -> Binding<Double> {
    Binding(
        get: { Double(b.wrappedValue) },
        set: { b.wrappedValue = Int32(max(-10, min(10, $0.rounded()))) }
    )
}

/// 0...1 的小数 ↔ 滑块。
fileprivate func unitBinding(_ b: Binding<Float>) -> Binding<Double> {
    Binding(
        get: { Double(b.wrappedValue) },
        set: { b.wrappedValue = Float(max(0, min(1, $0))) }
    )
}

@MainActor
struct NotifyScreen: View {
    @StateObject private var model: NotifyModel
    @Environment(\.palette) private var p
    @State private var sample = "你好，我是你的 AgentSoul。"
    /// 语音密钥输入框（只待到提交；不进 UserDefaults）。
    @State private var keyText = ""

    init(engine: EngineApi, notifier: Notifier) {
        _model = StateObject(wrappedValue: NotifyModel(engine: engine, notifier: notifier))
    }

    var body: some View {
        Group {
            if model.saved == nil {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                form
            }
        }
        .background(p.surface0)
        .navigationTitle("提示与语音")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("保存") { model.save() }
                    .disabled(!model.dirty || model.working)
                    .accessibilityIdentifier("notify_save")
            }
        }
        .task { await model.load() }
    }

    private var form: some View {
        List {
            statusSection
            chimeSection
            eventSection(
                "需要你操作时（ask_user、审批、回合停在半路）",
                key: "attention",
                prefs: $model.draft.attention,
                footer: "ask_user、审批不看回合时长。"
            )
            eventSection("任务完成时", key: "done", prefs: $model.draft.done, footer: nil)
            Section {
                SettingToggleRow(
                    title: "自主回合做完也响",
                    detail: "默认关",
                    isOn: $model.draft.includeAutonomy,
                    id: "notify_include_autonomy"
                )
            }
            voiceSection
            if model.draft.tts.engine != .local {
                keySection(model.draft.tts.engine)
            }
            previewSection
        }
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        // 换引擎：没交的密钥清掉，不带到另一个引擎
        .onChange(of: model.draft.tts.engine) { _ in keyText = "" }
    }

    /// 顶上：保存结果、引擎点名的字段、还原。
    @ViewBuilder
    private var statusSection: some View {
        if model.notice != nil || model.error != nil || model.fieldError != nil || model.dirty {
            Section {
                if let n = model.notice {
                    Text(n)
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                        .accessibilityIdentifier("notify_notice")
                }
                if let fe = model.fieldError {
                    Text("没保存：\(fe.field)：\(fe.message)")
                        .font(.footnote)
                        .foregroundStyle(p.err)
                        .accessibilityIdentifier("notify_field_error")
                }
                if model.error != nil {
                    ErrorLine(text: model.error) { model.error = nil }
                }
                if model.dirty {
                    Button("还原成已保存的设置") { model.revert() }
                        .accessibilityIdentifier("notify_revert")
                }
            }
        }
    }

    private var chimeSection: some View {
        Section {
            SettingToggleRow(title: "提示音总开关", isOn: $model.draft.enabled, id: "notify_enabled")
            VStack(alignment: .leading, spacing: 4) {
                Text("音量 \(model.draft.volume)")
                    .font(.subheadline)
                    .foregroundStyle(p.textSecondary)
                Slider(value: percentBinding($model.draft.volume), in: 0...100, step: 1)
                    .accessibilityIdentifier("notify_volume")
            }
            SettingNumberRow(
                title: "两次提示至少间隔（秒，0～3600）",
                value: $model.draft.cooldownSec,
                id: "notify_cooldown",
                error: model.problem("cooldownSec")
            )
            HStack(spacing: 20) {
                Button("测试：需要你操作") { model.test(.attention) }
                    .accessibilityIdentifier("notify_test_attention")
                Button("测试：完成") { model.test(.done) }
                    .accessibilityIdentifier("notify_test_done")
            }
            .buttonStyle(.borderless)
        } header: {
            Text("提示音")
        } footer: {
            Text("测试用的是已保存的设置。静音模式（侧边静音开关）下不出声；只在本机放，和正在放的音乐混在一起，不打断它。")
        }
    }

    private func eventSection(_ title: String, key: String, prefs: Binding<NotifyEventPrefs>, footer: String?) -> some View {
        Section {
            SettingToggleRow(title: "提示", isOn: prefs.enabled, id: "notify_\(key)_enabled")
            SettingNumberRow(
                title: "回合至少多长才响（秒）",
                value: prefs.minTurnSec,
                id: "notify_\(key)_min",
                error: model.problem("\(key).minTurnSec")
            )
            Picker("响什么", selection: prefs.mode) {
                Text("默认提示音").tag(NotifySound.chime)
                Text("念一句话").tag(NotifySound.tts)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("notify_\(key)_mode")
            if prefs.wrappedValue.mode == .tts {
                TextField("播报文字（≤500 字）", text: prefs.text, axis: .vertical)
                    .lineLimit(1...4)
                    .accessibilityIdentifier("notify_\(key)_text")
                if let e = model.problem("\(key).text") {
                    Text(e)
                        .font(.caption)
                        .foregroundStyle(p.err)
                }
            }
        } header: {
            Text(title)
        } footer: {
            if let f = footer { Text(f) }
        }
    }

    private var voiceSection: some View {
        Section {
            Picker("引擎", selection: $model.draft.tts.engine) {
                ForEach(VoiceEngine.allCases, id: \.self) { e in
                    Text(voiceEngineLabel(e)).tag(e)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("tts_engine")
            switch model.draft.tts.engine {
            case .local:
                localVoiceRows
            case .breezeblue:
                breezeRows
            case .api:
                apiRows
            }
        } header: {
            Text("语音播报引擎")
        } footer: {
            Text("「念一句话」时用这里的引擎。本机语音由系统合成，不联网；在线引擎合成失败或超过 20 秒，会退回默认提示音。")
        }
    }

    @ViewBuilder
    private var localVoiceRows: some View {
        let voice = model.draft.tts.local.voice
        Picker("本机语音", selection: $model.draft.tts.local.voice) {
            Text("系统默认").tag("")
            if !voice.isEmpty && !model.voices.contains(where: { $0.id == voice }) {
                Text("\(voice)（这台设备上没有）").tag(voice)
            }
            ForEach(model.voices) { v in
                Text("\(v.name)（\(v.language)）").tag(v.id)
            }
        }
        .pickerStyle(.menu)
        .accessibilityIdentifier("tts_local_voice")
        VStack(alignment: .leading, spacing: 4) {
            Text("语速 \(model.draft.tts.local.rate)（-10～10）")
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            Slider(value: rateBinding($model.draft.tts.local.rate), in: -10...10, step: 1)
        }
        VStack(alignment: .leading, spacing: 4) {
            Text("语音音量 \(model.draft.tts.local.volume)")
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            Slider(value: percentBinding($model.draft.tts.local.volume), in: 0...100, step: 1)
        }
    }

    @ViewBuilder
    private var breezeRows: some View {
        textRow("服务地址（空着用默认）", $model.draft.tts.breezeblue.baseUrl, field: "tts.breezeblue.baseUrl", url: true)
        textRow("音色 ID（中文）", $model.draft.tts.breezeblue.voiceId, field: "tts.breezeblue.voiceId")
        textRow("音色 ID（英文，可空）", $model.draft.tts.breezeblue.voiceIdEn, field: "tts.breezeblue.voiceIdEn")
        textRow("音色 ID（日文，可空）", $model.draft.tts.breezeblue.voiceIdJa, field: "tts.breezeblue.voiceIdJa")
        VStack(alignment: .leading, spacing: 4) {
            Text(String(format: "稳定度 %.2f", Double(model.draft.tts.breezeblue.stability)))
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            Slider(value: unitBinding($model.draft.tts.breezeblue.stability), in: 0...1)
        }
        VStack(alignment: .leading, spacing: 4) {
            Text(String(format: "相似度 %.2f", Double(model.draft.tts.breezeblue.similarityBoost)))
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            Slider(value: unitBinding($model.draft.tts.breezeblue.similarityBoost), in: 0...1)
        }
        SettingToggleRow(title: "念之前去掉 Markdown 记号", isOn: $model.draft.tts.breezeblue.cleanMarkdown, id: "tts_breeze_clean_md")
    }

    @ViewBuilder
    private var apiRows: some View {
        let api = model.draft.tts.api
        Picker("协议", selection: $model.draft.tts.api.provider) {
            ForEach(VoiceApiKind.allCases, id: \.self) { k in
                Text(voiceApiLabel(k)).tag(k)
            }
        }
        .pickerStyle(.menu)
        .accessibilityIdentifier("tts_api_provider")
        if let preset = model.keys?.presets.first(where: { $0.provider == api.provider }) {
            Button("套用「\(preset.name)」模板") { model.applyPreset(preset) }
                .accessibilityIdentifier("tts_api_preset")
            if !preset.note.isEmpty {
                Text(preset.note)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
        }
        textRow("Base URL", $model.draft.tts.api.baseUrl, field: "tts.api.baseUrl", url: true)
        textRow("模型", $model.draft.tts.api.model, field: "tts.api.model")
        textRow("音色", $model.draft.tts.api.voice, field: "tts.api.voice")
        Picker("音频格式", selection: $model.draft.tts.api.format) {
            ForEach(VoiceFormat.allCases, id: \.self) { f in
                Text(voiceFormatLabel(f)).tag(f)
            }
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier("tts_api_format")
    }

    private func textRow(_ title: String, _ text: Binding<String>, field: String, url: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            TextField(title, text: text)
                .textFieldStyle(.roundedBorder)
                .keyboardType(url ? .URL : .default)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("tts_field_\(field)")
            if let e = model.problem(field) {
                Text(e)
                    .font(.caption)
                    .foregroundStyle(p.err)
            }
        }
    }

    private func keySection(_ engine: VoiceEngine) -> some View {
        let has = engine == .api ? (model.keys?.apiHasKey ?? false) : (model.keys?.breezeblueHasKey ?? false)
        let reentry = engine == .api ? (model.keys?.apiKeyNeedsReentry ?? false) : (model.keys?.breezeblueKeyNeedsReentry ?? false)
        return Section {
            VoiceKeyBox(
                tag: voiceEngineTag(engine),
                has: has,
                needsReentry: reentry,
                busy: model.working,
                key: $keyText,
                onSave: { model.setKey(engine, $0) },
                onClear: { model.clearKey(engine) }
            )
        } header: {
            Text("\(voiceEngineLabel(engine)) 的密钥")
        } footer: {
            Text("密钥进钥匙串加密保存，不进设置文件，也不回显。")
        }
    }

    private var previewSection: some View {
        Section {
            TextField("试听文字", text: $sample)
                .accessibilityIdentifier("tts_sample")
            Button("立即试听（用已保存的引擎）") { model.preview(sample) }
                .disabled(sample.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("tts_preview")
        } header: {
            Text("试听")
        } footer: {
            Text("试听用的是已保存的设置；改了引擎请先点右上角「保存」。")
        }
    }
}

/// 语音密钥：只在输入框里待到点「保存密钥」，提交后立刻清空；不回显明文（UI-CONTRACT §3.1 第 4 条）。
/// 输入框的字由页面持有（换引擎时页面清空它，没交的密钥不带到另一个引擎）。
struct VoiceKeyBox: View {
    @Environment(\.palette) private var p
    let tag: String
    let has: Bool
    let needsReentry: Bool
    let busy: Bool
    @Binding var key: String
    var onSave: (String) -> Void
    var onClear: () -> Void

    private var prompt: String {
        if needsReentry { return "密钥（需要重新输入）" }
        if has { return "密钥（已保存；重新填会覆盖）" }
        return "密钥（只存加密后的密文）"
    }

    var body: some View {
        if needsReentry {
            // 存过但解不开（比如换机、钥匙串被清）：提示重新输入，不是「没有密钥」
            Text("密钥需要重新输入（存过，但现在解不开）")
                .font(.footnote)
                .foregroundStyle(p.err)
                .accessibilityIdentifier("tts_key_reentry_\(tag)")
        } else {
            Text(has ? "已保存密钥" : "还没有密钥")
                .font(.footnote)
                .foregroundStyle(has ? p.ok : p.textMuted)
                .accessibilityIdentifier("tts_key_state_\(tag)")
        }
        SecureField(prompt, text: $key)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .accessibilityIdentifier("tts_key_\(tag)")
        Button("保存密钥") {
            // 密钥只在输入框里待到提交：交出去就清空
            let k = key
            key = ""
            onSave(k)
        }
        .disabled(key.isEmpty || busy)
        .accessibilityIdentifier("tts_key_save_\(tag)")
        if has || needsReentry {
            Button("清除密钥", role: .destructive) { onClear() }
                .disabled(busy)
                .accessibilityIdentifier("tts_key_clear_\(tag)")
        }
    }
}
