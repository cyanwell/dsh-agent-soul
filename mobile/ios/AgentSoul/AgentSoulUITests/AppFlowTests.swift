import XCTest

/// 对话页以外的流程（G02 只读横幅、G10 收件箱、G08 账本写一条、G14 导出被拦、O-02 立即心跳、V-13 提示与语音）。
/// 一律用假引擎：启动参数 -ui-testing -onboarded，再加 -fake-* 打开演示场景（见 FakeEngine.swift 顶部的 FakeOptions）。
final class AppFlowTests: XCTestCase {

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    // —— 工具 ——

    /// 按标识找元素，不管类型（多行输入框在 iOS 16 上是 TextView，横幅是合并后的元素）。
    @MainActor
    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    /// 等元素的 label 包含某段文字。
    @MainActor
    private func waitLabel(_ e: XCUIElement, contains text: String, timeout: TimeInterval = 15) -> Bool {
        let p = NSPredicate(format: "label CONTAINS %@", text)
        let exp = XCTNSPredicateExpectation(predicate: p, object: e)
        return XCTWaiter().wait(for: [exp], timeout: timeout) == .completed
    }

    /// 等元素变成可点 / 不可点。
    @MainActor
    private func waitEnabled(_ e: XCUIElement, _ enabled: Bool, timeout: TimeInterval = 10) -> Bool {
        let p = NSPredicate(format: "isEnabled == %@", NSNumber(value: enabled))
        let exp = XCTNSPredicateExpectation(predicate: p, object: e)
        return XCTWaiter().wait(for: [exp], timeout: timeout) == .completed
    }

    @MainActor
    private func openTab(_ app: XCUIApplication, _ title: String) {
        let tab = app.tabBars.buttons[title]
        XCTAssertTrue(tab.waitForExistence(timeout: 30), "底栏没有「\(title)」")
        tab.tap()
    }

    /// 设置页里点进一个入口。
    @MainActor
    private func openSetting(_ app: XCUIApplication, _ id: String) {
        openTab(app, "设置")
        let link = app.buttons[id]
        XCTAssertTrue(link.waitForExistence(timeout: 10), "设置页没有入口 \(id)")
        link.tap()
    }

    // —— G02 只读横幅 ——

    /// -fake-readonly：账本只读。顶部横幅写「账本只读」和怎么办；记忆页的「写一条」置灰并说明。
    @MainActor
    func testReadOnlyBannerLedgerOnly() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-readonly"]
        app.launch()
        let banner = element(app, "readonly_banner")
        XCTAssertTrue(banner.waitForExistence(timeout: 30), "没看到只读横幅")
        XCTAssertTrue(waitLabel(banner, contains: "账本只读"), "横幅没写「账本只读」：\(banner.label)")
        XCTAssertTrue(banner.label.contains("怎么办"), "横幅没写怎么办")
        openTab(app, "记忆")
        XCTAssertTrue(element(app, "ledger_readonly").waitForExistence(timeout: 10), "记忆页没说明账本只读")
        let append = app.buttons["ledger_append"]
        XCTAssertTrue(append.waitForExistence(timeout: 10), "没有「追加」按钮")
        XCTAssertFalse(append.isEnabled, "账本只读时「追加」应该置灰")
    }

    /// -fake-readonly-whole：整体只读。横幅写「整体只读」。
    @MainActor
    func testReadOnlyBannerWhole() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-readonly-whole"]
        app.launch()
        let banner = element(app, "readonly_banner")
        XCTAssertTrue(banner.waitForExistence(timeout: 30), "没看到只读横幅")
        XCTAssertTrue(waitLabel(banner, contains: "整体只读"), "横幅没写「整体只读」：\(banner.label)")
    }

    // —— G10 收件箱 ——

    /// -fake-inbox：两条未读。「事件」页显示未读 2 条；标已读一条后变成 1 条，那条的「标已读」消失。
    @MainActor
    func testInboxUnreadAndAck() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-inbox"]
        app.launch()
        openTab(app, "事件")
        let unread = element(app, "inbox_unread")
        XCTAssertTrue(unread.waitForExistence(timeout: 15), "没看到未读数")
        XCTAssertTrue(waitLabel(unread, contains: "未读 2 条"), "未读数不对：\(unread.label)")
        let ack = app.buttons["inbox_ack_ib_fake_1"]
        XCTAssertTrue(ack.waitForExistence(timeout: 10), "第一条没有「标已读」")
        ack.tap()
        XCTAssertTrue(waitLabel(unread, contains: "未读 1 条"), "标已读后未读数没变：\(unread.label)")
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: app.buttons["inbox_ack_ib_fake_1"])
        waitForExpectations(timeout: 10)
    }

    // —— G08 账本写一条 ——

    /// 记忆页写一条事实：写成后提示「已写入第 2 行」，列表里出现这一行。
    @MainActor
    func testLedgerAppendOne() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        // 先等对话页起来（它会建第一个会话，账本写入者要用）
        let chatInput = element(app, "chat_input")
        XCTAssertTrue(chatInput.waitForExistence(timeout: 30), "没看到对话页")
        openTab(app, "记忆")
        let field = element(app, "ledger_text")
        XCTAssertTrue(field.waitForExistence(timeout: 15), "没有正文输入框")
        field.tap()
        field.typeText("周日下午整理一次书房")
        let append = app.buttons["ledger_append"]
        XCTAssertTrue(waitEnabled(append, true), "填了正文「追加」还是灰的")
        append.tap()
        let notice = element(app, "ledger_notice")
        XCTAssertTrue(notice.waitForExistence(timeout: 15), "写完没有提示")
        XCTAssertTrue(waitLabel(notice, contains: "已写入第 2 行"), "提示不对：\(notice.label)")
        let row = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "周日下午整理一次书房")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), "列表里没出现刚写的那一行")
    }

    // —— G14 导出被拦 ——

    /// -fake-export-blocked：导出时扫到两处密钥，说明被拦下、一个字节都没写，并列出位置。
    @MainActor
    func testExportBlockedIsExplained() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-export-blocked"]
        app.launch()
        openSetting(app, "open_ark")
        let button = app.buttons["export_button"]
        XCTAssertTrue(button.waitForExistence(timeout: 10), "没有「导出」按钮")
        button.tap()
        let blocked = element(app, "export_blocked")
        XCTAssertTrue(blocked.waitForExistence(timeout: 15), "没看到被拦下的说明")
        XCTAssertTrue(waitLabel(blocked, contains: "2 处"), "没写扫到几处：\(blocked.label)")
        XCTAssertTrue(blocked.label.contains("config/providers.json:3"), "没列出密钥的位置：\(blocked.label)")
    }

    // —— O-02 立即心跳 ——

    /// 设置 → 心跳 → 立即心跳：显示每一步的结果。
    @MainActor
    func testManualHeartbeatShowsSteps() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        openSetting(app, "open_heartbeat")
        let now = app.buttons["heartbeat_now"]
        XCTAssertTrue(now.waitForExistence(timeout: 10), "没有「立即心跳」")
        now.tap()
        let result = element(app, "heartbeat_result")
        XCTAssertTrue(result.waitForExistence(timeout: 15), "没看到心跳结果")
        XCTAssertTrue(waitLabel(result, contains: "S1"), "心跳结果没列步骤：\(result.label)")
    }

    // —— V-13 提示与语音 ——

    /// 设置 → 提示与语音：能打开；关掉总开关后「保存」可点，保存后提示「已保存」、按钮回到灰色。
    @MainActor
    func testNotifySettingsOpenAndSave() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        openSetting(app, "open_notify")
        let enabled = app.switches["notify_enabled"]
        XCTAssertTrue(enabled.waitForExistence(timeout: 15), "没有提示音总开关")
        let save = app.buttons["notify_save"]
        XCTAssertTrue(save.waitForExistence(timeout: 5), "没有「保存」")
        XCTAssertFalse(save.isEnabled, "没改动时「保存」应该是灰的")
        enabled.tap()
        XCTAssertTrue(waitEnabled(save, true), "改了开关「保存」还是灰的")
        save.tap()
        let notice = element(app, "notify_notice")
        XCTAssertTrue(notice.waitForExistence(timeout: 10), "保存后没有提示")
        XCTAssertTrue(waitLabel(notice, contains: "已保存"), "提示不对：\(notice.label)")
        XCTAssertTrue(waitEnabled(save, false), "保存后「保存」应该回到灰色")
    }
}
