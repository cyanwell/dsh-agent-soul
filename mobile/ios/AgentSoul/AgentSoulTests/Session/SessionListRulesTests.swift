import XCTest
@testable import AgentSoul

/// 会话列表折叠和相对时间（U-07）。和安卓 SessionListRulesTest 同一组用例。
final class SessionListRulesTests: XCTestCase {

    func testFoldsAfterTen() {
        XCTAssertEqual(10, SessionListRules.visibleCount(total: 15, showAll: false, searching: false))
        XCTAssertEqual(15, SessionListRules.visibleCount(total: 15, showAll: true, searching: false))
        XCTAssertEqual(15, SessionListRules.visibleCount(total: 15, showAll: false, searching: true))
        XCTAssertEqual(7, SessionListRules.visibleCount(total: 7, showAll: false, searching: false))
    }

    func testFoldToggleOnlyWhenOverLimitAndNotSearching() {
        XCTAssertFalse(SessionListRules.hasFoldToggle(total: 10, searching: false))
        XCTAssertTrue(SessionListRules.hasFoldToggle(total: 11, searching: false))
        XCTAssertFalse(SessionListRules.hasFoldToggle(total: 11, searching: true))
        XCTAssertEqual("展开更多（5）", SessionListRules.foldLabel(total: 15, showAll: false))
        XCTAssertEqual("收起", SessionListRules.foldLabel(total: 15, showAll: true))
    }

    func testRelativeTime() {
        let now: UInt64 = 1_800_000_000_000
        XCTAssertEqual("", SessionListRules.relativeTime(0, nowMs: now))
        XCTAssertEqual("刚刚", SessionListRules.relativeTime(now - 59_000, nowMs: now))
        XCTAssertEqual("刚刚", SessionListRules.relativeTime(now + 5_000, nowMs: now))
        XCTAssertEqual("5m", SessionListRules.relativeTime(now - 5 * 60_000, nowMs: now))
        XCTAssertEqual("7h", SessionListRules.relativeTime(now - 7 * 3_600_000, nowMs: now))
        XCTAssertEqual("2d", SessionListRules.relativeTime(now - 2 * 86_400_000, nowMs: now))
        XCTAssertEqual("3mo", SessionListRules.relativeTime(now - 95 * 86_400_000, nowMs: now))
        XCTAssertEqual("1y", SessionListRules.relativeTime(now - 400 * 86_400_000, nowMs: now))
    }
}
