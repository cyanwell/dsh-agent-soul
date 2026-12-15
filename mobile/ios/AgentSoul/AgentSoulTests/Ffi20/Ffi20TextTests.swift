import XCTest
@testable import AgentSoul

/// FFI 20 界面的文字规则（和安卓 FocusTextTest、CompileManifestsTest、RemoteSyncIntervalTest、EchoExplainTextTest.contentClass 同一组用例）。
final class Ffi20TextTests: XCTestCase {

    func testFocusLabels() {
        XCTAssertEqual("自动", Ffi20Text.focusSource("auto"))
        XCTAssertEqual("手写", Ffi20Text.focusSource("manual"))
        XCTAssertEqual("硬约束", Ffi20Text.focusSource("hard_constraint"))
        XCTAssertEqual("意外发现", Ffi20Text.focusSource("high_surprise"))
        XCTAssertEqual("进行中", Ffi20Text.focusStep("running"))
        XCTAssertEqual("便签最多 8 条：先删掉一条", Ffi20Text.focusError(EngineError(message: "x", code: "FOCUS_PIN_LIMIT")))
    }

    func testSyncInterval() {
        XCTAssertEqual(0, Ffi20Text.parseSyncSecs("0"))
        XCTAssertEqual(3600, Ffi20Text.parseSyncSecs(" 3600 "))
        XCTAssertNil(Ffi20Text.parseSyncSecs("9"))
        XCTAssertNil(Ffi20Text.parseSyncSecs("3601"))
        XCTAssertEqual("每 30 秒", Ffi20Text.syncLabel(30))
        XCTAssertEqual("每 5 分钟", Ffi20Text.syncLabel(300))
        XCTAssertEqual("每 90 秒", Ffi20Text.syncLabel(90))
    }

    func testCompileFractions() {
        XCTAssertEqual([0.05, 0, 0.1, 0.15, 0.2], Ffi20Text.fractions([100, 0, 200, 300, 400], budget: 2000))
        XCTAssertEqual(1, Ffi20Text.fractions([1000, 0, 0, 1000, 0], budget: 1000).reduce(0, +), accuracy: 1e-9)
        XCTAssertTrue(Ffi20Text.fractions([0, 0, 0, 0, 0], budget: 0).isEmpty)
    }

    func testContentClass() {
        XCTAssertNil(EchoExplainText.contentClassLabel("dialogue"))
        XCTAssertEqual("系统注入", EchoExplainText.contentClassLabel("injection"))
        XCTAssertEqual("转录", EchoExplainText.contentClassLabel("secondhand_transcript"))
    }
}
