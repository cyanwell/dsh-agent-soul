import Foundation

/*
 * 对话页伴随灵境里不碰界面的规则：照安卓 ui/stage/CompanionPolicy.kt 一比一翻译。
 * 形态、尺寸、轻语清洗和停留时长、头像裁切。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 ui/theme/SoulTokens.kt 的 MotionMode（Full / Reduced / Off）iOS 没有，定义在本文件（成员小写开头，label 照抄）。
 *   iOS 跟随系统「减弱动态效果」时，接线 / 渲染层自己决定映射到哪一档（安卓：系统关动画 → Off）。
 * - object 是无成员的 enum；常量小写开头（COLLAPSED_HEIGHT_DP → collapsedHeightDp……）。
 * - dp 在 iOS 就是 pt；Int / Long → Int，Float → Double。
 * - Kotlin roundToInt 是 Math.round（.5 往正无穷），这里照它写成 floor(x + 0.5)。
 */

/// 动效档（安卓 ui/theme/SoulTokens.kt 的 MotionMode）。
enum MotionMode: CaseIterable {
    case full
    case reduced
    case off

    var label: String {
        switch self {
        case .full: return "全动效"
        case .reduced: return "减弱动效"
        case .off: return "关闭动效"
        }
    }
}

/// 伴随条此刻的样子（「全屏」是另开的底部弹层，不算在这里）。
enum CompanionForm: CaseIterable {
    case hidden
    case collapsed
    case expanded
}

/// 伴随条上的一句轻语。seq 取自 StageCue.seq：两句字一样的轻语也算两次，要重新计时。
struct CompanionWhisper: Equatable {
    let seq: Int
    let text: String
}

/// 头像在立绘里的裁切框（像素，正方形）。size 为 0 表示图是空的、不用裁。
struct CompanionAvatarCrop: Equatable {
    let x: Int
    let y: Int
    let size: Int
}

/// 对话页伴随灵境（CompanionStageView）里不碰界面的规则。
enum CompanionPolicy {
    /// 收起时那一行的高（pt）。
    static let collapsedHeightDp = 48

    /// 展开的小舞台约 200pt，且不超过屏高的 30%（电脑端右翼也是约 30% 宽，workspace/mod.rs:3454）。
    static let expandedMaxDp: Double = 200
    static let expandedMaxScreenFraction: Double = 0.30

    /// 小舞台矮于这个高度就不展开（分屏小窗之类）：右上角的按钮和底部的轻语会叠在一起。
    static let expandedMinDp: Double = 100

    /// 推镜到上半身：舞台画布按小舞台高的 2.2 倍画、顶端对齐，只露出立绘上面约 45%（头、肩、胸），腿脚被裁掉。
    static let bustZoom: Double = 2.2

    /// 键盘弹出后屏幕只剩不到这么高（pt）时，整条先藏起来，免得把输入框挤没（手机独有）。
    static let imeMinRoomDp: Double = 440

    /// 轻语最多留多少字（电脑端导演给的轻语同样截 48 字，affective.rs:484-491）。
    static let whisperMaxChars = 48

    /// 轻语淡出用多久（Full 档；Reduced 90ms、Off 瞬时）。
    static let whisperFadeMs = 400

    /// 动效档换算成舞台的 motionScale，和灵境页一致：Full 1、Reduced 0.35、Off 0。
    static func motionScale(_ mode: MotionMode) -> Double {
        switch mode {
        case .full: return 1
        case .reduced: return 0.35
        case .off: return 0
        }
    }

    /// 展开时小舞台的高（pt）：约 200，且不超过屏高 30%。
    static func expandedHeightDp(_ screenHeightDp: Int) -> Double {
        min(expandedMaxDp, Double(screenHeightDp) * expandedMaxScreenFraction)
    }

    /// 这块屏幕放得下展开的小舞台吗。
    static func canExpand(_ screenHeightDp: Int) -> Bool {
        expandedHeightDp(screenHeightDp) >= expandedMinDp
    }

    /// 此刻该显示成什么样。
    /// - 键盘弹出、剩下的高度不到 imeMinRoomDp：整条先藏起来；
    /// - 键盘弹出但还够：展开的小舞台临时收成一行（偏好不改，收起键盘后恢复）；
    /// - 键盘没弹出：按偏好；屏幕太矮（canExpand 为 false）时保持一行。
    static func form(expandedPref: Bool, imeDp: Double, screenHeightDp: Int) -> CompanionForm {
        let imeUp = imeDp > 0.5
        if imeUp && Double(screenHeightDp) - imeDp < imeMinRoomDp { return .hidden }
        if expandedPref && !imeUp && canExpand(screenHeightDp) { return .expanded }
        return .collapsed
    }

    /// 「全屏」弹层里舞台的高（pt）：竖屏按 3:4 由宽定，不超过屏高 62%、不超过 560，最少 160。
    static func sheetStageHeightDp(screenWidthDp: Int, screenHeightDp: Int) -> Double {
        max(min(Double(screenWidthDp - 32) * 4 / 3, Double(screenHeightDp) * 0.62, 560), 160)
    }

    /// 一句轻语在伴随条上停多久（毫秒），之后淡出：从 4.4 秒起按字数加时间（每字 80ms），最少 6 秒、最多 8 秒。字数按码点。
    static func whisperHoldMs(_ text: String) -> Int {
        stageClamp(4400 + 80 * text.unicodeScalars.count, 6000, 8000)
    }

    /// 清洗轻语（电脑端 clean_reply_for_speech_or_whisper）：去掉 ` * # > [ ]，连续空白（含换行、全角空格）并成一个空格，
    /// 最多 maxChars 个字（按码点数，表情不会被劈成两半）。空了返回 nil。
    /// 和电脑端有意不同的两处：省略号用「…」；只有确实截掉了看得见的字才加省略号。
    static func cleanWhisper(_ raw: String?, maxChars: Int = CompanionPolicy.whisperMaxChars) -> String? {
        guard let raw = raw, !ktIsBlank(raw), maxChars > 0 else { return nil }
        let cps = Array(raw.unicodeScalars)
        var out = String.UnicodeScalarView()
        var count = 0
        var prevSpace = false
        var cut = false
        var i = 0
        while i < cps.count {
            let cp = cps[i]
            i += 1
            if isSkipped(cp) { continue }
            if ktIsWhitespace(cp) {
                if !prevSpace && count > 0 {
                    out.append(" ")
                    count += 1
                }
                prevSpace = true
            } else {
                out.append(cp)
                count += 1
                prevSpace = false
            }
            if count >= maxChars {
                cut = hasVisibleFrom(cps, i)
                break
            }
        }
        let text = ktTrim(String(out))
        if text.isEmpty { return nil }
        return cut ? text + "…" : text
    }

    /// 收到一条导演指令后伴随条该显示哪句：带了轻语就换成新的（重新计时），没带就还是原来那句。
    static func nextWhisper(current: CompanionWhisper?, cue: StageCue) -> CompanionWhisper? {
        if let t = cleanWhisper(cue.whisper) { return CompanionWhisper(seq: cue.seq, text: t) }
        return current
    }

    /// 展开的小舞台上点按出的一句，同样清洗后进伴随条。seq 由调用方给负数，和导演指令的 seq（从 1 起）错开。
    static func tapWhisper(seq: Int, raw: String) -> CompanionWhisper? {
        cleanWhisper(raw).map { CompanionWhisper(seq: seq, text: $0) }
    }

    /// 头像裁切框：立绘里头脸那一块（正方形），按资源名查表，查不到用通用位置；保证落在图内。
    /// width、height 是实际解出来的位图尺寸（可能按 2 的幂缩小过，所以表里存比例）。
    static func avatarCrop(asset: String, width: Int, height: Int) -> CompanionAvatarCrop {
        if width <= 0 || height <= 0 { return CompanionAvatarCrop(x: 0, y: 0, size: 0) }
        let f = faces[asset] ?? faceFallback
        let size = stageClamp(roundToInt(f.side * Double(width)), 1, min(width, height))
        let x = stageClamp(roundToInt(f.cx * Double(width) - Double(size) / 2), 0, width - size)
        let y = stageClamp(roundToInt(f.cy * Double(height) - Double(size) / 2), 0, height - size)
        return CompanionAvatarCrop(x: x, y: y, size: size)
    }

    /// 头脸位置：中心 x / 宽、中心 y / 高、边长 / 宽。
    private struct Face {
        let cx: Double
        let cy: Double
        let side: Double
    }

    /// 照立绘量的（深海鲸歌 768×1024、星语猫娘 583×1280、P3R 用的 deepseek-whale 896×1200）：头发顶到下巴都在圆里，脸居中。
    private static let faces: [String: Face] = [
        "stage/abyssal-biolume.png": Face(cx: 0.484, cy: 0.150, side: 0.330),
        "stage/gemini-starcat.png": Face(cx: 0.487, cy: 0.140, side: 0.400),
        "stage/p3r-deepseek-whale.png": Face(cx: 0.448, cy: 0.172, side: 0.320),
    ]

    /// 以后换了别的全身立绘：头一般在上面 15% 左右。
    private static let faceFallback = Face(cx: 0.5, cy: 0.15, side: 0.34)

    /// Kotlin roundToInt（Math.round：floor(x + 0.5)）。
    private static func roundToInt(_ x: Double) -> Int {
        Int((x + 0.5).rounded(.down))
    }

    private static func isSkipped(_ cp: Unicode.Scalar) -> Bool {
        switch cp.value {
        case 0x60, 0x2A, 0x23, 0x3E, 0x5B, 0x5D: return true
        default: return false
        }
    }

    private static func hasVisibleFrom(_ s: [Unicode.Scalar], _ from: Int) -> Bool {
        var j = from
        while j < s.count {
            let cp = s[j]
            j += 1
            if !isSkipped(cp) && !ktIsWhitespace(cp) { return true }
        }
        return false
    }
}
