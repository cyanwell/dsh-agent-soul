import XCTest

/// 对话页第二阶段的 UI 测试：续跑横幅、结果不明、加载更早、贴图门禁、接回后回答挂起的提问、Markdown 代码块、换气。
/// 都用假引擎（-ui-testing -onboarded）加 -fake-* 场景，场景见 FakeEngine.swift 顶部的 FakeOptions。
final class ChatFlowTests: XCTestCase {

    @MainActor
    private func launch(_ extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"] + extra
        app.launch()
        return app
    }

    /// label 里含某段文字的元素，不管类型（合并过的气泡、多行文本在不同系统上类型不一样）。
    @MainActor
    private func element(_ app: XCUIApplication, containing text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    /// 按标识找，不管类型（横幅、门禁是容器）。
    @MainActor
    private func byId(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    @MainActor
    private func waitGone(_ element: XCUIElement, timeout: TimeInterval) {
        expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: element)
        waitForExpectations(timeout: timeout)
    }

    /// -fake-interrupted：开局有被中断的回合，顶部是续跑横幅；点「续跑」后续跑的回合照常显示，横幅消失。
    @MainActor
    func testInterruptedBannerResumes() throws {
        continueAfterFailure = false
        let app = launch(["-fake-interrupted"])
        let banner = byId(app, "resume_banner")
        XCTAssertTrue(banner.waitForExistence(timeout: 30), "没看到续跑横幅")
        XCTAssertTrue(element(app, containing: "上一个回合被中断了").exists, "横幅没写「上一个回合被中断了」")
        let resume = app.buttons["resume_button"]
        XCTAssertTrue(resume.exists, "横幅上没有「续跑」")
        XCTAssertTrue(app.buttons["abandon_button"].exists, "横幅上没有「放弃」")
        resume.tap()
        XCTAssertTrue(
            element(app, containing: "接着上次没做完的继续").waitForExistence(timeout: 30),
            "续跑后没看到续跑回合的回复"
        )
        waitGone(banner, timeout: 15)
    }

    /// -fake-unconfirmed：结果不明要写清楚「续跑可能重复执行」；点「放弃」后横幅消失，不重发。
    @MainActor
    func testUnconfirmedBannerWarnsAndAbandons() throws {
        continueAfterFailure = false
        let app = launch(["-fake-unconfirmed"])
        let banner = byId(app, "resume_banner")
        XCTAssertTrue(banner.waitForExistence(timeout: 30), "没看到结果不明的横幅")
        XCTAssertTrue(element(app, containing: "上一次请求发出后结果不明").exists, "横幅没写「上一次请求发出后结果不明」")
        XCTAssertTrue(element(app, containing: "续跑可能重复执行").exists, "横幅没提醒「续跑可能重复执行」")
        let abandon = app.buttons["abandon_button"]
        XCTAssertTrue(abandon.exists, "横幅上没有「放弃」")
        abandon.tap()
        waitGone(banner, timeout: 15)
        XCTAssertFalse(app.buttons["chat_stop"].exists, "放弃后不该开回合")
    }

    /// -fake-history：320 帧的会话先显示最近 100 帧；翻到顶点「加载更早」，原来最上面那条还在屏幕上，再往上能看到新翻出来的帧。
    @MainActor
    func testLoadEarlierKeepsPosition() throws {
        continueAfterFailure = false
        let app = launch(["-fake-history"])
        let list = app.scrollViews["chat_list"]
        XCTAssertTrue(list.waitForExistence(timeout: 30), "没看到对话列表")
        XCTAssertTrue(element(app, containing: "第 160 答").waitForExistence(timeout: 30), "打开时没停在最新一条")
        let earlier = app.buttons["chat_load_earlier"]
        var swipes = 0
        while !(earlier.exists && earlier.isHittable) && swipes < 80 {
            list.swipeDown(velocity: .fast)
            swipes += 1
        }
        XCTAssertTrue(earlier.exists && earlier.isHittable, "翻到顶也没看到「加载更早」")
        XCTAssertTrue(earlier.label.contains("100"), "「加载更早」上该写着当前 100 帧，实际是：\(earlier.label)")
        earlier.tap()
        // 位置不跳：加载前最上面那条（第 111 问）还在屏幕上
        let anchor = element(app, containing: "第 111 问")
        XCTAssertTrue(anchor.waitForExistence(timeout: 10), "加载更早后找不到原来最上面那条")
        expectation(for: NSPredicate(format: "hittable == true"), evaluatedWith: anchor)
        waitForExpectations(timeout: 5)
        // 再往上翻一点，能看到新加载的那一页（第 110 答不在最初的 100 帧里）
        list.swipeDown()
        XCTAssertTrue(element(app, containing: "第 110 答").waitForExistence(timeout: 10), "没加载出更早的帧")
    }

    /// -fake-vision-off：模型不收图片时附件入口置灰（标签写明），点了只出视觉门禁和去设置的入口，不打开相册。
    @MainActor
    func testVisionOffGreysAttachment() throws {
        continueAfterFailure = false
        let app = launch(["-fake-vision-off"])
        let attach = app.buttons["chat_attach"]
        XCTAssertTrue(attach.waitForExistence(timeout: 30), "输入区没有附件入口")
        expectation(for: NSPredicate(format: "label CONTAINS %@", "不收图片"), evaluatedWith: attach)
        waitForExpectations(timeout: 15)
        attach.tap()
        XCTAssertTrue(byId(app, "chat_vision_gate").waitForExistence(timeout: 5), "点了置灰的附件入口没看到视觉门禁")
        XCTAssertTrue(element(app, containing: "这个模型不收图片").exists, "门禁没说明这个模型不收图片")
        XCTAssertTrue(app.buttons["chat_vision_gate_open"].exists, "门禁上没有去设置的入口")
    }

    /// -fake-active-turn：开局有个回合停在提问上；打开会话接回后能看到挂起的提问，回答后回合接着跑完。
    @MainActor
    func testAttachAnswersPendingAsk() throws {
        continueAfterFailure = false
        let app = launch(["-fake-active-turn"])
        let option = app.buttons["ask_option_0"]
        XCTAssertTrue(option.waitForExistence(timeout: 30), "接回后没看到挂起的提问")
        option.tap()
        XCTAssertTrue(
            element(app, containing: "你选了「记下来」").waitForExistence(timeout: 30),
            "回答后回合没有接着跑完"
        )
        waitGone(app.buttons["chat_stop"], timeout: 30)
    }

    /// 发一句带 #md 记号的话（假引擎在回复末尾带一段固定的 Markdown），回复里的代码块有「复制代码」按钮，表格也渲染出来。
    @MainActor
    func testMarkdownCodeBlockHasCopyButton() throws {
        continueAfterFailure = false
        let app = launch()
        // 多行输入框在 iOS 16 上是 TextView，按标识找，不管类型。只打一行，避免在 CI 上打换行和反引号不稳
        let input = byId(app, "chat_input")
        XCTAssertTrue(input.waitForExistence(timeout: 30), "没看到对话输入框")
        input.tap()
        input.typeText("#md 演示代码块")
        let send = app.buttons["chat_send"]
        XCTAssertTrue(send.waitForExistence(timeout: 5), "没有发送按钮")
        send.tap()
        XCTAssertTrue(app.buttons["md_copy_code"].waitForExistence(timeout: 30), "代码块没有「复制代码」按钮")
        XCTAssertTrue(byId(app, "md_code_block").exists, "回复里没有渲染出代码块")
        // 表格排在代码块后面：先等这一轮吐完，再找；不在屏幕里（懒加载列表还没建出来）就往上滑一下
        waitGone(app.buttons["chat_stop"], timeout: 30)
        let table = byId(app, "md_table")
        if !table.waitForExistence(timeout: 5) {
            app.swipeUp()
        }
        XCTAssertTrue(table.waitForExistence(timeout: 10), "回复里没有渲染出表格")
    }

    /// -fake-history：水位到了预警，肺活量条上的「换气」先让选方式，按规则整理后说一句结果。
    @MainActor
    func testCompactFromLungBar() throws {
        continueAfterFailure = false
        let app = launch(["-fake-history"])
        let compact = app.buttons["lung_compact"]
        XCTAssertTrue(compact.waitForExistence(timeout: 30), "没有肺活量条上的「换气」")
        XCTAssertTrue(app.buttons["lung_toggle"].exists, "没有肺活量水位条")
        compact.tap()
        let rule = app.buttons["按规则整理（不联网）"]
        XCTAssertTrue(rule.waitForExistence(timeout: 5), "没让选换气方式")
        rule.tap()
        XCTAssertTrue(element(app, containing: "换气完成").waitForExistence(timeout: 15), "换气后没有结果提示")
    }
}
