import Combine
import SpriteKit
import SwiftUI
import UIKit
import simd

/*
 * 灵境舞台（照安卓 ui/stage/SoulStage.kt 的单图路径；鲸歌 MicroRig 分层立绘是第二期，本期鲸歌主题也画单图）。
 *
 * 渲染：SwiftUI 的 SpriteView 包一个 SKScene（SoulStageScene），立绘是一个 SKSpriteNode，每帧给它设
 * SKWarpGeometryGrid(columns: 12, rows: 16)（安卓 Canvas.drawBitmapMesh 的 12×16 网格）。
 * - 摆放：StageMesh.fit（等比缩放、水平居中、脚底贴底）。场景 scaleMode = .resizeFill，场景坐标就是视图的点，原点在左下、y 向上；
 *   精灵 anchorPoint = (0, 0)，放在 (fit.left, 视图高 − fit.top − fit.height)。
 * - 网格：warp 的顶点是精灵自己的 0..1 坐标，原点在左下。第 r 行（r = 0 是底边）对应 y = r / 16，立绘坐标 v = 1 − y（向下）。
 *   StageMesh.displace 给的位移是立绘像素、y 向下，换算：x' = u + dx / 图宽，y' = y − dy / 图高。
 * - 底部羽化：读图时把最下面 8.5% 的透明度烤进贴图（StageImages.swift loadStageTextureImage），不用遮罩节点、不用着色器。
 * - 红晕：两个 SKSpriteNode，贴一张预先画好的径向渐变（颜色 (251, 113, 133)），横向椭圆（竖向压扁到 0.62），位置跟着网格走。
 *
 * 动作和表情（照安卓）：小动作、情绪点头、红晕交给 StageMotionPlayer；每帧 StageMood.tick() 再取 modulation()。
 * 视线：长按跟手时以手指为准；否则是情绪导演的视线偏置加小动作的视线，指数平滑（1 − e^(−6·dt)）。
 *
 * 手势：按住不动超过 0.5 秒（UILongPressGestureRecognizer 的默认时长）才开始跟手，松手回正；判定前滑出 10pt 就放弃（当作在滑页面）。
 * 判定前松手、没滑出阈值算单击：StageTapState.tap 判热点和连击，演反应、说台词（台词交给 onWhisper）。
 *
 * 帧率和省电：
 * - SpriteView preferredFramesPerSecond = 30；两次推进至少隔 0.030 秒（安卓 FRAME_MIN_DT）。
 * - 动效 Off（系统打开「减弱动态效果」，或调用方给 motionScale = 0）：画静态立绘（不设网格形变），不逐帧推进，
 *   shouldRender 只在有变化（换图、换尺寸、换档）时放行一帧。单击照样出台词，不演动作、不脸红、不跟手。
 * - 不可见（onDisappear）或 App 不在前台（scenePhase != .active）：SpriteView isPaused = true，场景自己也冻住（frozen）。
 *
 * 和安卓不一样的地方：
 * - 没有 MicroRig（第二期），所以也没有 StageRigDriver / 口型；StageSay.voiced 只在有嘴的演员上有用，这里忽略。
 * - 参数多一个 compact：伴随条的小舞台用，推镜到上半身（CompanionPolicy.bustZoom，同安卓 Modifier.bustFraming）。
 */

/// 舞台的 SpriteKit 场景。只在主线程用（SKNode 继承 UIResponder，本身就是主线程隔离的）。
final class SoulStageScene: SKScene {
    /// 两次推进之间至少隔多久（约 30 帧/秒，安卓 FRAME_MIN_DT）。
    private static let frameMinDt: Double = 0.030
    /// 按住多久开始跟手（秒）。
    private static let longPressSec: Double = 0.5
    /// 判定前手指挪出这么远（pt）就当作在滑页面。
    private static let touchSlop: CGFloat = 10
    /// 腮红中心的不透明度上限（安卓 BLUSH_PEAK_ALPHA）。
    private static let blushPeakAlpha: Double = 0.45
    /// 腮红竖向压扁到 0.62（安卓 BLUSH_SQUASH）。
    private static let blushSquash: Double = 0.62

    /// 不带形变时网格的顶点（0..1，原点左下）。
    private static let sourcePositions: [SIMD2<Float>] = {
        var out: [SIMD2<Float>] = []
        out.reserveCapacity((StageMesh.gridCols + 1) * (StageMesh.gridRows + 1))
        for r in 0...StageMesh.gridRows {
            for c in 0...StageMesh.gridCols {
                out.append(SIMD2<Float>(Float(c) / Float(StageMesh.gridCols), Float(r) / Float(StageMesh.gridRows)))
            }
        }
        return out
    }()

    // —— 外面（SoulStageView）推进来的配置 ——

    /// 轻语出口：(台词, 停留毫秒)。
    var onWhisper: ((String, Int) -> Void)? = nil
    /// false 时导演指令的台词不往外交（对话页伴随条自己收指令里的轻语）。
    var cueWhispers = true
    /// 不在屏上 / App 不在前台：不推进、不画。
    var frozen = false {
        didSet {
            if frozen != oldValue {
                lastTime = nil
                dirty = true
                if frozen { endTouch() }
            }
        }
    }

    private(set) var theme: SoulThemeId = .default
    private var loadedTheme: SoulThemeId? = nil
    private var motionScale: Double = 1

    // —— 台上 ——

    private let sprite = SKSpriteNode()
    private let cheekL = SKSpriteNode()
    private let cheekR = SKSpriteNode()
    private var imgW: Double = 0
    private var imgH: Double = 0
    private var asset = ""
    private var fitScale: Double = 0
    private var loadSerial = 0

    // —— 动作、情绪 ——

    private let player = StageMotionPlayer()
    /// 点按计数跟着主题走（电脑端换主题会换舞台演员，热点计数从头来）。
    private var taps = StageTapState()
    private var breathPhase: Double = 0
    private var gazeX: Double = 0
    private var gazeY: Double = 0
    /// 长按跟手时的视线目标（-1..1，+y 向上）；nil 表示没在跟手。
    private var finger: StageOffset? = nil
    private var overlay = StageMeshOverlay.zero
    private var blush: Double = 0
    private var lastTime: TimeInterval? = nil
    /// 静态（Off）时有变化要重画一帧。
    private var dirty = true
    private var subscriptions = Set<AnyCancellable>()
    /// 摸头连击的三句是接着说的：新的一串顶掉没说完的旧串。
    private var lineTask: Task<Void, Never>? = nil

    // —— 手势 ——

    private var touch: UITouch? = nil
    private var touchStart: CGPoint = .zero
    private var touchAt: TimeInterval = 0
    /// 判定前滑出阈值：这一次按压不跟手、也不算单击。
    private var touchGaveUp = false
    private var tracking = false
    private var pressTask: Task<Void, Never>? = nil

    override init(size: CGSize) {
        super.init(size: size)
        scaleMode = .resizeFill
        backgroundColor = .clear
        anchorPoint = .zero
        sprite.anchorPoint = .zero
        sprite.isHidden = true
        addChild(sprite)
        let tex = SKTexture(image: stageBlushImage)
        for c in [cheekL, cheekR] {
            c.texture = tex
            c.isHidden = true
            c.zPosition = 1
            addChild(c)
        }
        subscribe()
    }

    required init?(coder aDecoder: NSCoder) {
        return nil
    }

    /// 情绪指令：演动作、说一句（电脑端 main.rs:8213-8223）；回到待机：情绪带来的小动作、红晕收掉（点按的反应照常演完）。
    /// StageMood 在调用方的线程上发事件，这里切回主线程。没有回放：舞台不在时发的指令收不到，也不需要补。
    private func subscribe() {
        StageMood.cues
            .receive(on: DispatchQueue.main)
            .sink { [weak self] cue in self?.onCue(cue) }
            .store(in: &subscriptions)
        StageMood.state
            .receive(on: DispatchQueue.main)
            .sink { [weak self] s in self?.onState(s) }
            .store(in: &subscriptions)
    }

    private func onCue(_ cue: StageCue) {
        // 电脑端 set_action 会停掉正在跑的编舞（live2d.rs:1011-1016）：摸头连击说到一半也停
        cancelLines()
        if motionScale > 0 {
            player.play(motionId: cue.motion, fromCue: true)
            if cue.action == .alert { player.play(kind: .shake, fromCue: true) }
        }
        if cueWhispers, let line = StageLines.forCue(cue: cue, theme: theme, ttsSpeaking: StageMood.ttsSpeaking.value) {
            say(line.text, holdMs: line.holdMs)
        }
    }

    private func onState(_ s: AffectiveState) {
        if s == .idle { player.settle() }
    }

    // —— 配置 ——

    /// 换主题（重读立绘、点按计数清零）、换动效档（关成 Off 时正在演的全清掉）。
    func configure(theme t: SoulThemeId, motionScale s: Double) {
        if loadedTheme != t {
            loadedTheme = t
            theme = t
            taps = StageTapState()
            load(t)
        }
        let scale = stageClamp(s, 0, 1)
        if scale != motionScale {
            motionScale = scale
            if scale == 0 {
                player.clear()
                finger = nil
                endTouch()
            }
            lastTime = nil
            dirty = true
        }
    }

    /// SpriteView 的 shouldRender：动着的时候每帧都画；静态时只在有变化时画一帧。
    func wantsRender() -> Bool {
        !frozen && (motionScale > 0 || dirty)
    }

    private func load(_ t: SoulThemeId) {
        loadSerial += 1
        let serial = loadSerial
        let name = stageAssetFor(theme: t)
        lineTask?.cancel()
        Task<Void, Never> { [weak self] in
            let img = await Task.detached(priority: .userInitiated) { loadStageTextureImage(name) }.value
            guard let self = self, self.loadSerial == serial else { return }
            self.apply(img, asset: name)
        }
    }

    private func apply(_ img: CGImage?, asset name: String) {
        guard let img = img else {
            sprite.isHidden = true
            cheekL.isHidden = true
            cheekR.isHidden = true
            imgW = 0
            imgH = 0
            asset = ""
            dirty = true
            return
        }
        let tex = SKTexture(cgImage: img)
        tex.filteringMode = .linear
        sprite.texture = tex
        imgW = Double(img.width)
        imgH = Double(img.height)
        asset = name
        sprite.isHidden = false
        layoutArt()
    }

    override func didChangeSize(_ oldSize: CGSize) {
        super.didChangeSize(oldSize)
        layoutArt()
    }

    /// 按当前场景大小摆立绘（等比、水平居中、脚底贴底）。
    private func layoutArt() {
        dirty = true
        guard imgW > 0, imgH > 0, size.width > 1, size.height > 1 else { return }
        let fit = StageMesh.fit(viewW: Double(size.width), viewH: Double(size.height), imgW: imgW, imgH: imgH)
        fitScale = fit.scale
        sprite.size = CGSize(width: fit.width, height: fit.height)
        // SpriteKit 的 y 向上：精灵左下角的 y = 视图高 − 立绘顶边 − 立绘高（脚底贴底时就是 0）
        sprite.position = CGPoint(x: fit.left, y: Double(size.height) - fit.top - fit.height)
        renderFrame()
    }

    // —— 每帧 ——

    override func update(_ currentTime: TimeInterval) {
        if frozen {
            lastTime = nil
            return
        }
        if motionScale <= 0 {
            lastTime = nil
            if dirty {
                renderFrame()
                dirty = false
            }
            return
        }
        guard let last = lastTime else {
            lastTime = currentTime
            renderFrame()
            dirty = false
            return
        }
        let raw = currentTime - last
        if raw < SoulStageScene.frameMinDt { return }
        lastTime = currentTime
        let dt = stageClamp(raw, 0, 0.1)
        StageMood.tick()
        let target = StageMood.modulation()
        let tau = 2 * Double.pi
        breathPhase = (breathPhase + (tau / StageMesh.breathPeriodSec) * dt).truncatingRemainder(dividingBy: tau)
        let f = player.step(dt: dt, target: target, cw: max(imgW, 1), ch: max(imgH, 1), scale: motionScale)
        // 视线目标：跟手时以手指为准；否则是情绪导演的视线偏置加小动作的视线（电脑端 gaze_xy + gaze_bias）
        let goalX = finger?.x ?? stageClamp(f.gazeX, -1, 1)
        let goalY = finger?.y ?? stageClamp(f.gazeY, -1, 1)
        // 追视点指数平滑（电脑端 gaze_smooth 同一思路）
        let k = 1 - exp(-6 * dt)
        gazeX += (goalX - gazeX) * k
        gazeY += (goalY - gazeY) * k
        overlay = f.overlay
        blush = f.blush
        renderFrame()
        dirty = false
    }

    /// 把当前的呼吸、视线、叠加位移、红晕画到节点上。Off 时立绘不变形、不脸红。
    private func renderFrame() {
        guard imgW > 0, imgH > 0, !sprite.isHidden, fitScale > 0 else { return }
        let s = motionScale
        if s <= 0 {
            sprite.warpGeometry = nil
            cheekL.isHidden = true
            cheekR.isHidden = true
            return
        }
        let cols = StageMesh.gridCols
        let rows = StageMesh.gridRows
        var dst: [SIMD2<Float>] = []
        dst.reserveCapacity((cols + 1) * (rows + 1))
        for r in 0...rows {
            // y：网格自己的坐标，0 是底边；v：立绘归一化坐标，向下
            let y = Double(r) / Double(rows)
            let v = 1 - y
            for c in 0...cols {
                let u = Double(c) / Double(cols)
                let d = StageMesh.displace(
                    u: u, v: v, cw: imgW, ch: imgH, breathPhase: breathPhase,
                    gazeX: gazeX, gazeY: gazeY, scale: s, overlay: overlay
                )
                dst.append(SIMD2<Float>(Float(u + d.x / imgW), Float(y - d.y / imgH)))
            }
        }
        sprite.warpGeometry = SKWarpGeometryGrid(
            columns: cols, rows: rows,
            sourcePositions: SoulStageScene.sourcePositions, destinationPositions: dst
        )
        renderBlush(s)
    }

    /// 两颊红晕：柔和的径向渐变圆点，横向压扁；位置跟着网格走（电脑端 live2d.rs:2601-2614，alpha = blush × 峰值）。
    private func renderBlush(_ s: Double) {
        guard blush > 0.01, let cheeks = stageCheeksFor(asset) else {
            cheekL.isHidden = true
            cheekR.isHidden = true
            return
        }
        let radius = cheeks.radius * imgW * fitScale
        let a = stageClamp(SoulStageScene.blushPeakAlpha * blush, 0, 1)
        let baseX = Double(sprite.position.x)
        let topY = Double(sprite.position.y) + Double(sprite.size.height)
        let spots: [(SKSpriteNode, Double, Double)] = [(cheekL, cheeks.lu, cheeks.lv), (cheekR, cheeks.ru, cheeks.rv)]
        for (node, u, v) in spots {
            let d = StageMesh.displace(
                u: u, v: v, cw: imgW, ch: imgH, breathPhase: breathPhase,
                gazeX: gazeX, gazeY: gazeY, scale: s, overlay: overlay
            )
            node.position = CGPoint(x: baseX + (u * imgW + d.x) * fitScale, y: topY - (v * imgH + d.y) * fitScale)
            node.size = CGSize(width: radius * 2, height: radius * 2 * SoulStageScene.blushSquash)
            node.alpha = CGFloat(a)
            node.isHidden = false
        }
    }

    // —— 台词 ——

    /// 说一句：交给气泡。
    private func say(_ text: String, holdMs: Int) {
        onWhisper?(text, holdMs)
    }

    private func cancelLines() {
        lineTask?.cancel()
        lineTask = nil
    }

    /// 说一句或一串（摸头连击是三句接着出）；新的顶掉没说完的旧串，和电脑端 speak() 覆盖上一句一样。
    private func speak(_ lines: [StageTapLine]) {
        cancelLines()
        if onWhisper == nil || lines.isEmpty { return }
        if lines.count == 1 && lines[0].atSec <= 0 {
            say(lines[0].text, holdMs: stageWhisperHoldMs(lines[0].text))
            return
        }
        lineTask = Task<Void, Never> { [weak self] in
            var at: Double = 0
            for l in lines {
                if l.atSec > at {
                    try? await Task.sleep(nanoseconds: UInt64((l.atSec - at) * 1_000_000_000))
                    if Task.isCancelled { return }
                    at = l.atSec
                }
                self?.say(l.text, holdMs: stageWhisperHoldMs(l.text))
            }
        }
    }

    // —— 点按 ——

    /// 单击立绘归一化坐标 (nx, ny)（电脑端 live2d.rs:2973-3042）。动效关闭时只说话。
    private func react(_ nx: Double, _ ny: Double) {
        guard let r = taps.tap(nx: nx, ny: ny, theme: theme) else { return }
        if motionScale > 0 {
            for m in r.motions { player.play(motionId: m, dir: r.dir) }
            player.blush(r.blushSec)
        }
        speak(r.lines)
    }

    /// 读屏时点不准头部：双击舞台就当摸头（无障碍动作「摸摸头」）。
    func patHead() {
        let head = StageTaps.headCenter(theme: theme)
        react(head.x, head.y)
    }

    /// 场景坐标（y 向上）→ 视图坐标（y 向下，和 StageTaps.toPortraitUv 一致）。
    private func viewPoint(_ t: UITouch) -> CGPoint {
        let p = t.location(in: self)
        return CGPoint(x: p.x, y: size.height - p.y)
    }

    private func aim(_ p: CGPoint) {
        let w = Double(max(size.width, 1))
        let h = Double(max(size.height, 1))
        finger = StageOffset(
            stageClamp((Double(p.x) / w) * 2 - 1, -1, 1),
            -stageClamp((Double(p.y) / h) * 2 - 1, -1, 1)
        )
    }

    private func endTouch() {
        pressTask?.cancel()
        pressTask = nil
        touch = nil
        tracking = false
        touchGaveUp = false
        finger = nil
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard touch == nil, let t = touches.first else { return }
        touch = t
        touchStart = viewPoint(t)
        touchAt = ProcessInfo.processInfo.systemUptime
        touchGaveUp = false
        tracking = false
        pressTask?.cancel()
        // 按住不动过了长按时间：开始跟手，直到松手（动效关闭时不跟手）
        pressTask = Task<Void, Never> { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(SoulStageScene.longPressSec * 1_000_000_000))
            if Task.isCancelled { return }
            self?.beginTracking()
        }
    }

    /// 长按到点：这次按压还在（松手、取消时 pressTask 已被取消）。
    private func beginTracking() {
        guard let t = touch, !touchGaveUp, motionScale > 0, !frozen else { return }
        tracking = true
        aim(viewPoint(t))
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touch, touches.contains(t) else { return }
        let p = viewPoint(t)
        if tracking {
            aim(p)
            return
        }
        if hypot(p.x - touchStart.x, p.y - touchStart.y) > SoulStageScene.touchSlop {
            // 一开始就滑动的当作翻页面，不转向，也不算单击
            touchGaveUp = true
            pressTask?.cancel()
            pressTask = nil
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touch, touches.contains(t) else { return }
        let p = viewPoint(t)
        let quick = ProcessInfo.processInfo.systemUptime - touchAt < SoulStageScene.longPressSec
        let still = hypot(p.x - touchStart.x, p.y - touchStart.y) <= SoulStageScene.touchSlop
        let isTap = !tracking && !touchGaveUp && quick && still
        endTouch()
        guard isTap, imgW > 0, imgH > 0 else { return }
        // 换回立绘显示区里的 0..1 坐标（按位图；网格当下的位移忽略）
        if let uv = StageTaps.toPortraitUv(
            x: Double(p.x), y: Double(p.y),
            viewW: Double(size.width), viewH: Double(size.height), imgW: imgW, imgH: imgH
        ) {
            react(uv.x, uv.y)
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touch, touches.contains(t) else { return }
        endTouch()
    }
}

/// 场景的持有者：@StateObject 只建一次，SwiftUI 重画时场景不换。
@MainActor
final class SoulStageHolder: ObservableObject {
    let scene: SoulStageScene

    init() {
        scene = SoulStageScene(size: CGSize(width: 1, height: 1))
    }
}

/// 灵境舞台视图（安卓 SoulStage(modifier, themeId, motionScale, onWhisper, cueWhispers)）。
/// - themeId：主题 id（SoulPalette.id），用 StageTaps.themeOf 换成 SoulThemeId；
/// - motionScale：1 = Full，0.35 = Reduced，0 = Off（静态立绘）；系统打开「减弱动态效果」时也按 0 画；
/// - onWhisper：轻语出口 (台词, 停留毫秒)；
/// - cueWhispers：false 时导演指令的台词不往外交（伴随条自己收）；
/// - compact：伴随条的小舞台，推镜到上半身（CompanionPolicy.bustZoom）。
@MainActor
struct SoulStageView: View {
    let themeId: String
    var motionScale: Double
    var onWhisper: ((String, Int) -> Void)?
    var cueWhispers: Bool
    var compact: Bool

    @StateObject private var holder: SoulStageHolder
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var visible = false

    init(
        themeId: String,
        motionScale: Double = 1,
        onWhisper: ((String, Int) -> Void)? = nil,
        cueWhispers: Bool = true,
        compact: Bool = false
    ) {
        self.themeId = themeId
        self.motionScale = motionScale
        self.onWhisper = onWhisper
        self.cueWhispers = cueWhispers
        self.compact = compact
        _holder = StateObject(wrappedValue: SoulStageHolder())
    }

    /// 真正交给场景的动效系数：系统减弱动态效果时静止。
    private var effectiveScale: Double {
        reduceMotion ? 0 : stageClamp(motionScale, 0, 1)
    }

    private var paused: Bool {
        !visible || scenePhase != .active
    }

    var body: some View {
        let scene = holder.scene
        GeometryReader { geo in
            let box = geo.size
            // 推镜到上半身：画布按容器高的 bustZoom 倍、宽度至少是画布高的 0.8 倍，水平居中、顶端对齐，多出来的（腿脚）裁掉
            let h: CGFloat = compact ? box.height * CGFloat(CompanionPolicy.bustZoom) : box.height
            let w = compact ? max(box.width, h * 0.8) : box.width
            SpriteView(
                scene: scene,
                isPaused: paused,
                preferredFramesPerSecond: 30,
                options: [.allowsTransparency],
                debugOptions: [],
                shouldRender: { _ in scene.wantsRender() }
            )
            .frame(width: max(w, 1), height: max(h, 1))
            .position(x: box.width / 2, y: h / 2)
        }
        .clipped()
        .onAppear {
            visible = true
            push(visibleNow: true)
        }
        .onDisappear {
            visible = false
            holder.scene.frozen = true
        }
        .onChange(of: themeId) { _ in push() }
        .onChange(of: motionScale) { _ in push() }
        .onChange(of: reduceMotion) { _ in push() }
        .onChange(of: cueWhispers) { _ in push() }
        .onChange(of: scenePhase) { _ in push() }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("灵境角色立绘，轻点头部或脸颊互动")
        .accessibilityAddTraits(.isImage)
        .accessibilityAction(named: "摸摸头") { holder.scene.patHead() }
        .accessibilityIdentifier("soul_stage")
    }

    /// 把参数推给场景（不在 body 里改场景）。visibleNow：onAppear 里刚改的 visible 还没生效时由调用方直接给。
    private func push(visibleNow: Bool? = nil) {
        let s = holder.scene
        s.onWhisper = onWhisper
        s.cueWhispers = cueWhispers
        s.configure(theme: StageTaps.themeOf(themeId), motionScale: effectiveScale)
        let shown = visibleNow ?? visible
        s.frozen = !shown || scenePhase != .active
    }
}

/// 两颊红晕：左右脸颊中心（立绘归一化坐标）和半径（占立绘宽度）。对着三张立绘放大看出来的（同安卓 cheeksFor）。
struct StageCheekSpots {
    let lu: Double
    let lv: Double
    let ru: Double
    let rv: Double
    let radius: Double
}

func stageCheeksFor(_ asset: String) -> StageCheekSpots? {
    switch asset {
    // 768×1024：左颊 (336, 171)、右颊 (389, 157)；头往右上歪，两颊不等高
    case "stage/abyssal-biolume.png": return StageCheekSpots(lu: 0.437, lv: 0.167, ru: 0.507, rv: 0.153, radius: 0.020)
    // 583×1280：左颊 (250, 212)、右颊 (325, 212)
    case "stage/gemini-starcat.png": return StageCheekSpots(lu: 0.429, lv: 0.166, ru: 0.557, rv: 0.166, radius: 0.030)
    // 896×1200：左颊 (366, 236)、右颊 (434, 216)
    case "stage/p3r-deepseek-whale.png": return StageCheekSpots(lu: 0.408, lv: 0.197, ru: 0.484, rv: 0.180, radius: 0.018)
    default: return nil
    }
}

/// 腮红贴图：颜色 (251, 113, 133) 的径向渐变，中心 alpha 1、0.55 处 0.55、边缘 0（安卓 Brush.radialGradient 的三个色标），
/// 节点上再乘 BLUSH_PEAK_ALPHA × 红晕强度。
private let stageBlushImage: UIImage = {
    let side: CGFloat = 128
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = false
    let renderer = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format)
    return renderer.image { ctx in
        let space = CGColorSpaceCreateDeviceRGB()
        let r: CGFloat = 251.0 / 255.0
        let g: CGFloat = 113.0 / 255.0
        let b: CGFloat = 133.0 / 255.0
        let components: [CGFloat] = [r, g, b, 1, r, g, b, 0.55, r, g, b, 0]
        let locations: [CGFloat] = [0, 0.55, 1]
        guard let grad = CGGradient(colorSpace: space, colorComponents: components, locations: locations, count: 3) else { return }
        let c = CGPoint(x: side / 2, y: side / 2)
        ctx.cgContext.drawRadialGradient(grad, startCenter: c, startRadius: 0, endCenter: c, endRadius: side / 2, options: [])
    }
}()
