import Foundation
import XCTest
import SoulCore

/// 平台层单测：不开引擎，直接测 KeychainCipher、TurnStream、EngineEventsHub 本身。
final class PlatformTests: XCTestCase {

    // MARK: - KeychainCipher

    private func freshCipher() -> KeychainCipher {
        KeychainCipher(service: "dev.agentsoul.cipher.tests.\(UUID().uuidString)")
    }

    func testKeychainCipherRoundTripAndFormat() throws {
        let cipher = freshCipher()
        defer { try? cipher.removeAllKeys() }
        let plain = Data("fake-EXAMPLE-明文-0001".utf8)
        let sealed = try cipher.encrypt(alias: "a", plaintext: plain)
        XCTAssertEqual(sealed.first, 0x01, "格式版本")
        XCTAssertEqual(sealed.count, 1 + 12 + plain.count + 16, "版本 + nonce + 密文 + 标签")
        XCTAssertNil(sealed.range(of: plain), "密文里不能有明文")
        XCTAssertEqual(try cipher.decrypt(alias: "a", ciphertext: sealed), plain)

        // 同样的明文两次加密结果不同（随机 nonce）
        XCTAssertNotEqual(try cipher.encrypt(alias: "a", plaintext: plain), sealed)
        // 空明文也能往返
        XCTAssertEqual(try cipher.decrypt(alias: "a", ciphertext: cipher.encrypt(alias: "a", plaintext: Data())), Data())
    }

    func testKeychainCipherErrors() throws {
        let cipher = freshCipher()
        defer { try? cipher.removeAllKeys() }
        let sealed = try cipher.encrypt(alias: "a", plaintext: Data("fake-EXAMPLE".utf8))

        // 改一个字节：认证失败
        var tampered = sealed
        tampered[tampered.count - 1] ^= 0xFF
        XCTAssertThrowsError(try cipher.decrypt(alias: "a", ciphertext: tampered)) { e in
            guard case CipherError.Failed = e else { return XCTFail("\(e)") }
        }
        // 格式不对
        XCTAssertThrowsError(try cipher.decrypt(alias: "a", ciphertext: Data([0x02]) + sealed.dropFirst())) { e in
            guard case CipherError.Failed = e else { return XCTFail("\(e)") }
        }
        XCTAssertThrowsError(try cipher.decrypt(alias: "a", ciphertext: Data([0x01, 0x00]))) { e in
            guard case CipherError.Failed = e else { return XCTFail("\(e)") }
        }
        // 别的别名是另一把钥匙：解不开
        _ = try cipher.encrypt(alias: "b", plaintext: Data("x".utf8))
        XCTAssertThrowsError(try cipher.decrypt(alias: "b", ciphertext: sealed)) { e in
            guard case CipherError.Failed = e else { return XCTFail("\(e)") }
        }
        // 密钥被删（换机、恢复出厂）：KeyUnavailable，引擎据此提示重新输入
        try cipher.removeKey(alias: "a")
        XCTAssertThrowsError(try cipher.decrypt(alias: "a", ciphertext: sealed)) { e in
            guard case CipherError.KeyUnavailable = e else { return XCTFail("\(e)") }
        }
        // 删不存在的别名不算错
        XCTAssertNoThrow(try cipher.removeKey(alias: "never-existed"))
    }

    func testKeychainCipherServicesAreIsolated() throws {
        let a = freshCipher()
        let b = freshCipher()
        defer {
            try? a.removeAllKeys()
            try? b.removeAllKeys()
        }
        let sealed = try a.encrypt(alias: "same", plaintext: Data("fake-EXAMPLE".utf8))
        XCTAssertThrowsError(try b.decrypt(alias: "same", ciphertext: sealed)) { e in
            guard case CipherError.KeyUnavailable = e else { return XCTFail("\(e)") }
        }
    }

    // MARK: - TurnStream（直接喂回调，不开引擎）

    private func summary(_ outcome: TurnOutcome) -> TurnSummary {
        TurnSummary(
            turnId: "t1",
            outcome: outcome,
            steps: 1,
            usage: UsageView(promptTokens: 0, completionTokens: 0, cachedTokens: 0, reasoningTokens: 0, calls: 0),
            error: nil,
            lastPtr: nil
        )
    }

    func testTurnStreamReducesAndFinishesOnce() async throws {
        var updates = 0
        let lock = NSLock()
        let stream = TurnStream { _ in
            lock.lock()
            updates += 1
            lock.unlock()
        }
        try stream.onState(turnId: "t1", state: .streaming(step: 1))
        try stream.onText(turnId: "t1", chunk: TextChunk(seq: 0, text: "你好"))
        try stream.onText(turnId: "t1", chunk: TextChunk(seq: 1, text: "，世界"))
        try stream.onReasoning(turnId: "t1", chunk: TextChunk(seq: 0, text: "想一想"))
        try stream.onFinished(turnId: "t1", summary: summary(.completed))
        // 合同之外的迟到回调：只计数，不转发
        try stream.onText(turnId: "t1", chunk: TextChunk(seq: 2, text: "迟到"))

        let s = stream.snapshot
        XCTAssertEqual(s.text, "你好，世界")
        XCTAssertEqual(s.reasoning, "想一想")
        XCTAssertEqual(s.chunks, 2)
        XCTAssertFalse(s.outOfOrder)
        XCTAssertEqual(s.finished?.outcome, .completed)
        XCTAssertEqual(s.callbacksAfterFinish, 1)
        lock.lock()
        XCTAssertEqual(updates, 5)
        lock.unlock()

        // 已经结束：立即返回
        let done = try await stream.finished(timeout: 1)
        XCTAssertEqual(done.outcome, .completed)

        var kinds: [String] = []
        for await e in stream.events {
            switch e {
            case .state: kinds.append("state")
            case .text: kinds.append("text")
            case .reasoning: kinds.append("reasoning")
            case .finished: kinds.append("finished")
            default: kinds.append("other")
            }
        }
        XCTAssertEqual(kinds, ["state", "text", "text", "reasoning", "finished"])
    }

    func testTurnStreamDetectsGapAndTimesOut() async throws {
        let stream = TurnStream()
        try stream.onText(turnId: "t1", chunk: TextChunk(seq: 0, text: "a"))
        try stream.onText(turnId: "t1", chunk: TextChunk(seq: 2, text: "c"))
        XCTAssertTrue(stream.snapshot.outOfOrder)
        do {
            _ = try await stream.finished(timeout: 0.2)
            XCTFail("没结束的回合应该超时")
        } catch let e as TurnStreamError {
            XCTAssertEqual(e, .timeout)
        }
        // 超时之后回合再结束，新的等待者照样拿得到结果
        try stream.onFinished(turnId: "t1", summary: summary(.failed))
        let done = try await stream.finished(timeout: 1)
        XCTAssertEqual(done.outcome, .failed)
    }

    func testTurnStreamWaiterResumesWhenFinishedLater() async throws {
        let stream = TurnStream()
        async let waited = stream.finished(timeout: 5)
        try await Task.sleep(nanoseconds: 50_000_000)
        try stream.onFinished(turnId: "t1", summary: summary(.cancelled))
        let done = try await waited
        XCTAssertEqual(done.outcome, .cancelled)
    }

    // MARK: - EngineEventsHub

    func testEngineEventsHubBroadcastsAndTracksState() async throws {
        let hub = EngineEventsHub()
        let started = expectation(description: "hook")
        hub.hooks = EngineEventHooks(turnStarted: { _ in started.fulfill() })
        let a = hub.subscribe()
        let b = hub.subscribe()

        let brief = TurnBrief(turnId: "t1", sessionId: "s_0000000000000001", origin: .user, startedAt: "2026-12-10T10:00:00+08:00")
        try hub.onTurnStarted(brief: brief)
        XCTAssertEqual(hub.activeTurns, ["t1"])
        try hub.onInboxChanged(unread: 3)
        try hub.onTurnFinished(turnId: "t1", outcome: .completed)
        XCTAssertTrue(hub.activeTurns.isEmpty)
        await fulfillment(of: [started], timeout: 1)

        for stream in [a, b] {
            var it = stream.makeAsyncIterator()
            guard case .turnStarted(let got)? = await it.next() else { return XCTFail("第一个应是 turnStarted") }
            XCTAssertEqual(got.turnId, "t1")
            guard case .inboxChanged(let unread)? = await it.next() else { return XCTFail("第二个应是 inboxChanged") }
            XCTAssertEqual(unread, 3)
            guard case .turnFinished(let id, let outcome)? = await it.next() else { return XCTFail("第三个应是 turnFinished") }
            XCTAssertEqual(id, "t1")
            XCTAssertEqual(outcome, .completed)
        }
    }

    func testEngineEventsHubDropsOldestWhenSubscriberLags() async throws {
        let hub = EngineEventsHub()
        let stream = hub.subscribe(bufferingNewest: 2)
        for n in 1...5 { try hub.onInboxChanged(unread: UInt32(n)) }
        var it = stream.makeAsyncIterator()
        guard case .inboxChanged(let first)? = await it.next() else { return XCTFail() }
        guard case .inboxChanged(let second)? = await it.next() else { return XCTFail() }
        XCTAssertEqual([first, second], [4, 5], "只留最新的")
    }
}
