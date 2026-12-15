import CoreGraphics
import Foundation
import ImageIO
import SwiftUI
import UIKit

/*
 * 灵境立绘的读取（安卓 SoulStage.kt 的 loadStageBitmap）、底部羽化、伴随条头像裁切，以及渲染层共用的小工具。
 *
 * - 资源：mobile/ios/AgentSoul/AgentSoul/Stage/Assets/ 下的三张 png（从安卓 assets/stage/ 原样复制）。XcodeGen 按扩展名把它们
 *   放进 Copy Bundle Resources，打包时平铺在 App 包根目录；逻辑层给的资源名带 "stage/" 前缀（同安卓），这里先按子目录找、
 *   找不到再去包根目录找，以后改成文件夹引用也不用改代码。
 * - 主题 → 资源名的映射在逻辑层（StageTaps.swift 末尾的 stageAssetFor / stageAvatarAssetFor），这里不再定义。
 * - 读出来的图按资源名缓存（NSCache，内存紧张时系统会回收）：灵境页、伴随条、全屏弹层可能同时在台上。
 */

/// 立绘高度到这个数的两倍及以上时，按 2 的幂缩小解码（安卓 MAX_DECODE_HEIGHT = 1024，条件是 outHeight / (sample * 2) >= 1024）。
private let stageMaxDecodeHeight = 1024

/// 伴随条头像位图的最大边长（像素）：36pt 在 3x 屏上是 108，留点余量（同安卓 AVATAR_PX）。
private let stageAvatarPx = 160

/// 资源名（"stage/xxx.png"）→ 包里的文件。
func stageAssetURL(_ name: String) -> URL? {
    let ns = name as NSString
    let file = ns.lastPathComponent as NSString
    let base = file.deletingPathExtension
    let ext = file.pathExtension
    let dir = ns.deletingLastPathComponent
    if !dir.isEmpty, let u = Bundle.main.url(forResource: base, withExtension: ext, subdirectory: dir) {
        return u
    }
    return Bundle.main.url(forResource: base, withExtension: ext)
}

/// 读立绘（ImageIO）：高度 ≥ 2048 时按 2 的幂缩小解码，省内存（同安卓 loadStageBitmap 的条件）。读不到返回 nil（不显示角色，不报错）。
/// 会读文件、解码，调用方放在后台线程。结果按资源名缓存。
func loadStageImage(_ name: String) -> CGImage? {
    if let hit = StageImageCache.shared.get(name) { return hit }
    guard let url = stageAssetURL(name),
          let src = CGImageSourceCreateWithURL(url as CFURL, nil),
          let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any] else { return nil }
    let w = (props[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue ?? 0
    let h = (props[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue ?? 0
    if w <= 0 || h <= 0 { return nil }
    var sample = 1
    while h / (sample * 2) >= stageMaxDecodeHeight { sample *= 2 }
    let img: CGImage?
    if sample == 1 {
        img = CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
    } else {
        // 缩略图接口按最长边给尺寸：最长边 / sample 就是按 2 的幂缩小后的尺寸
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(w, h) / sample,
        ]
        img = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
    }
    if let i = img { StageImageCache.shared.put(name, i) }
    return img
}

/// 舞台用的立绘：loadStageImage 读出来以后把底部羽化烤进透明度（最下面 StageMesh.featherUv = 8.5% 线性渐隐，同安卓 drawFeather）。
/// 羽化跟着贴图走：底边 v ∈ [0.86, 1] 被网格钉死不动，所以和安卓「按立绘显示区画渐变」看起来一样。读不到返回 nil。后台线程调。
func loadStageTextureImage(_ name: String) -> CGImage? {
    let key = name + "#feather"
    if let hit = StageImageCache.shared.get(key) { return hit }
    guard let src = loadStageImage(name) else { return nil }
    let out = stageFeathered(src) ?? src
    StageImageCache.shared.put(key, out)
    return out
}

/// 伴随条头像：从 stageAvatarAssetFor 给的立绘里裁出头脸（CompanionPolicy.avatarCrop），缩到最多 160 像素见方。后台线程调。
func loadStageAvatar(_ asset: String) -> CGImage? {
    let key = asset + "#avatar"
    if let hit = StageImageCache.shared.get(key) { return hit }
    guard let src = loadStageImage(asset) else { return nil }
    let c = CompanionPolicy.avatarCrop(asset: asset, width: src.width, height: src.height)
    if c.size <= 0 { return nil }
    // CGImage.cropping 的矩形原点在左上（同安卓 Bitmap），avatarCrop 给的就是这套坐标
    guard let cut = src.cropping(to: CGRect(x: c.x, y: c.y, width: c.size, height: c.size)) else { return nil }
    var out = cut
    if c.size > stageAvatarPx,
       let ctx = CGContext(
           data: nil, width: stageAvatarPx, height: stageAvatarPx, bitsPerComponent: 8, bytesPerRow: 0,
           space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
       ) {
        ctx.interpolationQuality = .high
        ctx.draw(cut, in: CGRect(x: 0, y: 0, width: stageAvatarPx, height: stageAvatarPx))
        if let small = ctx.makeImage() { out = small }
    }
    StageImageCache.shared.put(key, out)
    return out
}

/// 把底部 featherUv 那一段的透明度从 1 线性降到 0（目标图 × 渐变的 alpha，destinationIn）。
private func stageFeathered(_ img: CGImage) -> CGImage? {
    let w = img.width
    let h = img.height
    let space = CGColorSpaceCreateDeviceRGB()
    guard let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { return nil }
    // CGContext 原点在左下：图的底边就是 y = 0
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
    let components: [CGFloat] = [0, 0, 0, 0, 0, 0, 0, 1]
    let locations: [CGFloat] = [0, 1]
    guard let g = CGGradient(colorSpace: space, colorComponents: components, locations: locations, count: 2) else {
        return ctx.makeImage()
    }
    ctx.setBlendMode(.destinationIn)
    let fh = CGFloat(h) * CGFloat(StageMesh.featherUv)
    ctx.drawLinearGradient(g, start: CGPoint(x: 0, y: 0), end: CGPoint(x: 0, y: fh), options: [.drawsAfterEndLocation])
    return ctx.makeImage()
}

/// 立绘缓存（线程安全）。
final class StageImageCache {
    static let shared = StageImageCache()

    private final class Box {
        let image: CGImage

        init(_ image: CGImage) {
            self.image = image
        }
    }

    private let cache = NSCache<NSString, Box>()

    func get(_ key: String) -> CGImage? {
        cache.object(forKey: key as NSString)?.image
    }

    func put(_ key: String, _ image: CGImage) {
        cache.setObject(Box(image), forKey: key as NSString)
    }
}

/// iOS 的动效档：跟随系统「减弱动态效果」。打开时按 Off 处理（安卓：系统关动画 → Off），只画静态立绘。
/// iOS 没有 App 自己的动效设置，所以只有 Full / Off 两档。
func stageMotionMode(reduceMotion: Bool) -> MotionMode {
    reduceMotion ? .off : .full
}

/// 两种颜色按 t 混合（安卓 ui/theme 的 mix）。
func stageMix(_ a: Color, _ b: Color, _ t: Double) -> Color {
    var ar: CGFloat = 0
    var ag: CGFloat = 0
    var ab: CGFloat = 0
    var aa: CGFloat = 0
    var br: CGFloat = 0
    var bg: CGFloat = 0
    var bb: CGFloat = 0
    var ba: CGFloat = 0
    _ = UIColor(a).getRed(&ar, green: &ag, blue: &ab, alpha: &aa)
    _ = UIColor(b).getRed(&br, green: &bg, blue: &bb, alpha: &ba)
    let k = CGFloat(t)
    return Color(
        .sRGB,
        red: Double(ar + (br - ar) * k),
        green: Double(ag + (bg - ag) * k),
        blue: Double(ab + (bb - ab) * k),
        opacity: Double(aa + (ba - aa) * k)
    )
}

/// 情绪的点缀色（伴随条徽章、头像描边；灵境页情绪读数）。电脑端没有专门的情绪配色，按语义从主题色里取（同安卓 companionTint）。
/// 安卓灵境页的「温情」用 sealRed、伴随条用 accentWarm，iOS 调色板都没有，统一用 err（同鸿蒙）。
func stageMoodTint(_ m: AffectiveState, _ p: SoulPalette) -> Color {
    switch m {
    case .idle: return p.textMuted
    case .reasoning: return p.accentSecondary
    case .toolWorking: return p.info
    case .speaking: return p.accentPrimary
    case .success: return p.ok
    case .affection: return p.err
    case .needsApproval: return p.warn
    }
}
