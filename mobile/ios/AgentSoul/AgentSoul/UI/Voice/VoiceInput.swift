import AVFoundation
import Speech
import SwiftUI

/// 语音输入（v4.2.4 对齐 H-12；同安卓 ui/voice/VoiceInput.kt）。
///
/// - **默认关**，在「设置 → 灵魂 → 语音输入」打开（`@AppStorage(VoiceInputPrefs.key)`，只存本机）。
/// - 用系统的 `SFSpeechRecognizer`：不接任何要 Key 的服务、不引新依赖、不录音存盘。识别可能由系统服务联网完成
///   （设备支持离线识别时由系统决定），设置里说清楚。
/// - 输入框旁一个话筒：点一下开始听，再点一下停；识别出的文字**追加进输入框**，不自动发送。
/// - 第一次用时申请「语音识别」和「麦克风」两个权限（Info.plist 的说明在 project.yml）。
enum VoiceInputPrefs {
    static let key = "voice_input_enabled"
}

/// 一次听写：管 AVAudioEngine 和识别任务的生命周期。
@MainActor
final class VoiceDictation: ObservableObject {
    enum State: Equatable {
        case idle
        case listening(partial: String)
        case failed(String)
    }

    @Published private(set) var state: State = .idle

    private let recognizer = SFSpeechRecognizer()
    private let engine = AVAudioEngine()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var onText: ((String) -> Void)?

    var available: Bool { recognizer?.isAvailable ?? false }

    var isListening: Bool {
        if case .listening = state { return true }
        return false
    }

    /// 点话筒：在听就停，没在听就（必要时先要权限）开始。
    func toggle(onText: @escaping (String) -> Void) {
        if isListening {
            stop()
            return
        }
        self.onText = onText
        SFSpeechRecognizer.requestAuthorization { status in
            Task { @MainActor in
                guard status == .authorized else {
                    self.state = .failed("没有语音识别权限，可以在系统设置里打开")
                    return
                }
                let done: (Bool) -> Void = { granted in
                    Task { @MainActor in
                        if granted { self.start() } else { self.state = .failed("没有麦克风权限，可以在系统设置里打开") }
                    }
                }
                // 部署目标是 iOS 16：17 起用 AVAudioApplication，16 用 AVAudioSession（17 起标了弃用）
                if #available(iOS 17.0, *) {
                    AVAudioApplication.requestRecordPermission(completionHandler: done)
                } else {
                    AVAudioSession.sharedInstance().requestRecordPermission(done)
                }
            }
        }
    }

    private func start() {
        guard let recognizer, recognizer.isAvailable else {
            state = .failed("系统语音识别现在用不了")
            return
        }
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement, options: .duckOthers)
            try session.setActive(true, options: .notifyOthersOnDeactivation)
            let req = SFSpeechAudioBufferRecognitionRequest()
            req.shouldReportPartialResults = true
            request = req
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            input.removeTap(onBus: 0)
            input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
                req.append(buffer)
            }
            engine.prepare()
            try engine.start()
            state = .listening(partial: "")
            task = recognizer.recognitionTask(with: req) { [weak self] result, error in
                Task { @MainActor in
                    guard let self else { return }
                    if let result {
                        let text = result.bestTranscription.formattedString
                        if result.isFinal {
                            self.finish()
                            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !t.isEmpty { self.onText?(t) }
                            return
                        }
                        if self.isListening { self.state = .listening(partial: text) }
                    } else if error != nil {
                        self.finish()
                        self.state = .failed("没听清，再说一次试试")
                    }
                }
            }
        } catch {
            finish()
            state = .failed("启动语音识别失败")
        }
    }

    /// 说完了：停止收音，让识别把已经听到的交出来（结果走 isFinal）。
    func stop() {
        if engine.isRunning {
            engine.stop()
            engine.inputNode.removeTap(onBus: 0)
        }
        request?.endAudio()
    }

    private func finish() {
        stop()
        task = nil
        request = nil
        state = .idle
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    func cancel() {
        task?.cancel()
        finish()
    }
}

/// 输入框旁的话筒按钮。设置里没打开时不画。
struct VoiceMicButton: View {
    @AppStorage(VoiceInputPrefs.key) private var enabled = false
    @StateObject private var dictation = VoiceDictation()
    @Environment(\.palette) private var p
    /// 收到一段识别结果，由调用方追加进输入框。
    let onText: (String) -> Void

    // 显式写出来：有 private 的属性包装时，合成的逐成员构造器是 private，别的文件调不了
    init(onText: @escaping (String) -> Void) {
        self.onText = onText
    }

    var body: some View {
        if enabled {
            Button {
                dictation.toggle(onText: onText)
            } label: {
                Image(systemName: dictation.isListening ? "mic.fill" : "mic")
                    .foregroundStyle(dictation.isListening ? p.accentPrimary : p.textSecondary)
            }
            .buttonStyle(.plain)
            .padding(.bottom, 6)
            .accessibilityLabel(label)
            .accessibilityIdentifier("chat_voice")
            .onDisappear { dictation.cancel() }
        }
    }

    private var label: String {
        switch dictation.state {
        case .idle: return "语音输入"
        case .listening(let partial): return partial.isEmpty ? "正在听，点一下结束" : "正在听：\(partial)"
        case .failed(let message): return "语音输入：\(message)"
        }
    }
}

/// 设置里的一行：开关和说明。
struct VoiceInputSettingRow: View {
    @AppStorage(VoiceInputPrefs.key) private var enabled = false
    @Environment(\.palette) private var p

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Toggle(isOn: $enabled) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("语音输入")
                    Text("在输入框旁边显示话筒。识别出的文字放进输入框，你看过再发；用的是系统自带的语音识别，不接别的服务。")
                        .font(.caption)
                        .foregroundStyle(p.textSecondary)
                }
            }
            .accessibilityIdentifier("voice_switch")
            Text("识别可能由系统的语音服务联网完成（取决于系统设置）；我们不录音存盘，也不把声音发给模型服务。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
    }
}
