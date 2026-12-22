import AVFoundation
import Combine
import UIKit

/// 本机语音的一项（设置页「本机语音」下拉用）。id 是 AVSpeechSynthesisVoice.identifier，存进设置的就是它。
struct LocalVoiceOption: Identifiable, Equatable {
    var id: String
    var name: String
    var language: String
}

/// 提示音与语音播报的播放端（V-13，同安卓 engine/Notifier.kt；UI-CONTRACT §1.7a）。
///
/// - **该不该响由引擎判**（notifyTurnEnded / notifyAttention：开关、回合时长、冷却、去重都在 Rust 里）；
///   这里订阅 EngineBus 的 turnEnded / attention，把事实交进去，拿到 SoundCue 就放。
/// - **怎么放**：cue 没有文字 → 默认提示音（notifyChimeWav 的 WAV）；本机引擎 → AVSpeechSynthesizer；
///   在线引擎 → notifySynthesize 拿音频（最多等 20 秒）。音频都用 AVAudioPlayer(data:)。合成失败、超时、放不出来，一律退回默认提示音。
/// - **音频会话用 .ambient**：天然和别的 App 混音，不打断用户正在听的音乐；而且跟随静音开关（静音时不出声），
///   和安卓「勿扰模式下不出声」一个意思。没选 .playback + mixWithOthers：那样静音模式下也会响，对提示音来说太吵。
/// - **后台提醒（G13）**：App 不在前台时，需要你处理的事和回合结束各发一条本地通知（引擎说该响时带系统提示音，见 LocalAlerts）。
/// - 同一时刻只放一条（串行），新的一条等上一条放完。任何失败都在这里吞掉，提示音坏了不许影响回合。
/// - 由 AppModel 建一次（start() 只订阅一次）。
@MainActor
final class Notifier {
    private let engine: EngineApi
    /// 第一次发消息时问通知权限；UI 测试里不问（系统弹窗会挡住测试）。
    private let allowPermissionPrompt: Bool
    /// 问过通知权限（不管结果）后回调：AppModel 据此重报平台事实。
    var onAuthorizationChange: (() -> Void)? = nil

    private var subscriptions = Set<AnyCancellable>()
    private var started = false
    private var askedPermission = false
    /// 串行队列的尾巴：新的一条等它放完。
    private var tail: Task<Void, Never>? = nil
    /// 正在放的那一段（AVAudioPlayer 要有人持有，放完才释放）。
    private var player: AVAudioPlayer? = nil
    private let speech = AVSpeechSynthesizer()

    /// 一段提示音 / 合成音频最长放多久（防播放器不回调把串行队列占死）。
    private static let playLimitSec: Double = 90
    /// 在线合成最多等多久（同电脑端）。
    private static let synthLimitSec: Double = 20
    /// 设置页试听整体最多等多久。
    private static let previewLimitSec: Double = 45

    init(engine: EngineApi, allowPermissionPrompt: Bool) {
        self.engine = engine
        self.allowPermissionPrompt = allowPermissionPrompt
    }

    /// 订阅引擎事件。只订阅一次。EngineBus 的事件都在主线程上发。
    func start() {
        guard !started else { return }
        started = true
        let bus = EngineBus.shared
        bus.turnEnded
            .sink { [weak self] e in self?.turnEnded(e) }
            .store(in: &subscriptions)
        bus.attention
            .sink { [weak self] a in self?.attention(a) }
            .store(in: &subscriptions)
        bus.turnStarted
            .sink { [weak self] t in self?.turnStarted(t) }
            .store(in: &subscriptions)
    }

    // —— 设置页用 ——

    /// 「测试」：不受总开关、冷却约束（引擎标了 test）。静音开关打开时照样不响。
    func test(_ kind: CueKind) {
        let engine = self.engine
        Task { [weak self] in
            let cue = await engine.notifyTest(kind)
            self?.enqueue(cue)
        }
    }

    /// 「立即试听」：用已保存的引擎念一句。返回 nil 表示放出来了，否则是给人看的失败原因。和提示音排同一个队。
    func preview(_ text: String) async -> String? {
        let previous = tail
        let job = Task { [weak self] () -> String? in
            await previous?.value
            guard let self = self else { return nil }
            return await self.runPreview(text)
        }
        tail = Task { _ = await job.value }
        return await job.value
    }

    /// 本机装了哪些语音（中文排前面），给设置页的下拉用。空名字 = 系统默认，由设置页自己加。
    func localVoices() -> [LocalVoiceOption] {
        AVSpeechSynthesisVoice.speechVoices()
            .map { LocalVoiceOption(id: $0.identifier, name: $0.name, language: $0.language) }
            .sorted { a, b in
                let za = a.language.hasPrefix("zh"), zb = b.language.hasPrefix("zh")
                if za != zb { return za }
                if a.language != b.language { return a.language < b.language }
                return a.name < b.name
            }
    }

    // —— 事件 ——

    private static var appActive: Bool {
        UIApplication.shared.applicationState == .active
    }

    private func turnEnded(_ e: TurnEndedEvent) {
        let engine = self.engine
        Task { [weak self] in
            guard let cue = await engine.notifyTurnEnded(e) else { return }
            // 后台时另发一条系统通知，同安卓 Notifier.postSystemNotification。
            // iOS 的 App 在后台放不出声音（没开 audio 后台模式），引擎说该响，就由通知带系统提示音
            if !Notifier.appActive { LocalAlerts.postTurnEnded(cue, e) }
            self?.enqueue(cue)
        }
    }

    private func attention(_ a: AttentionEvent) {
        let background = !Notifier.appActive
        let engine = self.engine
        Task { [weak self] in
            let cue = await engine.notifyAttention(a)
            // 后台提醒不看提示音设置（同安卓 TurnService.notifyAttention）：人不在跟前，问题就要让人看到。
            // 出不出声看引擎：它说该响（有 cue）就让通知带系统提示音，因为 App 在后台自己放不出来
            if background { LocalAlerts.postAttention(a, sound: cue != nil) }
            if let cue = cue { self?.enqueue(cue) }
        }
    }

    /// 第一次发消息（用户自己发的回合）时问通知权限。自主回合在后台开，不在那时弹窗。
    private func turnStarted(_ t: RunningTurn) {
        guard allowPermissionPrompt, !askedPermission, t.origin != .autonomy, Notifier.appActive else { return }
        askedPermission = true
        Task { [weak self] in
            let asked = await LocalAlerts.requestIfUndetermined()
            if asked { self?.onAuthorizationChange?() }
        }
    }

    // —— 播放 ——

    private func enqueue(_ cue: SoundCue) {
        let previous = tail
        tail = Task { [weak self] in
            await previous?.value
            await self?.play(cue)
        }
    }

    private func play(_ cue: SoundCue) async {
        activateSession()
        let volume = Float(min(cue.volume, 100)) / 100
        var spoken = false
        if let text = cue.speak, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            if cue.engine == .local {
                let l = await engine.notifySettings().tts.local
                spoken = await speakLocal(text, voice: l.voice, rate: l.rate, volume: Float(min(l.volume, 100)) / 100 * volume)
            } else if case let .success(data)? = await synthesize(text, limit: Self.synthLimitSec) {
                spoken = await playData(data, volume: volume)
            }
        }
        if !spoken {
            let chime = await engine.notifyChimeWav(cue.kind)
            _ = await playData(chime, volume: volume)
        }
    }

    private func runPreview(_ raw: String) async -> String? {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return "试听文字是空的" }
        let prefs = await engine.notifySettings()
        activateSession()
        if prefs.tts.engine == .local {
            let l = prefs.tts.local
            let ok = await speakLocal(text, voice: l.voice, rate: l.rate, volume: Float(min(l.volume, 100)) / 100)
            return ok ? nil : "系统语音没念出来（静音开关打开时不出声；也可能这种语言没装语音）"
        }
        switch await synthesize(text, limit: Self.previewLimitSec) {
        case nil:
            return "试听超时（\(Int(Self.previewLimitSec)) 秒内没合成完）"
        case let .failure(e)?:
            return describeError(e)
        case let .success(data)?:
            let ok = await playData(data, volume: Float(min(prefs.volume, 100)) / 100)
            return ok ? nil : "音频放不出来（格式不认得：iOS 放不了 OGG，格式请选 wav 或 mp3；或者静音开关打开了）"
        }
    }

    /// 在线合成，最多等 limit 秒。超时返回 nil（那次调用不取消，结果丢掉）。
    private func synthesize(_ text: String, limit: Double) async -> Result<Data, Error>? {
        let engine = self.engine
        return await firstOrTimeout(limit) { () -> Result<Data, Error>? in
            do {
                return .success(try await engine.notifySynthesize(text: text))
            } catch {
                return .failure(error)
            }
        }
    }

    /// 音频会话：.ambient（和别的 App 混音、跟随静音开关）。设置失败也照样试着放。
    private func activateSession() {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.ambient, mode: .default, options: [])
        try? session.setActive(true)
    }

    /// 放一段 WAV / MP3 / FLAC，放完才返回。放成了返回 true。
    private func playData(_ data: Data, volume: Float) async -> Bool {
        guard !data.isEmpty, let p = try? AVAudioPlayer(data: data) else { return false }
        p.volume = max(0, min(1, volume))
        let waiter = PlaybackWaiter()
        p.delegate = waiter
        player = p
        let limit = min(Self.playLimitSec, max(3, p.duration + 3))
        let ok = await waiter.wait(seconds: limit) {
            p.prepareToPlay()
            return p.play()
        }
        if p.isPlaying { p.stop() }
        p.delegate = nil
        player = nil
        return ok
    }

    /// 系统语音念一句，念完才返回。rate：-10...10；volume：0...1。
    private func speakLocal(_ text: String, voice: String, rate: Int32, volume: Float) async -> Bool {
        let utterance = AVSpeechUtterance(string: text)
        utterance.voice = Self.voice(for: voice)
        utterance.rate = Self.speechRate(rate)
        utterance.volume = max(0, min(1, volume))
        let waiter = PlaybackWaiter()
        speech.delegate = waiter
        // 大约每字 0.4 秒，再加 5 秒余量，最多一分钟
        let limit = min(60, max(5, Double(text.count) * 0.4 + 5))
        // 灵境：本机朗读开始 / 结束告诉情绪导演（同安卓 Notifier 的 UtteranceProgressListener；在线合成的音频不算朗读）
        StageMood.setTtsSpeaking(true)
        let ok = await waiter.wait(seconds: limit) {
            speech.speak(utterance)
            return true
        }
        if !ok && speech.isSpeaking { speech.stopSpeaking(at: .immediate) }
        speech.delegate = nil
        StageMood.setTtsSpeaking(false)
        return ok
    }

    /// 设置里存的是语音的 identifier（旧值可能是名字）；找不到就用系统当前语言的默认语音。
    private static func voice(for id: String) -> AVSpeechSynthesisVoice? {
        if !id.isEmpty {
            if let v = AVSpeechSynthesisVoice(identifier: id) { return v }
            if let v = AVSpeechSynthesisVoice.speechVoices().first(where: { $0.name == id }) { return v }
        }
        return AVSpeechSynthesisVoice(language: AVSpeechSynthesisVoice.currentLanguageCode())
    }

    /// 电脑端 SAPI 的 -10...10：正数每档 +10%，负数每档 -5%（最慢 0.5 倍，最快 2 倍），同安卓。
    private static func speechRate(_ r: Int32) -> Float {
        let k = Float(max(-10, min(10, r)))
        let factor: Float = k >= 0 ? 1 + k / 10 : 1 + k / 20
        let v = AVSpeechUtteranceDefaultSpeechRate * factor
        return max(AVSpeechUtteranceMinimumSpeechRate, min(AVSpeechUtteranceMaximumSpeechRate, v))
    }
}

/// 等一个异步结果，最多等 seconds 秒；超时返回 nil（原来那个调用不取消，结果丢掉）。
/// 不用 TaskGroup：TaskGroup 要等所有子任务结束，而 Rust 那边的调用不一定理会取消。
private func firstOrTimeout<T>(_ seconds: Double, _ operation: @escaping () async -> T?) async -> T? {
    let gate = ResumeOnce<T?>()
    return await withCheckedContinuation { (c: CheckedContinuation<T?, Never>) in
        gate.arm(c)
        Task { gate.resume(await operation()) }
        Task {
            try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
            gate.resume(nil)
        }
    }
}

/// 只恢复一次的续体（谁先到算谁的，后到的忽略）。任何线程都能调。
private final class ResumeOnce<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Value, Never>? = nil

    func arm(_ c: CheckedContinuation<Value, Never>) {
        lock.lock()
        continuation = c
        lock.unlock()
    }

    func resume(_ value: Value) {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        c?.resume(returning: value)
    }
}

/// 等一段音频或一句语音放完：播放器 / 语音合成器的回调、超时，谁先到算谁的。每次播放新建一个，旧回调不会串到新的一次。
private final class PlaybackWaiter: NSObject, AVAudioPlayerDelegate, AVSpeechSynthesizerDelegate, @unchecked Sendable {
    private let gate = ResumeOnce<Bool>()

    /// 在主线程上开始播放（start 返回 false 表示没放起来），等结束或超时。
    @MainActor
    func wait(seconds: Double, start: () -> Bool) async -> Bool {
        let g = gate
        return await withCheckedContinuation { (c: CheckedContinuation<Bool, Never>) in
            g.arm(c)
            if !start() {
                g.resume(false)
                return
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
                g.resume(false)
            }
        }
    }

    func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        gate.resume(flag)
    }

    func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: Error?) {
        gate.resume(false)
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        gate.resume(true)
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        gate.resume(false)
    }
}
