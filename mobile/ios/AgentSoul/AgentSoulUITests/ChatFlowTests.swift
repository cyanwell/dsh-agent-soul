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

    // —— FFI 17 ——

    /// 在输入框里打一句话发出去，等「停止」出现（回合开起来了）。
    @MainActor
    private func sendMessage(_ app: XCUIApplication, _ text: String) {
        // 多行输入框在 iOS 16 上是 TextView，按标识找，不管类型
        let input = byId(app, "chat_input")
        XCTAssertTrue(input.waitForExistence(timeout: 30), "没看到对话输入框")
        input.tap()
        input.typeText(text)
        let send = app.buttons["chat_send"]
        XCTAssertTrue(send.waitForExistence(timeout: 5), "没有发送按钮")
        send.tap()
        XCTAssertTrue(app.buttons["chat_stop"].waitForExistence(timeout: 15), "发出去以后回合没开起来")
    }

    /// -fake-recall：每个用户回合第 1 步推一条主动想起（命中账本 墨:3）。
    /// 等这一轮吐完（chat_stop 消失、历史已重读），线索卡还挂在这一轮的用户消息下面、回复上面——只在 chat_list 里找、比位置
    /// （别处可能也有同样的文字）。点卡打开门牌原文抽屉，抽屉里有门牌指的那段原文（账本第 3 行）。
    @MainActor
    func testRecallCardUnderUserMessageOpensPassage() throws {
        continueAfterFailure = false
        let app = launch(["-fake-recall"])
        let said = "想起测试一下"
        sendMessage(app, said)
        waitGone(app.buttons["chat_stop"], timeout: 30)

        let list = app.scrollViews["chat_list"]
        XCTAssertTrue(list.waitForExistence(timeout: 10), "没看到对话列表")
        // 键盘还开着时列表很矮、停在最底下：先往上翻一下，让这一轮从用户消息到回复都排出来（懒加载列表只建屏幕附近的项）
        list.swipeDown()
        let card = list.descendants(matching: .any).matching(identifier: "recall_card").firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 15), "回合结束、重读历史后，列表里没有线索卡")
        // 等滚动停稳再取位置：三个元素的位置是分开取的，还在滑的话会对不上
        Thread.sleep(forTimeInterval: 1.0)
        let user = list.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "user_bubble", said))
            .firstMatch
        XCTAssertTrue(user.waitForExistence(timeout: 10), "列表里没有这一轮的用户消息")
        // 回复里也带着原话（「收到：<原话>」），按回复的开头找
        let reply = list.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "收到：" + said))
            .firstMatch
        XCTAssertTrue(reply.waitForExistence(timeout: 10), "列表里没有这一轮的回复")
        XCTAssertGreaterThanOrEqual(
            card.frame.minY, user.frame.maxY - 1,
            "线索卡该在用户消息下面：卡 \(card.frame)，用户消息 \(user.frame)"
        )
        XCTAssertLessThanOrEqual(
            card.frame.maxY, reply.frame.minY + 1,
            "线索卡该在回复上面：卡 \(card.frame)，回复 \(reply.frame)"
        )
        XCTAssertTrue(card.label.contains("想起了"), "线索卡上没有「想起了」：\(card.label)")

        card.tap()
        let focus = byId(app, "echo_seg_focus")
        XCTAssertTrue(focus.waitForExistence(timeout: 15), "点线索卡后，门牌抽屉里没有门牌指的那段")
        XCTAssertTrue(focus.label.contains("湖边散步"), "门牌指的那段不是账本第 3 行：\(focus.label)")
        XCTAssertTrue(byId(app, "echo_sheet_ptr").exists, "门牌抽屉里没有显示门牌")
    }

    /// -fake-step-limit：步数上限预设 3 步、这件事要 5 步，回合以 stepLimit 结束。
    /// 横幅写明走了几步，点「继续执行（+80 步）」后回合跑完、横幅消失。
    @MainActor
    func testStepLimitContinue() throws {
        continueAfterFailure = false
        let app = launch(["-fake-step-limit"])
        sendMessage(app, "步数测试")

        let cont = app.buttons["turn_continue"]
        XCTAssertTrue(cont.waitForExistence(timeout: 30), "回合到顶后没出现「继续执行（+80 步）」")
        let banner = byId(app, "step_limit_banner")
        XCTAssertTrue(banner.waitForExistence(timeout: 5), "没有步数到顶横幅")
        // 步数随总线的 turnEnded 补上：只在横幅里找（历史里的 step-limit 事件帧也写着步数）
        let steps = banner.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", "走了 3 步")).firstMatch
        XCTAssertTrue(steps.waitForExistence(timeout: 10), "横幅没写明「走了 3 步」")
        XCTAssertFalse(byId(app, "error_text").exists, "步数到顶不该当错误显示")

        cont.tap()
        waitGone(banner, timeout: 15)
        XCTAssertTrue(
            element(app, containing: "接着上一轮继续").waitForExistence(timeout: 30),
            "继续执行后没看到续上的回复"
        )
        waitGone(app.buttons["chat_stop"], timeout: 30)
        XCTAssertFalse(byId(app, "step_limit_banner").exists, "回合跑完后横幅不该再出现")
        XCTAssertFalse(app.buttons["turn_continue"].exists, "回合跑完后不该还有「继续执行」")
    }
}
