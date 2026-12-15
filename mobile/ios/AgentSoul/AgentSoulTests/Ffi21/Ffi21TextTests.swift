import XCTest
@testable import AgentSoul

/// FFI 21 界面的规则（和安卓 HygieneTextTest、EmotionTintTest 同一组用例）。
final class Ffi21TextTests: XCTestCase {

    func testHygiene() {
        XCTAssertEqual("系统注入", Ffi21Text.hygieneKind("injection"))
        XCTAssertEqual("重复的旧记录", Ffi21Text.hygieneKind("duplicate_ledger"))
        XCTAssertEqual("手动隔离", Ffi21Text.hygieneKind("manual"))
        XCTAssertNil(Ffi21Text.purifyMismatch(expected: 5, added: 5))
        XCTAssertTrue(Ffi21Text.purifyMismatch(expected: 5, added: 3)?.contains("实际隔离了 3 条") == true)
        XCTAssertTrue(Ffi21Text.purifyMismatch(expected: 3, added: 5)?.contains("又多了") == true)
    }

    func testEmotionBase() {
        let zero = AffectiveModulation(gazeX: 0, gazeY: 0)
        XCTAssertEqual(EmotionBase.apply(zero, nil), zero)
        let happy = EmotionBase.apply(zero, EmotionTint(valence: 1, arousal: 0, dominant: "happy"))
        XCTAssertEqual(happy.smile, 0.15, accuracy: 1e-9)
        XCTAssertEqual(happy.blush, 0.10, accuracy: 1e-9)
        XCTAssertEqual(EmotionBase.idleAmplitude(EmotionTint(valence: 0, arousal: 1, dominant: "shock")), 1.15, accuracy: 1e-9)
        XCTAssertTrue(EmotionBase.sleepyEyes(EmotionTint(valence: 0, arousal: 0, dominant: "sleepy")))
    }
}