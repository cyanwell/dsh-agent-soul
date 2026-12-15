import XCTest
@testable import AgentSoul

/// 检查点时间轴（U-24）和检索白盒归因（U-20）的文字规则。和安卓 TimelineTextTest、EchoExplainTextTest 同一组用例。
final class TimelineTextTests: XCTestCase {

    func testKindsAndReasons() {
        XCTAssertEqual("书签", TimelineText.kindLabel("bookmark"))
        XCTAssertEqual("保护点", TimelineText.kindLabel("safety"))
        XCTAssertEqual("换气", TimelineText.kindLabel("compaction"))
        XCTAssertEqual("会话开头", TimelineText.kindLabel("base"))
        XCTAssertEqual("future", TimelineText.kindLabel("future"))
        XCTAssertEqual("回溯前自动保护", TimelineText.reasonLabel("pre-rewind-safety"))
        XCTAssertEqual("书签", TimelineText.title(kind: "bookmark", label: "  "))
        XCTAssertEqual("定稿前", TimelineText.title(kind: "bookmark", label: "定稿前"))
    }

    func testNumbers() {
        XCTAssertEqual("999", TimelineText.compactNum(999))
        XCTAssertEqual("45.7K", TimelineText.compactNum(45_678))
        XCTAssertEqual("1.23M", TimelineText.compactNum(1_234_567))
        XCTAssertEqual("+12", TimelineText.signed(12))
        XCTAssertEqual("\u{2212}1.5K", TimelineText.signed(-1_500))
        XCTAssertEqual("0", TimelineText.signed(0))
        XCTAssertEqual("12 帧 · 约 3.4K token", TimelineText.statLine(frames: 12, tokens: 3_400))
    }

    func testKindsLine() {
        XCTAssertEqual("回复 3 · 用户 3 · 工具结果 1", TimelineText.kindsLine(["user": 3, "assistant": 3, "tool_result": 1, "event": 0]))
        XCTAssertEqual("无", TimelineText.kindsLine([:]))
    }

    func testRewindTexts() {
        XCTAssertEqual("回溯到「定稿前」（跳过 8 帧）", TimelineText.rewindDivider(label: "定稿前", hiddenFrames: 8))
        XCTAssertEqual("回溯到「检查点」（跳过 2 帧）", TimelineText.rewindDivider(label: "", hiddenFrames: 2))
        let c = TimelineText.rewindConfirm(title: "定稿前", hiddenFrames: 8, hiddenTokens: 2_000)
        XCTAssertTrue(c.contains("8 帧") && c.contains("2.0K") && c.contains("撤销"))
        XCTAssertTrue(TimelineText.isStale(EngineError(message: "x", code: "REWIND_STALE")))
        XCTAssertFalse(TimelineText.isStale(EngineError(message: "x", code: "TURN_ACTIVE")))
    }

    func testEchoExplain() {
        XCTAssertEqual("整串命中", EchoExplainText.matchLine(kind: "phrase", matched: 1, total: 1))
        XCTAssertEqual("按词命中：2 / 3 个词", EchoExplainText.matchLine(kind: "terms", matched: 2, total: 3))
        XCTAssertEqual("词面 0.67 = 0.67", EchoExplainText.formula(lexical: 0.6667, temporal: 0, total: 0.6667))
        XCTAssertEqual("词面 0.67 + 时间 0.10 = 0.77", EchoExplainText.formula(lexical: 0.6667, temporal: 0.1, total: 0.7667))
        XCTAssertEqual(1, EchoExplainText.missed(matched: 2, total: 3))
        XCTAssertEqual(0, EchoExplainText.missed(matched: 3, total: 2))
        XCTAssertNil(EchoExplainText.temporalReason(nil))
        XCTAssertEqual("在查询的时间范围内，加分", EchoExplainText.temporalReason("in_window"))
        XCTAssertEqual("词面（n-gram） + 时间加分", EchoExplainText.channels(["ngram", "temporal"]))
        XCTAssertEqual("词面（n-gram）", EchoExplainText.channels([]))
        XCTAssertNil(EchoExplainText.verdictLabel(nil))
        XCTAssertEqual("结果存疑，建议换个说法再查", EchoExplainText.verdictLabel("ambiguous"))
    }

    func testTemporalWindow() {
        let utc = TimeZone(identifier: "UTC")!
        XCTAssertNil(EchoExplainText.temporalWindow(startMs: nil, endMs: nil, phrases: ["上周"], timeZone: utc))
        XCTAssertEqual(
            "时间窗：12-01 00:00 ～ 12-08 00:00（上周）",
            EchoExplainText.temporalWindow(startMs: 1_796_083_200_000, endMs: 1_796_688_000_000, phrases: ["上周"], timeZone: utc)
        )
        XCTAssertEqual("时间窗：不限 ～ 12-08 00:00", EchoExplainText.temporalWindow(startMs: nil, endMs: 1_796_688_000_000, phrases: [], timeZone: utc))
    }
}
