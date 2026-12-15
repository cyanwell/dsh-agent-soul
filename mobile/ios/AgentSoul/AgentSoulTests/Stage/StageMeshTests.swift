import XCTest
@testable import AgentSoul

/// 安卓 StageMeshTest 逐条移植：网格形变重构前后一致，以及小动作、点头、红晕的叠加。
/// 不碰 StageMood（全局），只用它的数据类型 AffectiveModulation。
final class StageMeshTests: XCTestCase {

    private static let frame = 1.0 / 30.0

    // ———— 重构前 SoulStage.kt 里的公式，逐字搬来当基准（提交 6ea7147 的 SoulStage.kt:130-166、198-214） ————

    private enum Legacy {
        static let gridCols = 12
        static let gridRows = 16
        static let breathAmpY = 0.0052
        static let breathAmpX = 0.0065
        static let parallaxPxX = 13.5
        static let parallaxPxY = 8.5

        static func smoothstep(_ e0: Double, _ e1: Double, _ x: Double) -> Double {
            let t = min(max((x - e0) / (e1 - e0), 0), 1)
            return t * t * (3 - 2 * t)
        }

        static func verts(_ viewW: Double, _ viewH: Double, _ cw: Double, _ ch: Double, _ breathPhase: Double, _ gaze: StageOffset, _ scale: Double) -> [Double] {
            var verts = [Double](repeating: 0, count: (gridCols + 1) * (gridRows + 1) * 2)
            let fit = min(viewW / cw, viewH / ch)
            let dw = cw * fit
            let dh = ch * fit
            let left = (viewW - dw) / 2
            let top = viewH - dh

            let raw = sin(breathPhase - 0.24 * sin(breathPhase))
            let breath = raw * scale
            let pxX = parallaxPxX * scale
            let pxY = parallaxPxY * scale
            var i = 0
            for r in 0...gridRows {
                let v = Double(r) / Double(gridRows)
                let pinBottom = 1 - smoothstep(0.86, 1, v)
                let dvChest = (v - 0.34) / 0.19
                let chestVEnv = exp(-dvChest * dvChest)
                let headEnv = 1 - smoothstep(0.10, 0.36, v)
                for c in 0...gridCols {
                    let u = Double(c) / Double(gridCols)
                    let duChest = (u - 0.49) / 0.28
                    let chestW = chestVEnv * exp(-duChest * duChest)
                    let borderSoft = 0.45 + 0.55 * sqrt(min(max(4 * u * (1 - u), 0), 1))
                    let dxBreath = (u - 0.49) * cw * breathAmpX * chestW * breath
                    let dyBreath = -ch * breathAmpY * (0.78 * chestW + 0.32 * headEnv) * breath
                    let depthFocus = (0.35 + 0.65 * (1 - min(hypot(u - 0.5, (v - 0.28) * 0.8), 1))) * borderSoft
                    let dxPar = gaze.x * 0.65 * pxX * depthFocus
                    let dyPar = -gaze.y * 0.65 * pxY * depthFocus
                    let headTilt = max(0.34 - v, 0) * gaze.x * (cw * 0.008) * borderSoft * scale
                    let fx = u * cw + (dxBreath + dxPar + headTilt) * pinBottom
                    let fy = v * ch + (dyBreath + dyPar) * pinBottom
                    verts[i] = left + fx * fit
                    verts[i + 1] = top + fy * fit
                    i += 2
                }
            }
            return verts
        }
    }

    /// 舞台画网格的写法（StageMesh.fit + StageMesh.displace），逐行同安卓 SoulStage.kt 的 Canvas 里那段。
    private func currentVerts(
        _ viewW: Double,
        _ viewH: Double,
        _ cw: Double,
        _ ch: Double,
        _ phase: Double,
        _ g: StageOffset,
        _ scale: Double,
        _ ov: StageMeshOverlay = .zero
    ) -> [Double] {
        var verts = [Double](repeating: 0, count: (StageMesh.gridCols + 1) * (StageMesh.gridRows + 1) * 2)
        let fit = StageMesh.fit(viewW: viewW, viewH: viewH, imgW: cw, imgH: ch)
        var i = 0
        for r in 0...StageMesh.gridRows {
            let v = Double(r) / Double(StageMesh.gridRows)
            for c in 0...StageMesh.gridCols {
                let u = Double(c) / Double(StageMesh.gridCols)
                let d = StageMesh.displace(u: u, v: v, cw: cw, ch: ch, breathPhase: phase, gazeX: g.x, gazeY: g.y, scale: scale, overlay: ov)
                verts[i] = fit.left + (u * cw + d.x) * fit.scale
                verts[i + 1] = fit.top + (v * ch + d.y) * fit.scale
                i += 2
            }
        }
        return verts
    }

    func testRefactorMatchesLegacyBitForBit() {
        let views: [(Double, Double)] = [(400, 520), (1080, 1300), (900, 400), (333, 777)]
        let images: [(Double, Double)] = [(768, 1024), (583, 1280), (896, 1200)]
        let phases: [Double] = [0, 0.7, 1.9, 3.3, 5.1, 6.2]
        let gazes = [StageOffset.zero, StageOffset(0.6, -0.4), StageOffset(-1, 1), StageOffset(0.25, 0.9)]
        let scales: [Double] = [1, 0.35, 0]
        var cases = 0
        for (vw, vh) in views {
            for (cw, ch) in images {
                for ph in phases {
                    for g in gazes {
                        for s in scales {
                            let old = Legacy.verts(vw, vh, cw, ch, ph, g, s)
                            let now = currentVerts(vw, vh, cw, ch, ph, g, s)
                            XCTAssertEqual(old.count, now.count)
                            var worst = 0.0
                            for k in 0..<min(old.count, now.count) { worst = max(worst, abs(old[k] - now[k])) }
                            // 安卓 delta 0（逐位相同）；这里统一容差
                            XCTAssertLessThanOrEqual(worst, stageExactTol, "view=\(vw)x\(vh) img=\(cw)x\(ch) phase=\(ph) gaze=\(g) scale=\(s)")
                            cases += 1
                        }
                    }
                }
            }
        }
        XCTAssertEqual(4 * 3 * 6 * 4 * 3, cases)
    }

    func testGoldenValuesFromTheOldFormula() {
        // 用旧公式按双精度另算的值，容差 0.001 像素
        func check(_ u: Double, _ v: Double, _ cw: Double, _ ch: Double, _ ph: Double, _ gx: Double, _ gy: Double, _ s: Double, _ ex: Double, _ ey: Double) {
            let d = StageMesh.displace(u: u, v: v, cw: cw, ch: ch, breathPhase: ph, gazeX: gx, gazeY: gy, scale: s)
            XCTAssertEqual(ex, d.x, accuracy: 1e-3, "dx @(\(u),\(v))")
            XCTAssertEqual(ey, d.y, accuracy: 1e-3, "dy @(\(u),\(v))")
        }
        check(0.5, 0.25, 768, 1024, 1.2, 0.3, -0.2, 1, 2.7903225516420127, -2.2021763705033068)
        check(0.25, 0.5, 768, 1024, 4.0, -0.5, 0.5, 0.35, -1.0544289871389476, -0.42174649042819523)
        check(0.5, 0.95, 583, 1280, 0.9, 1, 1, 1, 1.6669944097532836, -1.0496218917143993)
        check(0, 0, 768, 1024, 2.0, 0.7, -0.3, 1, 2.4332260334326303, -1.1936305214466525)
        check(0.75, 0.125, 768, 1024, 5.5, 0, 0, 1, -0.087724002242103458, 1.2367452632975131)
        check(5.0 / 12.0, 3.0 / 16.0, 896, 1200, 3.0, -1, 0.25, 1, -9.1979828998832929, -1.9445830933307864)
    }

    func testBottomEdgeStaysPinnedEvenWithOverlay() {
        let ov = StageMeshOverlay(headDx: 9, headDy: 9, tilt: 9, bodyDx: 9, bodyDy: -9)
        for c in 0...12 {
            let d = StageMesh.displace(u: Double(c) / 12, v: 1, cw: 768, ch: 1024, breathPhase: 1.3, gazeX: 1, gazeY: -1, scale: 1, overlay: ov)
            XCTAssertEqual(0, d.x, accuracy: stageExactTol)
            XCTAssertEqual(0, d.y, accuracy: stageExactTol)
        }
    }

    func testOverlayIsWeightedByBodyPart() {
        func base(_ u: Double, _ v: Double) -> StageOffset {
            StageMesh.displace(u: u, v: v, cw: 768, ch: 1024, breathPhase: 0.8, gazeX: 0.2, gazeY: 0.1, scale: 1)
        }
        func delta(_ u: Double, _ v: Double, _ ov: StageMeshOverlay) -> StageOffset {
            let a = base(u, v)
            let b = StageMesh.displace(u: u, v: v, cw: 768, ch: 1024, breathPhase: 0.8, gazeX: 0.2, gazeY: 0.1, scale: 1, overlay: ov)
            return StageOffset(b.x - a.x, b.y - a.y)
        }
        // 头部平移：头顶全量，胸口以下没有
        XCTAssertEqual(5, delta(0.5, 0.05, StageMeshOverlay(headDx: 5)).x, accuracy: 1e-4)
        XCTAssertEqual(-4, delta(0.5, 0.05, StageMeshOverlay(headDy: -4)).y, accuracy: 1e-4)
        XCTAssertEqual(0, delta(0.5, 0.5, StageMeshOverlay(headDx: 5, headDy: 5)).x, accuracy: 1e-4)
        XCTAssertEqual(0, delta(0.5, 0.5, StageMeshOverlay(headDx: 5, headDy: 5)).y, accuracy: 1e-4)
        // 侧倾：头顶（中线）全量，到脖子 v = 0.34 为 0
        XCTAssertEqual(6, delta(0.5, 0, StageMeshOverlay(tilt: 6)).x, accuracy: 1e-4)
        XCTAssertEqual(0, delta(0.5, 0.34, StageMeshOverlay(tilt: 6)).x, accuracy: 1e-4)
        // 整身：腰部全量，脚底钉死
        XCTAssertEqual(-7, delta(0.5, 0.5, StageMeshOverlay(bodyDy: -7)).y, accuracy: 1e-4)
        XCTAssertEqual(3, delta(0.5, 0.5, StageMeshOverlay(bodyDx: 3)).x, accuracy: 1e-4)
        XCTAssertEqual(0, delta(0.5, 1, StageMeshOverlay(bodyDy: -7)).y, accuracy: 1e-4)
    }

    func testFitIsTheOldInlineMath() {
        let views: [(Double, Double)] = [(400, 520), (900, 400), (1, 1)]
        let images: [(Double, Double)] = [(768, 1024), (583, 1280)]
        for (vw, vh) in views {
            for (cw, ch) in images {
                let fit = min(vw / cw, vh / ch)
                let f = StageMesh.fit(viewW: vw, viewH: vh, imgW: cw, imgH: ch)
                XCTAssertEqual(fit, f.scale, accuracy: stageExactTol)
                XCTAssertEqual((vw - cw * fit) / 2, f.left, accuracy: stageExactTol)
                XCTAssertEqual(vh - ch * fit, f.top, accuracy: stageExactTol)
                XCTAssertEqual(ch * fit, f.height, accuracy: stageExactTol)
                XCTAssertEqual(cw * fit, f.width, accuracy: stageExactTol)
            }
        }
    }

    // ———— 小动作 ————

    func testDesktopMotionIdsMapToMeshMotions() {
        XCTAssertEqual(StageMotionKind.think, StageMotions.kindOf("think_chin"))
        XCTAssertEqual(StageMotionKind.hop, StageMotions.kindOf("wave_hello"))
        XCTAssertEqual(StageMotionKind.hop, StageMotions.kindOf("happy_cheer"))
        XCTAssertEqual(StageMotionKind.sway, StageMotions.kindOf("heart_hands"))
        XCTAssertEqual(StageMotionKind.sway, StageMotions.kindOf("shy_fidget"))
        XCTAssertEqual(StageMotionKind.sway, StageMotions.kindOf(" Wink_Playful "))
        XCTAssertEqual(StageMotionKind.point, StageMotions.kindOf("point_explain"))
        XCTAssertEqual(StageMotionKind.twirl, StageMotions.kindOf("butterfly_twirl"))
        XCTAssertNil(StageMotions.kindOf("free_idle"))
        XCTAssertTrue(StageMotions.isReset("free_idle"))
        XCTAssertNil(StageMotions.kindOf("moonwalk"))
        XCTAssertNil(StageMotions.kindOf(nil))
        // 动作附带的红晕（micro_motion.rs trigger_motion）
        XCTAssertEqual(2.8, StageMotions.patBlushSec("shy_fidget"), accuracy: stageExactTol)
        XCTAssertEqual(1.5, StageMotions.actionBlushSec("wink_playful"), accuracy: stageExactTol)
        XCTAssertEqual(1.8, StageMotions.actionBlushSec("wave_hello"), accuracy: stageExactTol)
        XCTAssertEqual(0, StageMotions.actionBlushSec("think_chin"), accuracy: stageExactTol)
    }

    func testEveryMotionStartsAtRestAndEndsWithinOneAndAHalfSeconds() {
        for k in StageMotionKind.allCases {
            XCTAssertTrue(k.durationSec <= 1.5, "\(k) 时长 \(k.durationSec)")
            for dir in [1.0, -1.0] {
                let start = StageMotions.sample(kind: k, t: 0, cw: 768, ch: 1024, dir: dir)
                XCTAssertTrue(magnitude(start.overlay) < 1e-3 && abs(start.gazeY) < 1e-3, "\(k) 起点要从 0 开始：\(start)")
                let nearEnd = StageMotions.sample(kind: k, t: k.durationSec - 0.001, cw: 768, ch: 1024, dir: dir)
                XCTAssertTrue(magnitude(nearEnd.overlay) < 0.1 && abs(nearEnd.gazeY) < 0.01, "\(k) 收尾要回到 0：\(nearEnd)")
                XCTAssertEqual(StageMotionSample.none, StageMotions.sample(kind: k, t: k.durationSec, cw: 768, ch: 1024, dir: dir))
                XCTAssertEqual(StageMotionSample.none, StageMotions.sample(kind: k, t: -0.1, cw: 768, ch: 1024, dir: dir))
                // 中途确实在动
                var peak = 0.0
                var t = 0.0
                while t < k.durationSec {
                    peak = max(peak, magnitude(StageMotions.sample(kind: k, t: t, cw: 768, ch: 1024, dir: dir).overlay))
                    t += 0.01
                }
                XCTAssertTrue(peak > 2, "\(k) 应该看得出来动：\(peak)")
            }
        }
    }

    func testHopGoesUpTwiceAndPointDipsDown() {
        let first = StageMotions.sample(kind: .hop, t: 0.175, cw: 768, ch: 1024).overlay.bodyDy
        let second = StageMotions.sample(kind: .hop, t: 0.525, cw: 768, ch: 1024).overlay.bodyDy
        XCTAssertTrue(first < 0 && second < 0 && second > first)
        XCTAssertTrue(StageMotions.sample(kind: .point, t: 0.3, cw: 768, ch: 1024).overlay.headDy > 0)
        XCTAssertTrue(StageMotions.sample(kind: .think, t: 0.7, cw: 768, ch: 1024).gazeY > 0.3)
    }

    // ———— 播放器 ————

    private func run(_ p: StageMotionPlayer, _ seconds: Double, _ target: AffectiveModulation = .zero, _ scale: Double = 1) -> StageMotionFrame {
        var f = p.step(dt: 0, target: target, cw: 768, ch: 1024, scale: scale)
        var t = 0.0
        while t < seconds - 1e-4 {
            f = p.step(dt: StageMeshTests.frame, target: target, cw: 768, ch: 1024, scale: scale)
            t += StageMeshTests.frame
        }
        return f
    }

    func testPlayerFinishesShortMotions() {
        let p = StageMotionPlayer()
        p.play(motionId: "wave_hello")
        let mid = run(p, 0.17)
        XCTAssertTrue(mid.overlay.bodyDy < -3, "上弹时整身往上：\(mid.overlay)")
        let end = run(p, 0.8)
        XCTAssertEqual(0, p.runningCount)
        XCTAssertTrue(magnitude(end.overlay) < 1e-4)
    }

    func testUnknownMotionDoesNothing() {
        let p = StageMotionPlayer()
        p.play(motionId: "moonwalk")
        XCTAssertEqual(0, p.runningCount)
        let f = run(p, 0.3)
        XCTAssertTrue(magnitude(f.overlay) < 1e-6 && f.blush < 1e-6)
    }

    func testReducedMotionScalesTheOverlay() {
        let full = StageMotionPlayer()
        let reduced = StageMotionPlayer()
        for p in [full, reduced] {
            p.play(motionId: "shy_fidget")
            p.play(motionId: "think_chin", fromCue: true)
        }
        let nod = AffectiveModulation(nod: 0.6)
        for _ in 0..<12 {
            let a = full.step(dt: StageMeshTests.frame, target: nod, cw: 768, ch: 1024, scale: 1)
            let b = reduced.step(dt: StageMeshTests.frame, target: nod, cw: 768, ch: 1024, scale: 0.35)
            XCTAssertEqual(a.overlay.headDx * 0.35, b.overlay.headDx, accuracy: 1e-4)
            XCTAssertEqual(a.overlay.headDy * 0.35, b.overlay.headDy, accuracy: 1e-4)
            XCTAssertEqual(a.overlay.tilt * 0.35, b.overlay.tilt, accuracy: 1e-4)
            // 红晕不是位移，不缩
            XCTAssertEqual(a.blush, b.blush, accuracy: 1e-6)
        }
    }

    func testFreeIdleReturnsToRestQuickly() {
        let p = StageMotionPlayer()
        p.play(motionId: "shy_fidget", fromCue: true)
        p.play(motionId: "think_chin", fromCue: true)
        _ = run(p, 0.2)
        p.play(motionId: "free_idle", fromCue: true)
        let f = run(p, 0.3)
        XCTAssertEqual(0, p.runningCount)
        XCTAssertTrue(magnitude(f.overlay) < 1e-4)
    }

    func testBackToIdleSettlesCueMotionsButNotTaps() {
        let p = StageMotionPlayer()
        p.play(motionId: "think_chin", fromCue: true)
        p.play(motionId: "happy_cheer") // 点按
        _ = run(p, 0.1)
        p.settle()
        _ = run(p, 0.3)
        // 情绪的托腮在 0.25 秒内收掉，点按的上弹（0.7 秒）还在演
        XCTAssertEqual(1, p.runningCount)
    }

    func testModulationTargetIsSmoothed() {
        let p = StageMotionPlayer()
        let blushy = AffectiveModulation(blush: 1)
        let first = p.step(dt: StageMeshTests.frame, target: blushy, cw: 768, ch: 1024, scale: 1)
        XCTAssertTrue(first.blush < 0.2, "切态不该一帧到位：\(first.blush)")
        let later = run(p, 3, blushy)
        XCTAssertTrue(later.blush > 0.95, "最后要到位：\(later.blush)")
        // 视线偏置同样平滑
        let q = StageMotionPlayer()
        let look = AffectiveModulation(gazeX: 0.16, gazeY: 0.30)
        XCTAssertTrue(q.step(dt: StageMeshTests.frame, target: look, cw: 768, ch: 1024, scale: 1).gazeY < 0.1)
        XCTAssertEqual(0.30, run(q, 3, look).gazeY, accuracy: 0.01)
    }

    func testNodFollowsModulationAtSpeakingAmplitude() {
        let p = StageMotionPlayer()
        let speaking = AffectiveModulation(nod: 0.62)
        _ = run(p, 2, speaking)
        var peak = 0.0
        for _ in 0..<120 {
            peak = max(peak, abs(p.step(dt: StageMeshTests.frame, target: speaking, cw: 768, ch: 1024, scale: 1).overlay.headDy))
        }
        let amp = 0.62 * 1024 * 0.0038
        XCTAssertTrue(peak > amp * 0.8 && peak <= amp + 1e-3, "点头幅度 \(peak) 应接近 \(amp)")
        // 不说了：点头收掉
        let quiet = run(p, 3)
        XCTAssertTrue(abs(quiet.overlay.headDy) < 0.05)
    }

    func testTapBlushRisesThenFades() {
        let p = StageMotionPlayer()
        p.blush(2.8)
        XCTAssertTrue(run(p, 0.5).blush > 0.8)
        XCTAssertTrue(run(p, 3.5).blush < 0.02)
    }

    func testClearDropsEverything() {
        let p = StageMotionPlayer()
        p.play(motionId: "shy_fidget")
        p.blush(2)
        _ = run(p, 0.3)
        p.clear()
        XCTAssertEqual(0, p.runningCount)
        let f = p.step(dt: StageMeshTests.frame, target: .zero, cw: 768, ch: 1024, scale: 1)
        XCTAssertTrue(f.blush < 1e-6 && magnitude(f.overlay) < 1e-6)
    }

    private func magnitude(_ o: StageMeshOverlay) -> Double {
        max(abs(o.headDx), abs(o.headDy), abs(o.tilt), abs(o.bodyDx), abs(o.bodyDy))
    }
}
