import XCTest
@testable import AgentSoul

/// 安卓 StageTapsTest 逐条移植：坐标换算、热点命中、连击、冷却、台词挑选、立绘随主题、轻语停留时长。
/// 不碰 StageMood（全局）。
final class StageTapsTests: XCTestCase {

    /// 用单图默认热点、非鲸歌台词的主题。
    private let others = SoulThemeId.prism

    // ———— 坐标换算（等比缩放 + 水平居中 + 贴底） ————

    func testTallViewLeavesRoomAboveThePortrait() throws {
        // 400×600 的画布放 768×1024 的立绘：宽撑满，缩放 0.5208，立绘高 533.3，上面空 66.7
        let fit = 400.0 / 768.0
        let top = 600 - 1024 * fit
        let uv = try XCTUnwrap(StageTaps.toPortraitUv(x: 200, y: top + 1024 * fit * 0.1, viewW: 400, viewH: 600, imgW: 768, imgH: 1024))
        XCTAssertEqual(0.5, uv.x, accuracy: 1e-4)
        XCTAssertEqual(0.1, uv.y, accuracy: 1e-4)
        // 立绘上方的空白不算
        XCTAssertNil(StageTaps.toPortraitUv(x: 200, y: 30, viewW: 400, viewH: 600, imgW: 768, imgH: 1024))
    }

    func testWideViewCentersThePortrait() throws {
        // 1000×500 放 768×1024：高撑满，缩放 0.4883，立绘宽 375，左边空 312.5
        let uv = try XCTUnwrap(StageTaps.toPortraitUv(x: 312.5 + 375 * 0.25, y: 250, viewW: 1000, viewH: 500, imgW: 768, imgH: 1024))
        XCTAssertEqual(0.25, uv.x, accuracy: 1e-4)
        XCTAssertEqual(0.5, uv.y, accuracy: 1e-4)
        XCTAssertNil(StageTaps.toPortraitUv(x: 100, y: 250, viewW: 1000, viewH: 500, imgW: 768, imgH: 1024))
        XCTAssertNil(StageTaps.toPortraitUv(x: 900, y: 250, viewW: 1000, viewH: 500, imgW: 768, imgH: 1024))
        XCTAssertNil(StageTaps.toPortraitUv(x: 500, y: 250, viewW: 0, viewH: 500, imgW: 768, imgH: 1024))
    }

    func testTapThroughTheFitRectHitsTheHead() throws {
        // 手机上的整条路：画布坐标 → 立绘坐标 → 热点
        let viewW = 380.0
        let viewH = 505.0
        let f = StageMesh.fit(viewW: viewW, viewH: viewH, imgW: 583, imgH: 1280)
        let head = StageTaps.headCenter(theme: .starcat)
        let x = f.left + head.x * f.width
        let y = f.top + head.y * f.height
        let uv = try XCTUnwrap(StageTaps.toPortraitUv(x: x, y: y, viewW: viewW, viewH: viewH, imgW: 583, imgH: 1280))
        let r = try XCTUnwrap(StageTapState().tap(nx: uv.x, ny: uv.y, theme: .starcat))
        XCTAssertEqual("head_pat", r.regionId)
    }

    // ———— 热点表 ————

    func testDefaultPortraitRegionsAreTheDesktopOnes() {
        func hit(_ x: Double, _ y: Double) -> String? { StageTaps.hitRegion(regions: StageTaps.defaultPortrait, nx: x, ny: y)?.id }
        XCTAssertEqual("head_pat", hit(0.47, 0.13))
        XCTAssertEqual("hairpin_butterfly", hit(0.78, 0.15))
        XCTAssertEqual("cheek_poke", hit(0.5, 0.3))
        XCTAssertEqual("shoulder_tap", hit(0.5, 0.5))
        // 边界照电脑端：两端都算；按表顺序取第一块（0.68 同时在头和发饰里，算头；y = 0.36 同时在脸和肩里，算脸）
        XCTAssertEqual("head_pat", hit(0.68, 0.1))
        XCTAssertEqual("cheek_poke", hit(0.32, 0.36))
        XCTAssertNil(hit(0.5, 0.85))
        XCTAssertNil(hit(.nan, 0.5))
        XCTAssertEqual(["head_pat", "hairpin_butterfly", "cheek_poke", "shoulder_tap"], StageTaps.defaultPortrait.map { $0.id })
        XCTAssertEqual("shy_fidget", StageTaps.defaultPortrait[0].motionId)
    }

    func testStarcatRectsAreCroppedFromTheRigCanvas() {
        let head = StageTaps.starcatOnPortrait[0]
        XCTAssertEqual((0.3 * 896 - 156) / 583, head.x0, accuracy: 1e-5)
        XCTAssertEqual((0.7 * 896 - 156) / 583, head.x1, accuracy: 1e-5)
        XCTAssertEqual(0.03, head.y0, accuracy: 1e-5)
        // 尾巴那块右边超出手机立绘，夹到 1
        XCTAssertEqual(1, StageTaps.starcatOnPortrait[3].x1, accuracy: stageExactTol)
        // 台词、动作照抄
        XCTAssertEqual(StageTaps.starcatRig.map { $0.whispers }, StageTaps.starcatOnPortrait.map { $0.whispers })
        XCTAssertEqual(StageTaps.starcatRig.map { $0.motionId }, StageTaps.starcatOnPortrait.map { $0.motionId })
        func hit(_ x: Double, _ y: Double) -> String? { StageTaps.hitRegion(regions: StageTaps.regionsFor(.starcat), nx: x, ny: y)?.id }
        XCTAssertEqual("head_pat", hit(0.5, 0.1)) // 猫耳、头顶
        XCTAssertEqual("cheek_poke", hit(0.5, 0.2)) // 脸
        XCTAssertEqual("star_chest", hit(0.5, 0.4)) // 胸前星徽
        XCTAssertEqual("tail_tap", hit(0.8, 0.75)) // 星尾
    }

    func testAbyssalRectsLandOnTheSameBodyParts() {
        func hit(_ x: Double, _ y: Double) -> String? { StageTaps.hitRegion(regions: StageTaps.regionsFor(.abyssal), nx: x, ny: y)?.id }
        // 手机鲸歌立绘（768×1024）上的部位，像素位置是对着图量的
        XCTAssertEqual("head_pat", hit(370.0 / 768, 50.0 / 1024)) // 头顶、呆毛下
        XCTAssertEqual("cheek_poke", hit(362.0 / 768, 160.0 / 1024)) // 脸（双眼中点下面）
        XCTAssertEqual("shoulder_tap", hit(356.0 / 768, 420.0 / 1024)) // 围裙上的小鲸
        XCTAssertEqual("whale_tail_tap", hit(600.0 / 768, 700.0 / 1024)) // 鲸尾
        // 照抄的台词还在
        XCTAssertEqual("呜哇，呆毛翘起来啦！深海信号满格！", StageTaps.abyssalOnPortrait[0].whispers[0])
        for r in StageTaps.abyssalOnPortrait {
            let unit = 0.0...1.0
            let inside = unit.contains(r.x0) && unit.contains(r.x1) && unit.contains(r.y0) && unit.contains(r.y1)
            XCTAssertTrue(inside, "\(r.id) 要在立绘内")
            XCTAssertTrue(r.x0 < r.x1 && r.y0 < r.y1)
        }
    }

    func testRegionTablePerTheme() {
        XCTAssertEqual(StageTaps.abyssalOnPortrait, StageTaps.regionsFor(.abyssal))
        XCTAssertEqual(StageTaps.starcatOnPortrait, StageTaps.regionsFor(.starcat))
        // P3R（deepseek-whale 头像）和其余 8 套（兜底鲸歌 stage-mascot）在电脑端都是单图微动，用默认热点
        for t in SoulThemeId.allCases where t != .abyssal && t != .starcat {
            XCTAssertEqual(StageTaps.defaultPortrait, StageTaps.regionsFor(t), "\(t)")
        }
    }

    func testLegacyHotspotsAreTheDesktopOnes() {
        XCTAssertNil(StageTaps.hitLegacy(nx: 0.05, ny: 0.5))
        XCTAssertNil(StageTaps.hitLegacy(nx: 0.5, ny: 0.99))
        XCTAssertNil(StageTaps.hitLegacy(nx: 0.5, ny: 0.01))
        XCTAssertEqual(StageHotspot.hairpinButterfly, StageTaps.hitLegacy(nx: 0.2, ny: 0.2))
        XCTAssertEqual(StageHotspot.hairpinButterfly, StageTaps.hitLegacy(nx: 0.6, ny: 0.1))
        XCTAssertEqual(StageHotspot.headPat, StageTaps.hitLegacy(nx: 0.5, ny: 0.1))
        XCTAssertEqual(StageHotspot.headPat, StageTaps.hitLegacy(nx: 0.25, ny: 0.1))
        XCTAssertEqual(StageHotspot.body, StageTaps.hitLegacy(nx: 0.5, ny: 0.6))
        XCTAssertEqual(StageHotspot.body, StageTaps.hitLegacy(nx: 0.8, ny: 0.26))
        XCTAssertNil(StageTaps.hitLegacy(nx: .nan, ny: 0.5))
    }

    // ———— 单击的反应：两级热点、连击、冷却 ————

    func testRegionTapBlushesAndRotatesWhispers() throws {
        let s = StageTapState()
        let a = try XCTUnwrap(s.tap(nx: 0.47, ny: 0.13, theme: others))
        let b = try XCTUnwrap(s.tap(nx: 0.47, ny: 0.13, theme: others))
        let c = try XCTUnwrap(s.tap(nx: 0.47, ny: 0.13, theme: others))
        let w = StageTaps.defaultPortrait[0].whispers
        XCTAssertEqual([w[0], w[1], w[0]], [a, b, c].map { single($0.lines).text })
        XCTAssertEqual("head_pat", a.regionId)
        XCTAssertEqual(2.8, a.blushSec, accuracy: stageExactTol)
        XCTAssertEqual(["shy_fidget"], a.motions)
        XCTAssertEqual(3, s.patCount)
        // 戳脸：2 秒红晕、往左；点肩：不脸红、上弹（happy_cheer）
        let cheek = try XCTUnwrap(s.tap(nx: 0.5, ny: 0.3, theme: others))
        XCTAssertEqual(2.0, cheek.blushSec, accuracy: stageExactTol)
        XCTAssertEqual(-1, cheek.dir, accuracy: stageExactTol)
        let shoulder = try XCTUnwrap(s.tap(nx: 0.5, ny: 0.5, theme: others))
        XCTAssertEqual(0, shoulder.blushSec, accuracy: stageExactTol)
        XCTAssertEqual(["happy_cheer"], shoulder.motions)
        XCTAssertEqual("状态满格，随时准备出发。", single(shoulder.lines).text)
        // 每块热点各自计数：头那块已经点过 3 次，再点是第 2 句
        let fourth = try XCTUnwrap(s.tap(nx: 0.47, ny: 0.13, theme: others))
        XCTAssertEqual(w[1], single(fourth.lines).text)
    }

    func testMissingTheRegionsFallsBackToLegacyHotspots() throws {
        let s = StageTapState()
        // (0.2, 0.2) 不在默认四块里，落到旧热点的左鬓发饰
        let pin = try XCTUnwrap(s.tap(nx: 0.2, ny: 0.2, theme: others))
        XCTAssertEqual("legacy_hairpin", pin.regionId)
        XCTAssertEqual("蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！", single(pin.lines).text)
        XCTAssertEqual(["butterfly_twirl"], pin.motions)
        XCTAssertEqual(1, s.butterflyCount)
        XCTAssertEqual(0, s.patCount)
        // 腿上：旧热点身体
        let body = try XCTUnwrap(s.tap(nx: 0.5, ny: 0.85, theme: others))
        XCTAssertEqual("legacy_body", body.regionId)
        XCTAssertEqual("我在认真值守呢。", single(body.lines).text)
        // 立绘四周的空白：没有反应
        XCTAssertNil(s.tap(nx: 0.02, ny: 0.5, theme: others))
        XCTAssertNil(s.tap(nx: .nan, ny: 0.5, theme: others))
        // 鲸歌的旧热点台词用鲸歌那套
        let abyssal = try XCTUnwrap(StageTapState().tap(nx: 0.15, ny: 0.3, theme: .abyssal))
        XCTAssertEqual("鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！", single(abyssal.lines).text)
    }

    func testHeadPatComboStartsFromTheSecondPat() throws {
        let s = StageTapState()
        // (0.25, 0.1)：默认热点头那块从 0.26 开始，这里落到旧热点摸头
        let first = try XCTUnwrap(s.tap(nx: 0.25, ny: 0.1, theme: others))
        XCTAssertEqual("legacy_head_pat", first.regionId)
        // pat_count = 1 → 第 1 句（live2d.rs:1126 下标是 pat_count % 3）
        XCTAssertEqual(StageLines.pat(others)[1], single(first.lines).text)
        XCTAssertEqual(-1, first.dir, accuracy: stageExactTol)
        let second = try XCTUnwrap(s.tap(nx: 0.25, ny: 0.1, theme: others))
        XCTAssertEqual("head_pat_combo", second.regionId)
        XCTAssertEqual(StageLines.headPatCombo, second.lines)
        let at = second.lines.map { $0.atSec }
        XCTAssertEqual(3, at.count)
        for (e, a) in zip([0, 1.25, 2.6], at) { XCTAssertEqual(e, a, accuracy: stageExactTol) }
        XCTAssertEqual(1, second.dir, accuracy: stageExactTol)
        XCTAssertEqual(2.8, second.blushSec, accuracy: stageExactTol)
        // 没有连击时间窗（pat_count 只增不减）：再过多久点都是连击
        XCTAssertEqual("head_pat_combo", try XCTUnwrap(s.tap(nx: 0.25, ny: 0.1, theme: others)).regionId)
    }

    func testRegionTapsCountTowardTheCombo() throws {
        let s = StageTapState()
        _ = s.tap(nx: 0.5, ny: 0.5, theme: others) // 点肩，pat_count = 1（live2d.rs:3011）
        XCTAssertEqual("head_pat_combo", try XCTUnwrap(s.tap(nx: 0.25, ny: 0.1, theme: others)).regionId)
    }

    func testNoCooldownEveryTapReacts() throws {
        // 电脑端点按没有冷却：连点 30 下，每下都有反应、都有一句
        let s = StageTapState()
        for _ in 0..<30 { XCTAssertFalse(try XCTUnwrap(s.tap(nx: 0.5, ny: 0.5, theme: others)).lines.isEmpty) }
        XCTAssertEqual(30, s.patCount)
    }

    func testLinesNeverRunOutOfBounds() {
        for theme in SoulThemeId.allCases {
            let s = StageTapState()
            var x = 0.0
            while x <= 1 {
                var y = 0.0
                while y <= 1 {
                    for _ in 0..<3 {
                        let r = s.tap(nx: x, ny: y, theme: theme)
                        for l in r?.lines ?? [] { XCTAssertFalse(ktIsBlank(l.text), "\(theme) (\(x),\(y))") }
                        for m in r?.motions ?? [] { XCTAssertNotNil(StageMotions.kindOf(m), "\(theme) 动作 \(m) 要认得") }
                    }
                    y += 0.05
                }
                x += 0.05
            }
            // 7 态台词每个主题 7 句、互不相同
            let lines = StageAction.allCases.map { StageLines.action($0, theme: theme) }
            XCTAssertEqual(7, Set(lines).count)
            for l in lines { XCTAssertFalse(ktIsBlank(l)) }
        }
    }

    func testActionLinesAreCopiedFromTheDesktop() {
        XCTAssertEqual("深海极光水殿已点亮，大肥鱼随时待命！", StageLines.action(.idle, theme: .abyssal))
        XCTAssertEqual("喵……让我沿着星语星座梳理一下记忆线索。", StageLines.action(.think, theme: .starcat))
        XCTAssertEqual("星穹液璃已澄澈映照，随时听候调度。", StageLines.action(.idle, theme: .astral))
        XCTAssertEqual("午夜钟声渐缓……切入静默值守模式，随时一键唤醒。", StageLines.action(.sleepy, theme: .p3rReload))
        XCTAssertEqual("引力红移告警触发，请立即查看体征与双核看护。", StageLines.action(.alert, theme: .horizonVoid))
    }

    func testBodyLinesDoNotPointToButtonsThePhoneLacks() {
        for t in SoulThemeId.allCases {
            let line = StageLines.body(t)
            XCTAssertFalse(line.contains("姿态条") || line.contains("剧情连招"), line)
        }
    }

    func testHeadCenterHitsHeadPatOnEveryTheme() throws {
        for t in SoulThemeId.allCases {
            let c = StageTaps.headCenter(theme: t)
            XCTAssertEqual("head_pat", try XCTUnwrap(StageTapState().tap(nx: c.x, ny: c.y, theme: t)).regionId, "\(t)")
        }
    }

    // ———— 主题、立绘、轻语 ————

    func testThemeAliases() {
        XCTAssertEqual(SoulThemeId.starcat, StageTaps.themeOf("gemini-starcat"))
        XCTAssertEqual(SoulThemeId.starcat, StageTaps.themeOf(" Gemini_Starcat "))
        XCTAssertEqual(SoulThemeId.p3rReload, StageTaps.themeOf("p3r-reload"))
        XCTAssertEqual(SoulThemeId.horizonVoid, StageTaps.themeOf("horizon-void"))
        XCTAssertEqual(SoulThemeId.abyssal, StageTaps.themeOf("no-such-theme"))
    }

    func testPortraitFollowsTheDesktopMapping() {
        XCTAssertEqual("stage/gemini-starcat.png", stageAssetFor("gemini-starcat"))
        XCTAssertEqual("stage/gemini-starcat.png", stageAssetFor("starcat"))
        // D02：电脑端 P3R 落到 Web 头像 deepseek-whale/base.png
        XCTAssertEqual("stage/p3r-deepseek-whale.png", stageAssetFor("p3r-reload"))
        let slugs = [
            "abyssal-biolume", "obsidian-prism", "spatial-astral-study", "neo-celadon-editorial", "sunlit-conservatory",
            "astrolabe-lattice", "golden-dusk-study", "horizon-porcelain", "horizon-void", "",
        ]
        for slug in slugs {
            XCTAssertEqual("stage/abyssal-biolume.png", stageAssetFor(slug), slug)
        }
    }

    func testWhisperStaysTwoAndAHalfToFourSecondsByLength() {
        XCTAssertEqual(2500, stageWhisperHoldMs("短"))
        XCTAssertEqual(3200, stageWhisperHoldMs("一二三四五六七八九十一二三四五六七八九十"))
        XCTAssertEqual(4000, stageWhisperHoldMs(String(repeating: "长", count: 60)))
        for l in StageLines.headPatCombo { XCTAssertTrue((2500...4000).contains(stageWhisperHoldMs(l.text))) }
    }

    func testWhisperStateKeepsOnlyTheLatestLine() throws {
        let w = StageWhisperState()
        w.show("   ")
        XCTAssertNil(w.current)
        w.show("第一句")
        let first = try XCTUnwrap(w.current)
        w.show("第一句")
        let again = try XCTUnwrap(w.current)
        // 同一句再说一次也是新的一条（重新淡入、重新计时）
        XCTAssertTrue(again.seq > first.seq)
        w.dismiss(first.seq) // 旧的那条到点了：现在显示的不是它，不收
        XCTAssertNotNil(w.current)
        w.dismiss(again.seq)
        XCTAssertNil(w.current)
    }

    /// Kotlin List.single()：正好一个，否则记一次失败。
    private func single(_ lines: [StageTapLine], file: StaticString = #filePath, line: UInt = #line) -> StageTapLine {
        XCTAssertEqual(1, lines.count, "应正好一句", file: file, line: line)
        return lines.first ?? StageTapLine(atSec: -1, text: "")
    }
}
