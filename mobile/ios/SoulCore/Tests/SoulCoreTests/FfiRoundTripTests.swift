import Foundation
import XCTest
import SoulCore

/// FFI 往返测试，在 iOS 模拟器上逐项验证。对应安卓的 `FfiRoundTripTest`。
///
/// 每个用例用独立的临时数据根和独立的 Keychain service 开引擎，结束后删掉。
/// 全程不联网：流式回合用 `debugDemoTurn`，它在 Rust 的 tokio 任务里逐字推出固定文字。
final class FfiRoundTripTests: XCTestCase {

    /// 假 key，带 FAKE / EXAMPLE 字样。
    static let fakeKey = "fake-EXAMPLE-ios-keychain-key-0001"

    private var root: URL!
    private var cipher: KeychainCipher!
    private var events: EngineEventsHub!
    private var engine: SoulEngine?

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("soulcore-\(UUID().uuidString)", isDirectory: true)
        cipher = KeychainCipher(service: "dev.agentsoul.cipher.tests.\(UUID().uuidString)")
        events = EngineEventsHub()
        engine = try open()
    }

    override func tearDownWithError() throws {
        // Swift 没有 close()：最后一个引用释放时 Rust 侧的引擎跟着释放，单写锁也放掉
        engine = nil
        try? cipher.removeAllKeys()
        try? FileManager.default.removeItem(at: root)
    }

    private var paths: SoulPaths {
        SoulPaths(dataRoot: root.appendingPathComponent("data", isDirectory: true), cacheDir: root.appendingPathComponent("cache", isDirectory: true))
    }

    private func open(events: EngineEvents? = nil) throws -> SoulEngine {
        try paths.createDirectories()
        let config = SoulHost.engineConfig(paths: paths, appVersion: "ios-xctest", debugTools: true, locale: "zh-CN")
        let sink: EngineEvents
        if let events { sink = events } else { sink = self.events }
        return try SoulEngine.open(config: config, cipher: cipher, events: sink)
    }

    private func eng() throws -> SoulEngine {
        try XCTUnwrap(engine, "引擎没打开")
    }

    // MARK: - 基本往返

    func testSyncCallInfoAndInstallMarker() throws {
        let engine = try eng()
        XCTAssertTrue(try engine.debugPing().hasPrefix("pong"))
        let info = engine.info()
        XCTAssertEqual(info.ffiApiVersion, 18)
        XCTAssertEqual(info.uniffiVersion, "0.33.0")
        XCTAssertTrue(info.components.contains { $0.slot == "atomic-write" && $0.implementation.hasSuffix("atomic_write") }, "\(info.components)")
        XCTAssertTrue(info.components.contains { $0.slot == "tls" && $0.implementation.hasSuffix("tls_selftest") }, "\(info.components)")
        XCTAssertTrue(FileManager.default.fileExists(atPath: paths.dataRoot.appendingPathComponent("install.json").path), "install.json 应已写入")
    }

    func testSuspendCallRunsOnEngineRuntime() async throws {
        let s = try await eng().debugPingAsync(delayMs: 50)
        XCTAssertTrue(s.contains("soul-rt"), s)
    }

    func testTlsSelftestOnDevice() throws {
        let s = try eng().debugTlsSelftest()
        XCTAssertTrue(s.contains("provider=ring") && s.contains("random=ok") && s.contains("client=ok"), s)
    }

    func testErrorsMapToTypedSwiftErrors() throws {
        let engine = try eng()
        XCTAssertThrowsError(try engine.debugFail(code: "READONLY")) { e in
            guard case SoulError.ReadOnly(let code, _) = e else { return XCTFail("\(e)") }
            XCTAssertEqual(code, "SOUL_READONLY")
        }
        XCTAssertThrowsError(try engine.debugFail(code: "GATE")) { e in
            guard case SoulError.Gate(let code, _) = e else { return XCTFail("\(e)") }
            XCTAssertEqual(code, "MO_NOT_CURRENT_LEAD")
        }
        XCTAssertThrowsError(try engine.debugFail(code: "NETWORK_AFTER_SEND")) { e in
            guard case SoulError.Network(let phase, _) = e else { return XCTFail("\(e)") }
            XCTAssertEqual(phase, .afterSend)
        }
        XCTAssertThrowsError(try engine.debugFail(code: "HTTP_429")) { e in
            guard case SoulError.Http(let status, _) = e else { return XCTFail("\(e)") }
            XCTAssertEqual(status, 429)
        }
    }

    func testPanicBecomesErrorAndEngineSurvives() throws {
        let engine = try eng()
        XCTAssertThrowsError(try engine.debugPanic())
        XCTAssertTrue(try engine.debugPing().hasPrefix("pong"))
    }

    func testSecondOpenOnSameRootIsBusy() throws {
        XCTAssertThrowsError(try open(events: EngineEventsHub())) { e in
            guard case SoulError.Busy(let code, _) = e else { return XCTFail("\(e)") }
            XCTAssertEqual(code, "ENGINE_OPEN")
        }
    }

    // MARK: - Keychain 加密器

    /// 并发往返全部一致（加密器内部加锁串行）。
    func testKeychainRoundtripConcurrentThroughEngine() throws {
        let engine = try eng()
        let lock = NSLock()
        var results: [Bool] = []
        DispatchQueue.concurrentPerform(iterations: 8) { i in
            let ok = (try? engine.debugCipherRoundtrip(text: "fake-EXAMPLE-并发-\(i)-\(UUID().uuidString)")) ?? false
            lock.lock()
            results.append(ok)
            lock.unlock()
        }
        XCTAssertEqual(results.count, 8)
        XCTAssertTrue(results.allSatisfy { $0 }, "\(results)")
    }

    /// 用 Keychain 加密器存 API Key：数据根里没有明文；重开引擎还能解开；Keychain 里的密钥没了就要求重新输入。
    func testApiKeyIsSealedByKeychainAndSurvivesReopen() throws {
        var engine: SoulEngine? = try eng()
        try engine!.setApiKey(provider: "deepseek", apiKey: Self.fakeKey)
        XCTAssertEqual(provider(engine!, "deepseek-official")?.keyState, .stored)
        XCTAssertTrue(engine!.status().llm.ready)
        XCTAssertEqual(engine!.status().llm.keySource, "keystore")
        try assertNoPlaintext(Self.fakeKey, under: paths.dataRoot)

        // 重开：密钥还在 Keychain 里，照样解得开
        engine = nil
        self.engine = nil
        engine = try open()
        XCTAssertEqual(provider(engine!, "deepseek-official")?.keyState, .stored)
        XCTAssertTrue(engine!.status().llm.ready)

        // 密钥没了（相当于换机、恢复出厂）：重开后要求重新输入，而不是一直报错
        engine = nil
        try cipher.removeAllKeys()
        engine = try open()
        XCTAssertEqual(provider(engine!, "deepseek-official")?.keyState, .needsReentry)
        XCTAssertFalse(engine!.status().llm.ready)

        // 重新输入就恢复
        try engine!.setApiKey(provider: "deepseek-official", apiKey: Self.fakeKey)
        XCTAssertEqual(provider(engine!, "deepseek-official")?.keyState, .stored)
        self.engine = engine
    }

    private func provider(_ engine: SoulEngine, _ id: String) -> ProviderView? {
        engine.providers().first { $0.id == id }
    }

    private func assertNoPlaintext(_ secret: String, under dir: URL, file: StaticString = #filePath, line: UInt = #line) throws {
        let needle = Data(secret.utf8)
        let walker = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: [.isRegularFileKey])
        var scanned = 0
        while let url = walker?.nextObject() as? URL {
            guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true else { continue }
            let data = try Data(contentsOf: url)
            scanned += 1
            XCTAssertNil(data.range(of: needle), "明文出现在 \(url.lastPathComponent)", file: file, line: line)
        }
        XCTAssertGreaterThan(scanned, 0, "数据根里应该有文件", file: file, line: line)
    }

    // MARK: - 会话和账本

    func testCreateSessionAndLedgerWriteRead() throws {
        let engine = try eng()
        let session = try engine.createSession(title: "iOS 测试会话")
        XCTAssertTrue(session.sessionId.hasPrefix("s_"))
        XCTAssertEqual(session.actorUuid.count, 36)
        XCTAssertEqual(engine.listSessions(filter: SessionFilter(archived: false)).first?.sessionId, session.sessionId)
        XCTAssertTrue(engine.listSessions(filter: SessionFilter(archived: true)).isEmpty)

        let before = try engine.ledgerPage(query: LedgerQuery(afterRow: 0, limit: 500))
        let written = try engine.ledgerAppend(draft: LedgerDraft(
            entryType: "fact",
            text: "在 iOS 模拟器上写下的一条事实",
            ledgerRef: nil,
            feel: nil,
            actorUuid: session.sessionId,
            audience: nil,
            scene: nil
        ))
        XCTAssertEqual(written.actorSession, session.actorUuid, "按会话解析出它的写入者")
        XCTAssertEqual(written.entryType, "fact")
        XCTAssertFalse(written.imported)
        // 内核用 chrono 的 Local 记时间：在 iOS 上要和系统时区一致（不能悄悄退成 UTC）
        let offset = TimeZone.current.secondsFromGMT(for: Date())
        let expected = String(format: "%@%02d:%02d", offset >= 0 ? "+" : "-", abs(offset) / 3600, (abs(offset) % 3600) / 60)
        XCTAssertTrue(written.t.hasSuffix(expected), "账本时间 \(written.t) 应带本地时区 \(expected)")

        let after = try engine.ledgerPage(query: LedgerQuery(afterRow: 0, limit: 500))
        XCTAssertEqual(after.total, before.total + 1)
        let found = try XCTUnwrap(after.entries.first { $0.rowId == written.rowId })
        XCTAssertEqual(found.text, "在 iOS 模拟器上写下的一条事实")
        XCTAssertEqual(found.ledgerRef, nil)
    }

    // MARK: - 流式回合

    func testDemoTurnStreamsInOrderAndFinishesExactlyOnce() async throws {
        let stream = TurnStream()
        let handle = try eng().debugDemoTurn(observer: stream)
        let summary = try await stream.finished(timeout: 15)
        try await Task.sleep(nanoseconds: 300_000_000)

        let s = stream.snapshot
        XCTAssertEqual(summary.outcome, .completed)
        XCTAssertTrue(s.text.hasPrefix("你好，灵魂。") && s.text.hasSuffix("再归约进 Compose 的状态。"), s.text)
        XCTAssertGreaterThanOrEqual(s.chunks, 2, "应分多批推送")
        XCTAssertFalse(s.outOfOrder, "文本批次 seq 不连续")
        XCTAssertEqual(s.callbacksAfterFinish, 0, "onFinished 之后不应再有回调")
        XCTAssertTrue(handle.isFinished())

        // AsyncStream 一侧：文字拼起来和快照一致，最后一个事件是 finished
        var text = ""
        var last: TurnEvent?
        for await event in stream.events {
            if case .text(_, let chunk) = event { text += chunk.text }
            last = event
        }
        XCTAssertEqual(text, s.text)
        guard case .finished(_, let fin)? = last else { return XCTFail("最后一个事件应是 finished：\(String(describing: last))") }
        XCTAssertEqual(fin.outcome, .completed)
    }

    func testCancelIsIdempotent() async throws {
        let stream = TurnStream()
        let handle = try eng().debugDemoTurn(observer: stream)
        try await Task.sleep(nanoseconds: 120_000_000)
        handle.cancel()
        handle.cancel()
        let summary = try await stream.finished(timeout: 15)
        try await Task.sleep(nanoseconds: 300_000_000)
        handle.cancel()
        XCTAssertEqual(summary.outcome, .cancelled)
        XCTAssertEqual(stream.snapshot.callbacksAfterFinish, 0)
    }

    // MARK: - 便利入口

    func testSoulHostOpensWithKeychainCipher() throws {
        engine = nil
        let hostRoot = root.appendingPathComponent("host", isDirectory: true)
        let hostPaths = SoulPaths(dataRoot: hostRoot.appendingPathComponent("AgentSoul"), cacheDir: hostRoot.appendingPathComponent("Caches/AgentSoul"))
        let host = try SoulHost.open(paths: hostPaths, cipher: cipher, appVersion: "ios-xctest", debugTools: true)
        XCTAssertEqual(host.engine.info().ffiApiVersion, 18)
        XCTAssertEqual(host.config.androidApi, 0)
        XCTAssertFalse(host.config.deviceModel.isEmpty)
        XCTAssertTrue(try host.engine.debugCipherRoundtrip(text: "fake-EXAMPLE-host"))
        XCTAssertTrue(FileManager.default.fileExists(atPath: hostPaths.cacheDir.path))

        let standard = try SoulPaths.standard()
        XCTAssertEqual(standard.dataRoot.lastPathComponent, "AgentSoul")
        XCTAssertEqual(standard.cacheDir.lastPathComponent, "AgentSoul")
        XCTAssertNotEqual(standard.dataRoot, standard.cacheDir)
    }

    /// FFI 17：restart 先 shutdown 再用同一套配置打开；旧引擎的调用报 ENGINE_CLOSED，新引擎拿到单写锁、数据都在。
    func testSoulHostRestartReopensSameRoot() throws {
        engine = nil
        let hostRoot = root.appendingPathComponent("restart", isDirectory: true)
        let hostPaths = SoulPaths(dataRoot: hostRoot.appendingPathComponent("AgentSoul"), cacheDir: hostRoot.appendingPathComponent("Caches/AgentSoul"))
        let host = try SoulHost.open(paths: hostPaths, cipher: cipher, appVersion: "ios-xctest", debugTools: true)
        let sid = try host.engine.createSession(title: "重启前").sessionId
        let next = try host.restart()
        XCTAssertNil(next.engine.readOnlyState())
        XCTAssertTrue(next.engine.listSessions(filter: SessionFilter(archived: false)).contains { $0.sessionId == sid })
        XCTAssertThrowsError(try host.engine.createSession(title: nil)) { error in
            guard case SoulError.Busy(let code, _) = error else { return XCTFail("应当是 Busy：\(error)") }
            XCTAssertEqual(code, "ENGINE_CLOSED")
        }
        XCTAssertEqual(host.engine.shutdown(timeoutMs: 3000), ShutdownReport(cancelledTurns: 0, forced: false))
    }
}
