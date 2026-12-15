import XCTest
@testable import AgentSoul

/*
 * 灵境逻辑层测试共用的小工具。
 *
 * 安卓测试用 f32，凡是 delta 0（逐位相同）的断言，这边都换成同一个容差 stageExactTol（Double）。
 * 其余带容差的断言（1e-3、1e-4、1e-5、1e-6、0.01……）照抄安卓的容差。
 */

/// 安卓 delta 0 的断言统一用的容差。
let stageExactTol = 1e-6

/// 两个 AffectiveModulation 逐项比（安卓是 data class 的 equals，这里按 stageExactTol 比）。
func assertModulation(
    _ expected: AffectiveModulation,
    _ actual: AffectiveModulation,
    _ message: String = "",
    file: StaticString = #filePath,
    line: UInt = #line
) {
    XCTAssertEqual(expected.gazeX, actual.gazeX, accuracy: stageExactTol, "gazeX \(message)", file: file, line: line)
    XCTAssertEqual(expected.gazeY, actual.gazeY, accuracy: stageExactTol, "gazeY \(message)", file: file, line: line)
    XCTAssertEqual(expected.nod, actual.nod, accuracy: stageExactTol, "nod \(message)", file: file, line: line)
    XCTAssertEqual(expected.blush, actual.blush, accuracy: stageExactTol, "blush \(message)", file: file, line: line)
    XCTAssertEqual(expected.smile, actual.smile, accuracy: stageExactTol, "smile \(message)", file: file, line: line)
}
