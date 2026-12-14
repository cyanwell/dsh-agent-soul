import XCTest
@testable import AgentSoul

/// 安卓 CompanionPolicyTest 逐条移植：对话页伴随灵境的纯规则（形态、尺寸、轻语清洗和停留时长、头像裁切）。
final class CompanionPolicyTests: XCTestCase {

    private static let ten = "一二三四五六七八九十"

    private func rep(_ s: String, _ n: Int) -> String { String(repeating: s, count: n) }

    private func cue(_ seq: Int, _ whisper: String?) -> StageCue {
        StageCue(seq: seq, state: .reasoning, action: .think, motion: nil, whisper: whisper)
    }

    func testMotionScaleMatchesStageSlot() {
        XCTAssertEqual(1, CompanionPolicy.motionScale(.full), accuracy: stageExactTol)
        XCTAssertEqual(0.35, CompanionPolicy.motionScale(.reduced), accuracy: stageExactTol)
        XCTAssertEqual(0, CompanionPolicy.motionScale(.off), accuracy: stageExactTol)
    }

    func testFormFollowsPrefWhenKeyboardIsDown() {
        XCTAssertEqual(CompanionForm.collapsed, CompanionPolicy.form(expandedPref: false, imeDp: 0, screenHeightDp: 800))
        XCTAssertEqual(CompanionForm.expanded, CompanionPolicy.form(expandedPref: true, imeDp: 0, screenHeightDp: 800))
    }

    func testKeyboardFoldsStageIntoOneRow() {
        // 键盘弹出、空间还够：展开的小舞台临时收成一行（偏好不改）
        XCTAssertEqual(CompanionForm.collapsed, CompanionPolicy.form(expandedPref: true, imeDp: 300, screenHeightDp: 900))
        XCTAssertEqual(CompanionForm.collapsed, CompanionPolicy.form(expandedPref: false, imeDp: 300, screenHeightDp: 900))
    }

    func testKeyboardOnShortScreenHidesTheBar() {
        // 640 高的手机弹出 260 的键盘只剩 380：整条先藏起来，输入框不被挤没
        XCTAssertEqual(CompanionForm.hidden, CompanionPolicy.form(expandedPref: false, imeDp: 260, screenHeightDp: 640))
        XCTAssertEqual(CompanionForm.hidden, CompanionPolicy.form(expandedPref: true, imeDp: 260, screenHeightDp: 640))
    }

    func testTinyWindowStaysCollapsed() {
        // 分屏小窗：30% 不到 100，展开后按钮和轻语会叠在一起，保持一行
        XCTAssertFalse(CompanionPolicy.canExpand(300))
        XCTAssertEqual(CompanionForm.collapsed, CompanionPolicy.form(expandedPref: true, imeDp: 0, screenHeightDp: 300))
        // 横屏手机（约 360 高）还放得下
        XCTAssertTrue(CompanionPolicy.canExpand(360))
    }

    func testExpandedHeightAbout200AndAtMost30Percent() {
        XCTAssertEqual(200, CompanionPolicy.expandedHeightDp(900), accuracy: 0.01)
        XCTAssertEqual(200, CompanionPolicy.expandedHeightDp(667), accuracy: 0.01)
        XCTAssertEqual(150, CompanionPolicy.expandedHeightDp(500), accuracy: 0.01)
        XCTAssertEqual(108, CompanionPolicy.expandedHeightDp(360), accuracy: 0.01)
    }

    func testSheetStageHeight() {
        // 竖屏按 3:4 由宽定；横屏不超过屏高 62%；大屏封顶 560；再小也有 160
        XCTAssertEqual(Double(412 - 32) * 4 / 3, CompanionPolicy.sheetStageHeightDp(screenWidthDp: 412, screenHeightDp: 915), accuracy: 0.01)
        XCTAssertEqual(411 * 0.62, CompanionPolicy.sheetStageHeightDp(screenWidthDp: 915, screenHeightDp: 411), accuracy: 0.01)
        XCTAssertEqual(560, CompanionPolicy.sheetStageHeightDp(screenWidthDp: 800, screenHeightDp: 1280), accuracy: 0.01)
        XCTAssertEqual(160, CompanionPolicy.sheetStageHeightDp(screenWidthDp: 150, screenHeightDp: 200), accuracy: 0.01)
    }

    func testWhisperHoldsAboutSixSeconds() {
        // 从电脑端的 4.4 秒起、每字加 80ms，最少 6 秒、最多 8 秒
        let ten = CompanionPolicyTests.ten
        XCTAssertEqual(6000, CompanionPolicy.whisperHoldMs("好的"))
        XCTAssertEqual(6000, CompanionPolicy.whisperHoldMs(rep(ten, 2)))
        XCTAssertEqual(6800, CompanionPolicy.whisperHoldMs(rep(ten, 3)))
        XCTAssertEqual(8000, CompanionPolicy.whisperHoldMs(rep(ten, 5) + "…"))
        // 按码点数：一个表情算一个字
        XCTAssertEqual(CompanionPolicy.whisperHoldMs(rep("好", 30)), CompanionPolicy.whisperHoldMs(rep("😀", 30)))
    }

    func testCleanWhisperFlattensMarkdownAndWhitespace() {
        XCTAssertEqual("你好 世界", CompanionPolicy.cleanWhisper("  **你好**\n\n  `世界`  "))
        XCTAssertEqual("标题 一 二", CompanionPolicy.cleanWhisper("# 标题\n> 一\t\u{3000}二"))
        XCTAssertEqual("链接 尾巴", CompanionPolicy.cleanWhisper("[链接] 尾巴"))
    }

    func testCleanWhisperBlankBecomesNull() {
        XCTAssertNil(CompanionPolicy.cleanWhisper(nil))
        XCTAssertNil(CompanionPolicy.cleanWhisper(""))
        XCTAssertNil(CompanionPolicy.cleanWhisper(" \n\t "))
        XCTAssertNil(CompanionPolicy.cleanWhisper("**``##"))
    }

    func testCleanWhisperCutsAt48WithEllipsis() {
        let ten = CompanionPolicyTests.ten
        let long = rep(ten, 6)
        XCTAssertEqual(String(long.prefix(48)) + "…", CompanionPolicy.cleanWhisper(long))
        // 正好 48 字，或者多出来的只是空白和 Markdown 符号：不加省略号（电脑端按原文长度判断，这里有意不同）
        let exact = String(long.prefix(48))
        XCTAssertEqual(exact, CompanionPolicy.cleanWhisper(exact))
        XCTAssertEqual(exact, CompanionPolicy.cleanWhisper("\(exact)  **  \n"))
        // 自定义上限
        XCTAssertEqual("一二三…", CompanionPolicy.cleanWhisper(ten, maxChars: 3))
    }

    func testCleanWhisperNeverSplitsEmoji() throws {
        let w = try XCTUnwrap(CompanionPolicy.cleanWhisper(rep("😀", 50)))
        XCTAssertEqual(rep("😀", 48) + "…", w)
        XCTAssertEqual(49, w.unicodeScalars.count)
    }

    func testNextWhisperIsReplacedOnlyByText() {
        let a = CompanionPolicy.nextWhisper(current: nil, cue: cue(1, "  先想一想\n"))
        XCTAssertEqual(CompanionWhisper(seq: 1, text: "先想一想"), a)
        // 不带轻语的指令（只换姿态）：还是原来那句，不重新计时
        XCTAssertEqual(a, CompanionPolicy.nextWhisper(current: a, cue: cue(2, nil)))
        XCTAssertEqual(a, CompanionPolicy.nextWhisper(current: a, cue: cue(3, "  **  ")))
        XCTAssertNil(CompanionPolicy.nextWhisper(current: nil, cue: cue(4, nil)))
        // 字一样、seq 不同：算新的一句（重新计时）
        XCTAssertEqual(CompanionWhisper(seq: 5, text: "先想一想"), CompanionPolicy.nextWhisper(current: a, cue: cue(5, "先想一想")))
    }

    func testAvatarCropLandsOnTheFace() {
        // 量过的位置（见 CompanionPolicy.faces）：鲸歌 768×1024、星语猫娘 583×1280
        XCTAssertEqual(CompanionAvatarCrop(x: 245, y: 27, size: 253), CompanionPolicy.avatarCrop(asset: "stage/abyssal-biolume.png", width: 768, height: 1024))
        XCTAssertEqual(CompanionAvatarCrop(x: 167, y: 63, size: 233), CompanionPolicy.avatarCrop(asset: "stage/gemini-starcat.png", width: 583, height: 1280))
        // 按 2 的幂缩小解码后，裁切框跟着缩
        XCTAssertEqual(CompanionAvatarCrop(x: 122, y: 13, size: 127), CompanionPolicy.avatarCrop(asset: "stage/abyssal-biolume.png", width: 384, height: 512))
    }

    func testAvatarCropAlwaysInsideTheImage() {
        let assets = ["stage/abyssal-biolume.png", "stage/gemini-starcat.png", "stage/somebody-else.png"]
        let sizes = [(768, 1024), (384, 512), (583, 1280), (291, 640), (1, 1), (10, 3), (3, 10), (1000, 200)]
        for a in assets {
            for (w, h) in sizes {
                let c = CompanionPolicy.avatarCrop(asset: a, width: w, height: h)
                XCTAssertTrue(
                    c.size >= 1 && c.size <= min(w, h) && c.x >= 0 && c.y >= 0 && c.x + c.size <= w && c.y + c.size <= h,
                    "\(a) \(w)×\(h) → \(c)"
                )
            }
        }
        XCTAssertEqual(0, CompanionPolicy.avatarCrop(asset: "stage/abyssal-biolume.png", width: 0, height: 100).size)
        XCTAssertEqual(0, CompanionPolicy.avatarCrop(asset: "stage/abyssal-biolume.png", width: 100, height: -1).size)
    }

    func testP3rPortraitHasItsOwnFace() {
        // deepseek-whale 896×1200（P3R 的立绘，也是鲸歌 MicroRig 主立绘那张画）：中心 (401, 206)、边长 287，不走通用位置
        XCTAssertEqual(CompanionAvatarCrop(x: 258, y: 63, size: 287), CompanionPolicy.avatarCrop(asset: "stage/p3r-deepseek-whale.png", width: 896, height: 1200))
        let c = CompanionPolicy.avatarCrop(asset: "stage/p3r-deepseek-whale.png", width: 896, height: 1200)
        // 双眼 (361, 212)、(430, 194) 和嘴 (405, 242) 都在框里
        for (x, y) in [(361, 212), (430, 194), (405, 242)] {
            XCTAssertTrue(x >= c.x && x <= c.x + c.size && y >= c.y && y <= c.y + c.size, "(\(x), \(y)) 在 \(c) 里")
        }
        // 鲸歌主题台上是 MicroRig 的主立绘，头像跟着从这张画里裁；其余主题和台上的单图一致
        XCTAssertEqual("stage/p3r-deepseek-whale.png", stageAvatarAssetFor("abyssal-biolume"))
        XCTAssertEqual("stage/p3r-deepseek-whale.png", stageAvatarAssetFor("p3r-reload"))
        XCTAssertEqual("stage/gemini-starcat.png", stageAvatarAssetFor("gemini-starcat"))
        XCTAssertEqual("stage/abyssal-biolume.png", stageAvatarAssetFor("obsidian-prism"))
    }

    func testTapWhisperIsCleanedAndNumberedApartFromCues() {
        XCTAssertEqual(CompanionWhisper(seq: -1, text: "呜哇，呆毛翘起来啦！"), CompanionPolicy.tapWhisper(seq: -1, raw: "  **呜哇，呆毛翘起来啦！**\n"))
        XCTAssertNil(CompanionPolicy.tapWhisper(seq: -2, raw: "  #  "))
        // 字一样、seq 不同：伴随条会重新计时
        XCTAssertTrue(CompanionPolicy.tapWhisper(seq: -3, raw: "嗨") != CompanionPolicy.tapWhisper(seq: -4, raw: "嗨"))
    }
}
