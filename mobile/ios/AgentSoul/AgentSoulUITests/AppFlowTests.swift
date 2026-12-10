import XCTest

/// 对话页以外的流程（G02 只读横幅、G10 收件箱、G08 账本写一条、G14 导出被拦、O-02 立即心跳、V-13 提示与语音；
/// FFI 17：C22 方舟还原与重启重试、换根说明、灵魂机制的主动想起开关、G09 快检）。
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

    /// 设置页里点进一个入口。设置页是 List，不在屏幕上的行还没建出来：找不到就往上滑几下。
    @MainActor
    private func openSetting(_ app: XCUIApplication, _ id: String) {
        openTab(app, "设置")
        XCTAssertTrue(app.buttons["open_providers"].waitForExistence(timeout: 10), "设置页没打开")
        let link = app.buttons[id]
        XCTAssertTrue(reveal(app, link), "设置页没有入口 \(id)")
        link.tap()
    }

    /// 往上滑，直到元素出现并且能点（List 里靠下的行、长页面里靠下的按钮）。每次先等一小会儿，不只查一次。
    /// 慢速滑：每次挪不到一屏，不会把刚露头的元素一下子滑过头。
    @MainActor
    private func reveal(_ app: XCUIApplication, _ e: XCUIElement, swipes: Int = 8) -> Bool {
        for _ in 0..<swipes {
            if e.waitForExistence(timeout: 1.5) && e.isHittable && clearOfBars(app, e) { return true }
            app.swipeUp(velocity: .slow)
        }
        // 滑到底了还贴着底栏（比如列表最后一行）：能点就算
        return e.waitForExistence(timeout: 3) && e.isHittable
    }

    /// 元素没被底栏、导航栏挡着：离屏幕上下边各留一段，免得点到底栏上。
    @MainActor
    private func clearOfBars(_ app: XCUIApplication, _ e: XCUIElement) -> Bool {
        let f = e.frame
        let screen = app.frame
        return f.minY >= screen.minY + 90 && f.maxY <= screen.maxY - 90
    }

    /// 等元素出现，再把它滑到能点的地方点一下。
    @MainActor
    private func tapWhenReady(_ app: XCUIApplication, _ e: XCUIElement, _ what: String, timeout: TimeInterval = 15) {
        XCTAssertTrue(e.waitForExistence(timeout: timeout), "没有\(what)")
        XCTAssertTrue(reveal(app, e), "\(what)滑不到能点的地方")
        e.tap()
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

    // —— C22 方舟校验与还原（FFI 17）——

    /// 方舟页：用演示导出包（UI 测试下的「使用演示文件」，绕开系统文件选择器）走到确认还原。
    @MainActor
    private func restoreDemoExport(_ app: XCUIApplication) {
        openSetting(app, "open_ark")
        tapWhenReady(app, app.buttons["ark_use_demo"], "「使用演示文件」按钮")
        let verify = element(app, "ark_verify")
        XCTAssertTrue(verify.waitForExistence(timeout: 15), "选了演示文件没出检查结果")
        tapWhenReady(app, app.buttons["ark_dry_run"], "「先演练一遍」按钮")
        XCTAssertTrue(element(app, "ark_dry_run_report").waitForExistence(timeout: 15), "演练完没出演练结果")
        let restore = app.buttons["ark_restore_button"]
        XCTAssertTrue(restore.waitForExistence(timeout: 10), "没有「确认还原」按钮")
        XCTAssertTrue(waitEnabled(restore, true), "演练过了「确认还原」还是灰的")
        tapWhenReady(app, restore, "「确认还原」按钮")
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 10), "没弹确认框")
        let ok = alert.buttons["确认还原"]
        XCTAssertTrue(ok.waitForExistence(timeout: 5), "确认框里没有「确认还原」")
        ok.tap()
    }

    /// -fake-ark-files：演示导出包 → 校验 → 演练 → 确认 → 还原后自动重启引擎，出现「引擎已经重开」。
    @MainActor
    func testArkRestoreExportRestartsEngine() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-ark-files"]
        app.launch()
        restoreDemoExport(app)
        let done = element(app, "ark_restarted")
        XCTAssertTrue(done.waitForExistence(timeout: 20), "还原后没看到引擎已重开")
        XCTAssertTrue(element(app, "ark_backup").waitForExistence(timeout: 5), "没写旧数据挪去了哪")
    }

    /// -fake-ark-files -fake-restart-fail-once：第一次重启失败，出现「再试一次」；点了之后引擎重开。
    @MainActor
    func testArkRestartRetryAfterFailure() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-ark-files", "-fake-restart-fail-once"]
        app.launch()
        restoreDemoExport(app)
        let retry = app.buttons["ark_restart_retry"]
        XCTAssertTrue(retry.waitForExistence(timeout: 20), "重启失败后没有「再试一次」")
        XCTAssertTrue(element(app, "ark_restart_failed").waitForExistence(timeout: 5), "重启失败没写原因")
        tapWhenReady(app, retry, "「再试一次」按钮")
        XCTAssertTrue(element(app, "ark_restarted").waitForExistence(timeout: 20), "再试一次后没看到引擎已重开")
    }

    // —— 换根说明 ——

    /// -fake-restore-note：开局就有换根说明横幅，点「知道了」收起。
    @MainActor
    func testRestoreNoteBannerDismiss() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded", "-fake-restore-note"]
        app.launch()
        let text = element(app, "restore_note_text")
        XCTAssertTrue(text.waitForExistence(timeout: 30), "没看到换根说明")
        XCTAssertTrue(waitLabel(text, contains: "演示导出"), "换根说明不对：\(text.label)")
        let dismiss = app.buttons["restore_note_dismiss"]
        XCTAssertTrue(dismiss.waitForExistence(timeout: 5), "换根说明没有「知道了」")
        dismiss.tap()
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: element(app, "restore_note"))
        waitForExpectations(timeout: 10)
    }

    // —— G11 / FFI 17 灵魂机制：主动想起 ——

    /// 设置 → 灵魂机制：点「主动想起」开关，提示「主动想起已关闭」；结尾点回来（改了持久设置要恢复），提示「已打开」。
    @MainActor
    func testRecallSwitchSavesAndRestores() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        openSetting(app, "open_soul")
        let sw = app.switches["recall_switch"]
        XCTAssertTrue(sw.waitForExistence(timeout: 15), "灵魂机制页没有「主动想起」开关")
        XCTAssertTrue(waitEnabled(sw, true), "「主动想起」开关一直是灰的")
        XCTAssertTrue(reveal(app, sw), "「主动想起」开关滑不到能点的地方")
        sw.tap()
        let notice = element(app, "recall_notice")
        XCTAssertTrue(notice.waitForExistence(timeout: 10), "点了开关没有提示")
        XCTAssertTrue(waitLabel(notice, contains: "主动想起已关闭"), "提示不对：\(notice.label)")
        // 恢复：再点一次打开
        XCTAssertTrue(waitEnabled(sw, true), "保存完开关还是灰的")
        sw.tap()
        XCTAssertTrue(waitLabel(notice, contains: "主动想起已打开"), "点回来后提示不对：\(notice.label)")
    }

    // —— G09 体检 ——

    /// 设置 → 体检：点「快检」后出现总判定。
    @MainActor
    func testDoctorFastShowsOverall() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        openSetting(app, "open_doctor")
        // 「快检」在体检页最上面，进页就在屏幕上，不用滑。reveal 只会往上滑，把它推到导航栏底下；
        // 小屏机型（导航栏下沿 64 点）上它离顶边又不到 clearOfBars 要的 90 点，所以不走 tapWhenReady。
        let fast = app.buttons["doctor_fast"]
        XCTAssertTrue(fast.waitForExistence(timeout: 15), "没有「快检」按钮")
        let hittable = XCTNSPredicateExpectation(predicate: NSPredicate(format: "isHittable == true"), object: fast)
        XCTAssertTrue(XCTWaiter().wait(for: [hittable], timeout: 10) == .completed, "「快检」按钮点不到")
        fast.tap()
        let overall = element(app, "doctor_overall")
        XCTAssertTrue(overall.waitForExistence(timeout: 15), "快检后没出总判定")
        XCTAssertTrue(waitLabel(overall, contains: "整体"), "总判定不对：\(overall.label)")
        XCTAssertTrue(waitLabel(overall, contains: "快检"), "总判定没写是快检：\(overall.label)")
    }
}
