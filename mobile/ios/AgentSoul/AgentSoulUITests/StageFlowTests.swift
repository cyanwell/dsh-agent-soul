import XCTest

/// 灵境（U-32）：底栏「灵境」页的舞台，对话页伴随条的展开、全屏、关掉。
/// 一律用假引擎：启动参数 -ui-testing -onboarded（同 AppFlowTests）。
/// 伴随条的展开状态存在 StagePrefs 里；-ui-testing 时用单独的 suite，每次启动清零。测试改过的展开状态在结尾收回去。
final class StageFlowTests: XCTestCase {

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    // —— 工具 ——

    /// 按标识找元素，不管类型（舞台是合并后的图片元素，伴随条是容器）。
    @MainActor
    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    @MainActor
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        return app
    }

    /// 等元素消失。
    @MainActor
    private func waitGone(_ e: XCUIElement, timeout: TimeInterval = 10) -> Bool {
        let p = NSPredicate(format: "exists == false")
        let exp = XCTNSPredicateExpectation(predicate: p, object: e)
        return XCTWaiter().wait(for: [exp], timeout: timeout) == .completed
    }

    /// 点底栏「灵境」：标识 tab_stage 或标题「灵境」都认（tabItem 上的标识不一定传到底栏按钮上）。
    @MainActor
    private func openStageTab(_ app: XCUIApplication) {
        let p = NSPredicate(format: "identifier == %@ OR label == %@", "tab_stage", "灵境")
        let tab = app.tabBars.buttons.matching(p).firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 30), "底栏没有「灵境」")
        tab.tap()
    }

    /// 等按钮出现再点。
    @MainActor
    private func tapButton(_ app: XCUIApplication, _ id: String, _ what: String, timeout: TimeInterval = 15) {
        let b = app.buttons[id].firstMatch
        XCTAssertTrue(b.waitForExistence(timeout: timeout), "没有\(what)")
        b.tap()
    }

    // —— 灵境页 ——

    /// 底栏「灵境」：灵境页和舞台都出来，遥测卡也读出来。
    @MainActor
    func testStageTabShowsStage() throws {
        let app = launch()
        openStageTab(app)
        XCTAssertTrue(element(app, "stage_page").waitForExistence(timeout: 15), "灵境页没打开")
        XCTAssertTrue(element(app, "soul_stage").waitForExistence(timeout: 15), "灵境页上没有舞台")
        XCTAssertTrue(element(app, "stage_telemetry").waitForExistence(timeout: 15), "灵境页上没有遥测卡")
    }

    // —— 对话页伴随条 ——

    /// 对话页上方的伴随条：展开成小舞台，再点全屏，全屏里点「收起」关掉；最后把小舞台收回一行（恢复默认的收起状态）。
    @MainActor
    func testCompanionExpandFullscreenClose() throws {
        let app = launch()
        XCTAssertTrue(element(app, "companion_stage").waitForExistence(timeout: 30), "对话页没有伴随条")

        // 展开
        tapButton(app, "companion_expand", "「展开灵境」按钮")
        let expanded = element(app, "companion_expanded")
        let didExpand = expanded.waitForExistence(timeout: 10)
        if !didExpand {
            // 断言不变；失败时把界面层级打进日志，CI 上能直接看出是没展开还是标识不对
            print("companion_expanded 没找到，界面层级：\n\(app.debugDescription)")
        }
        XCTAssertTrue(didExpand, "伴随条没展开成小舞台")
        XCTAssertTrue(element(app, "soul_stage").waitForExistence(timeout: 10), "小舞台上没有舞台")

        // 全屏
        tapButton(app, "companion_fullscreen", "「全屏灵境」按钮")
        let close = app.buttons["companion_close"].firstMatch
        XCTAssertTrue(close.waitForExistence(timeout: 10), "全屏没打开")
        XCTAssertTrue(element(app, "companion_sheet").waitForExistence(timeout: 10), "全屏里没有灵境")

        // 关掉全屏
        close.tap()
        XCTAssertTrue(waitGone(close), "全屏没关掉")
        XCTAssertTrue(element(app, "companion_stage").waitForExistence(timeout: 10), "关掉全屏后伴随条不见了")

        // 恢复：收回一行
        tapButton(app, "companion_expand", "「收起灵境」按钮")
        XCTAssertTrue(waitGone(element(app, "companion_expanded")), "小舞台没收起")
    }
}
