import XCTest
@testable import AgentSoul

/// 导入主题包的本地审核（U-14）。标准答案 soultheme-fixtures.json 和安卓 src/test/resources/soultheme/fixtures.json 是同一份：
/// 用电脑端 v4.2.4 theme-audit.mjs 跑 21 份仓库清单和 20 个自造坏样本，记着电脑端在手机子集里报的「拦下」和「提醒」代码。
final class SoulthemeAuditTests: XCTestCase {

    private struct Case {
        var name: String
        var text: String
        var blockers: Set<String>
        var advisories: Set<String>
    }

    private func fixtures() throws -> [Case] {
        let url = try XCTUnwrap(Bundle(for: SoulthemeAuditTests.self).url(forResource: "soultheme-fixtures", withExtension: "json"))
        let raw = String(decoding: try Data(contentsOf: url), as: UTF8.self)
        let list = try XCTUnwrap(try StrictJson.parse(raw) as? [Any?])
        return list.compactMap { item in
            guard let m = item as? [String: Any?], let name = m["name"] as? String, let text = m["text"] as? String,
                  let b = m["blockers"] as? [Any?], let a = m["advisories"] as? [Any?] else { return nil }
            return Case(name: name, text: text, blockers: Set(b.compactMap { $0 as? String }), advisories: Set(a.compactMap { $0 as? String }))
        }
    }

    func testMatchesDesktopAuditOnFixtures() throws {
        let cases = try fixtures()
        XCTAssertGreaterThanOrEqual(cases.count, 40)
        let bad = cases.compactMap { c -> String? in
            let r = SoulthemeAudit.audit(c.text, builtinIds: [])
            let b = Set(r.blockers.map(\.code)), a = Set(r.advisories.map(\.code))
            return b == c.blockers && a == c.advisories ? nil : "\(c.name)：拦下 \(b.sorted())（应为 \(c.blockers.sorted())），提醒 \(a.sorted())（应为 \(c.advisories.sorted())）"
        }
        XCTAssertTrue(bad.isEmpty, bad.joined(separator: "\n"))
    }

    func testFlagshipIdsAreRejectedOnMobile() throws {
        let abyssal = try XCTUnwrap(try fixtures().first { $0.name == "abyssal-biolume" })
        let r = SoulthemeAudit.audit(abyssal.text, builtinIds: ["abyssal-biolume"])
        XCTAssertEqual(r.blockers.map(\.code), ["R2_BUILTIN_ID_COLLISION"])
        XCTAssertNil(r.theme)
    }

    func testPassingThemeIsMapped() throws {
        let light = try XCTUnwrap(try fixtures().first { $0.name == "light-ok" })
        let r = SoulthemeAudit.audit(light.text, builtinIds: [])
        XCTAssertTrue(r.ok)
        let t = try XCTUnwrap(r.theme)
        XCTAssertEqual(t.id, "paper-light")
        XCTAssertTrue(t.isLight)
        XCTAssertEqual(t.colors[ThemeSlots.canvas], 0xFFF4_F1EA)
        XCTAssertEqual(t.colors[ThemeSlots.glass], 0xCCFF_FFFF)
        XCTAssertTrue(r.ignored.contains { $0.contains("渐变") })
    }

    /// U-39：colorScheme 写错拦下、大小写照认、没写按画布亮度推断。
    func testColorSchemeInvalidIsRejectedButMissingIsInferred() throws {
        let src = try XCTUnwrap(try fixtures().first { $0.name == "light-ok" }).text
        let auto = src.replacingOccurrences(of: "\"colorScheme\": \"light\"", with: "\"colorScheme\": \"auto\"")
        XCTAssertEqual(SoulthemeAudit.audit(auto, builtinIds: []).blockers.map(\.code), ["MOBILE_COLOR_SCHEME_INVALID"])
        let upper = src.replacingOccurrences(of: "\"colorScheme\": \"light\"", with: "\"colorScheme\": \" Light \"")
        XCTAssertEqual(SoulthemeAudit.audit(upper, builtinIds: []).theme?.isLight, true)
        let missing = src.replacingOccurrences(of: "\"colorScheme\": \"light\",", with: "")
        XCTAssertFalse(missing.contains("colorScheme"))
        let r = SoulthemeAudit.audit(missing, builtinIds: [])
        XCTAssertTrue(r.ok, "\(r.blockers)")
        XCTAssertEqual(r.theme?.isLight, true)
        let dark = try XCTUnwrap(try fixtures().first { $0.name == "abyssal-biolume" }).text
        let darkMissing = dark.replacingOccurrences(of: #""colorScheme":\s*"dark",?"#, with: "", options: .regularExpression)
        XCTAssertEqual(SoulthemeAudit.audit(darkMissing, builtinIds: []).theme?.isLight, false)
    }

    /// U-38：v1.2 的 shell_profile 照收，列为已忽略。
    func testShellProfileIsAcceptedAndListedAsIgnored() throws {
        let src = try XCTUnwrap(try fixtures().first { $0.name == "light-ok" }).text
        guard let brace = src.firstIndex(of: "{") else { return XCTFail("清单不是对象") }
        var v12 = src
        v12.replaceSubrange(brace...brace, with: "{\"shell_profile\": \"tide-arc\", ")
        let r = SoulthemeAudit.audit(v12, builtinIds: [])
        XCTAssertTrue(r.ok, "\(r.blockers)")
        XCTAssertTrue(r.ignored.contains { $0.contains("shell_profile") }, "\(r.ignored)")
    }

    func testBuiltInSamplePassesAndRoundTrips() throws {
        let r = SoulthemeAudit.audit(sampleSoultheme, builtinIds: ["abyssal-biolume"])
        XCTAssertTrue(r.ok, "\(r.blockers)")
        XCTAssertTrue(r.isPackage)
        let t = try XCTUnwrap(r.theme)
        XCTAssertEqual(t.id, "sample-paper")
        let back = try JSONDecoder().decode(CommunityTheme.self, from: JSONEncoder().encode(t))
        XCTAssertEqual(back, t)
        XCTAssertEqual(CommunityThemeStore.palette(t).id, "community:sample-paper")
    }

    func testStrictJsonAndColors() throws {
        XCTAssertThrowsError(try StrictJson.parse(#"{"a":1,"a":2}"#))
        XCTAssertThrowsError(try StrictJson.parse("[1,]"))
        XCTAssertEqual(try StrictJson.parse("\"\\u4e2d\\n\"") as? String, "中\n")
        XCTAssertEqual(SoulthemeAudit.parseColor("#123"), SoulthemeAudit.Rgba(r: 17, g: 34, b: 51, a: 1))
        XCTAssertEqual(SoulthemeAudit.parseColor("rgba(1, 2, 3, 0.5)"), SoulthemeAudit.Rgba(r: 1, g: 2, b: 3, a: 0.5))
        XCTAssertNil(SoulthemeAudit.parseColor("hsl(0, 0%, 0%)"))
        let w = try XCTUnwrap(SoulthemeAudit.parseColor("#FFFFFF")), k = try XCTUnwrap(SoulthemeAudit.parseColor("#000"))
        XCTAssertEqual(SoulthemeAudit.contrastRatio(w, k), 21, accuracy: 1e-9)
    }
}
