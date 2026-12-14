import ImageIO
import SwiftUI
import UIKit

// 对话页的图片（G06）：贴图附件的预处理和缩略图、历史帧里的图（按需用 frameImage 取）、看大图。
// 解码一律放后台线程，按尺寸采样，不把原图整张解进内存（同安卓 Thumb / 灯箱）。

/// 选好、还没发出去的一张图。
struct ChatAttachment: Identifiable {
    let id = UUID()
    let attachment: ImageAttachment
    /// 缩略图（后台解好的）；解不出来是 nil。
    let thumb: UIImage?
}

/// 图片预处理：认格式、缩略图、HEIC / 超大图转 JPEG。全是纯函数，在后台线程上调。
enum ChatImagePrep {
    /// 按长边采样解码（ImageIO，不解整张原图）。
    static func downsample(_ data: Data, maxPixel: CGFloat) -> UIImage? {
        let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let source = CGImageSourceCreateWithData(data as CFData, sourceOptions as CFDictionary) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixel,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        return UIImage(cgImage: cg)
    }

    /// 看文件头认格式（引擎只收 png / jpeg / gif / webp）；认不出是 nil（比如 HEIC）。
    static func sniffMime(_ data: Data) -> String? {
        let b = [UInt8](data.prefix(12))
        if b.count >= 4, b[0] == 0x89, b[1] == 0x50, b[2] == 0x4E, b[3] == 0x47 { return "image/png" }
        if b.count >= 3, b[0] == 0xFF, b[1] == 0xD8, b[2] == 0xFF { return "image/jpeg" }
        if b.count >= 4, b[0] == 0x47, b[1] == 0x49, b[2] == 0x46, b[3] == 0x38 { return "image/gif" }
        if b.count >= 12, b[0] == 0x52, b[1] == 0x49, b[2] == 0x46, b[3] == 0x46,
           b[8] == 0x57, b[9] == 0x45, b[10] == 0x42, b[11] == 0x50 {
            return "image/webp"
        }
        return nil
    }

    /// 相册里选的一张图 → 附件。格式认得、不超过 4MB 就原样发；HEIC 或太大就转 JPEG（长边先 2048，还大再缩）。
    /// 解不出来返回 nil。
    static func prepare(_ data: Data) -> ChatAttachment? {
        let thumb = downsample(data, maxPixel: 174)
        if let mime = sniffMime(data), data.count <= ImageLimits.maxBytes {
            return ChatAttachment(attachment: ImageAttachment(data: data, mime: mime), thumb: thumb)
        }
        let steps: [(CGFloat, CGFloat)] = [(2048, 0.85), (1600, 0.75), (1200, 0.6)]
        for (edge, quality) in steps {
            guard let image = downsample(data, maxPixel: edge),
                  let jpeg = image.jpegData(compressionQuality: quality) else { return nil }
            if jpeg.count <= ImageLimits.maxBytes {
                return ChatAttachment(attachment: ImageAttachment(data: jpeg, mime: "image/jpeg"), thumb: thumb ?? image)
            }
        }
        return nil
    }
}

/// 历史帧里的图：缩略图按「会话#帧#第几张」缓存。
enum ChatImageCache {
    private static let thumbs: NSCache<NSString, UIImage> = {
        let c = NSCache<NSString, UIImage>()
        c.countLimit = 200
        return c
    }()

    static func thumbnail(engine: EngineApi, sessionId: String, seq: UInt64, index: Int) async -> UIImage? {
        let key = "\(sessionId)#\(seq)#\(index)" as NSString
        if let hit = thumbs.object(forKey: key) { return hit }
        guard let stored = try? await engine.frameImage(sessionId: sessionId, seq: seq, index: UInt32(index)) else { return nil }
        let data = stored.data
        let image = await Task.detached(priority: .utility) { ChatImagePrep.downsample(data, maxPixel: 174) }.value
        if let img = image { thumbs.setObject(img, forKey: key) }
        return image
    }

    /// 看大图：长边不超过 2048。
    static func full(engine: EngineApi, sessionId: String, seq: UInt64, index: Int) async throws -> UIImage? {
        let stored = try await engine.frameImage(sessionId: sessionId, seq: seq, index: UInt32(index))
        let data = stored.data
        return await Task.detached(priority: .userInitiated) { ChatImagePrep.downsample(data, maxPixel: 2048) }.value
    }
}

/// 列表里取图用：哪个引擎、哪个会话。
struct FrameImageSource {
    let engine: EngineApi
    let sessionId: String
}

/// 点开看的那一张。
struct ViewedImage: Identifiable, Equatable {
    let sessionId: String
    let seq: UInt64
    let index: Int
    var id: String { "\(sessionId)#\(seq)#\(index)" }
}

/// 输入框上方的附件条：缩略图 58pt，右上角去掉。
struct ChatAttachmentStrip: View {
    @Environment(\.palette) private var p
    let images: [ChatAttachment]
    let onRemove: (UUID) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                ForEach(images) { img in
                    ZStack(alignment: .topTrailing) {
                        Group {
                            if let t = img.thumb {
                                Image(uiImage: t)
                                    .resizable()
                                    .scaledToFill()
                            } else {
                                Text("图片")
                                    .font(.caption2)
                                    .foregroundStyle(p.textMuted)
                            }
                        }
                        .frame(width: 58, height: 58)
                        .background(p.surface2)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        .overlay {
                            RoundedRectangle(cornerRadius: 8).stroke(p.hairline, lineWidth: 1)
                        }
                        Button {
                            onRemove(img.id)
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 18))
                                .foregroundStyle(p.err)
                                .background(Circle().fill(p.surface1))
                        }
                        .buttonStyle(.plain)
                        .offset(x: 6, y: -6)
                        .accessibilityLabel("去掉这张图")
                        .accessibilityIdentifier("chat_attachment_remove")
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 10)
            .padding(.bottom, 2)
        }
        .accessibilityIdentifier("chat_attachments")
    }
}

/// 历史里用户帧带的图：一排缩略图，点开看大图。
struct ChatFrameImages: View {
    let source: FrameImageSource
    let seq: UInt64
    let count: Int
    let onTap: (Int) -> Void

    var body: some View {
        HStack(spacing: 6) {
            ForEach(0..<max(0, count), id: \.self) { i in
                Button {
                    onTap(i)
                } label: {
                    ChatFrameThumb(source: source, seq: seq, index: i)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("第 \(i + 1) 张图")
                .accessibilityIdentifier("frame_image")
            }
        }
    }
}

/// 一张历史图的缩略图：出现在屏幕上才去取（列表是懒加载的）。
struct ChatFrameThumb: View {
    @Environment(\.palette) private var p
    let source: FrameImageSource
    let seq: UInt64
    let index: Int
    @State private var image: UIImage? = nil

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 8).fill(p.surface2)
            if let img = image {
                Image(uiImage: img)
                    .resizable()
                    .scaledToFill()
            } else {
                Text("图 \(index + 1)")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
        .frame(width: 58, height: 58)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8).stroke(p.hairline, lineWidth: 1)
        }
        .task(id: "\(source.sessionId)#\(seq)#\(index)") {
            image = await ChatImageCache.thumbnail(engine: source.engine, sessionId: source.sessionId, seq: seq, index: index)
        }
    }
}

/// 看大图（原图按需取，解码在后台）。
@MainActor
struct ChatImageViewer: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let engine: EngineApi
    let target: ViewedImage
    @State private var image: UIImage? = nil
    @State private var failure: String? = nil

    var body: some View {
        NavigationStack {
            Group {
                if let img = image {
                    Image(uiImage: img)
                        .resizable()
                        .scaledToFit()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .accessibilityLabel("图片原图")
                        .accessibilityIdentifier("image_viewer_image")
                } else if let f = failure {
                    Text(f)
                        .font(.footnote)
                        .foregroundStyle(p.err)
                        .padding()
                } else {
                    ProgressView("读取中……")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(p.surface0.ignoresSafeArea())
            .navigationTitle("第 \(target.index + 1) 张")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("关闭") { dismiss() }
                        .accessibilityIdentifier("image_viewer_close")
                }
            }
        }
        .task {
            do {
                let img = try await ChatImageCache.full(engine: engine, sessionId: target.sessionId, seq: target.seq, index: target.index)
                if let i = img {
                    image = i
                } else {
                    failure = "这张图解不出来"
                }
            } catch {
                failure = describeError(error)
            }
        }
    }
}
