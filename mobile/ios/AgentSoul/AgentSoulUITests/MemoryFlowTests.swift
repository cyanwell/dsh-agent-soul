import XCTest

/// 记忆与数据（FFI 17）：检索点开门牌原文（B02 / B04 / F11）、账本统计和筛选（F10 / F14）、用量与花费（E35）、模型价格（E40）。
/// 一律用假引擎：启动参数 -ui-testing -onboarded，再加 -fake-* 打开演示场景（见 FakeEngine.swift 顶部的 FakeOptions）。
final class MemoryFlowTests: XCTestCase {

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    // —— 工具 ——

    @MainActor
    private func launch(_ extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"] + extra
        app.launch()
        return app
    }

    /// 按标识找，不管类型（多行输入框、合并过的容器在不同系统上类型不一样）。
    @MainActor
    private func byId(_ app: XCUIApplication, _ id: String) -> XCUIElement {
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

    /// 等元素消失。
    @MainActor
    private func waitGone(_ e: XCUIElement, timeout: TimeInterval = 10) -> Bool {
        let exp = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: e)
        return XCTWaiter().wait(for: [exp], timeout: timeout) == .completed
    }

    @MainActor
    private func openTab(_ app: XCUIApplication, _ title: String) {
        let tab = app.tabBars.buttons[title]
        XCTAssertTrue(tab.waitForExistence(timeout: 30), "底栏没有「\(title)」")
        tab.tap()
    }

    /// 设置页里点进一个入口。入口由设置页建：按标识找，找不到再按标签里的字找；不在屏幕里就往上翻几下。
    @MainActor
    private func openSetting(_ app: XCUIApplication, id: String, title: String) {
        openTab(app, "设置")
        let entry = app.buttons.matching(
            NSPredicate(format: "identifier == %@ OR label CONTAINS %@", id, title)
        ).firstMatch
        var swipes = 0
        while !entry.waitForExistence(timeout: 5) && swipes < 4 {
            app.swipeUp()
            swipes += 1
        }
        XCTAssertTrue(entry.exists, "设置页没有「\(title)」入口")
        entry.tap()
    }

    /// 设置 → 用量与花费（open_usage）。
    @MainActor
    private func openUsage(_ app: XCUIApplication) {
        openSetting(app, id: "open_usage", title: "用量与花费")
    }

    /// 元素在列表里但被挡住或在屏幕外：往上翻一下再点。
    @MainActor
    private func tapScrolling(_ app: XCUIApplication, _ e: XCUIElement) {
        var swipes = 0
        while !e.isHittable && swipes < 3 {
            app.swipeUp()
            swipes += 1
        }
        e.tap()
    }

    // —— 检索 ——

    /// -fake-ledger：记忆 → 检索。没输入时「检索」是灰的（空查询不发请求）；搜账本里有的「书店」，出现结果、顶部写索引状态；
    /// 点结果打开门牌原文抽屉（抽屉由对话页建：echo_sheet / echo_sheet_ptr / echo_seg_focus），门牌是「墨:3」、高亮那段是命中的那一行。
    @MainActor
    func testEchoSearchOpensPassage() throws {
        let app = launch(["-fake-ledger"])
        openTab(app, "记忆")
        let segment = app.segmentedControls.buttons["检索"]
        XCTAssertTrue(segment.waitForExistence(timeout: 15), "记忆页没有「检索」页签")
        segment.tap()
        let query = byId(app, "echo_query")
        XCTAssertTrue(query.waitForExistence(timeout: 10), "没有检索输入框")
        let search = app.buttons["echo_search"]
        XCTAssertTrue(search.waitForExistence(timeout: 5), "没有「检索」按钮")
        XCTAssertTrue(waitEnabled(search, false), "没输入时「检索」应该是灰的")
        query.tap()
        query.typeText("书店")
        XCTAssertTrue(waitEnabled(search, true), "输入了字「检索」还是灰的")
        search.tap()
        let hit = byId(app, "echo_hit_0")
        XCTAssertTrue(hit.waitForExistence(timeout: 15), "搜「书店」没出结果")
        XCTAssertTrue(waitLabel(hit, contains: "书店"), "结果里没有命中的片段：\(hit.label)")
        let index = byId(app, "echo_index")
        XCTAssertTrue(index.waitForExistence(timeout: 5), "顶部没写索引状态")
        XCTAssertTrue(index.label.contains("索引"), "索引状态不对：\(index.label)")
        hit.tap()
        let sheet = app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier == %@ OR label CONTAINS %@", "echo_sheet", "墨:3")
        ).firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 15), "点结果没打开门牌原文抽屉")
        // 抽屉里是门牌原文：门牌是账本第 3 行，门牌指的那段就是命中的那一行
        let ptr = byId(app, "echo_sheet_ptr")
        XCTAssertTrue(ptr.waitForExistence(timeout: 10), "抽屉里没有显示门牌")
        XCTAssertTrue(waitLabel(ptr, contains: "墨:3"), "打开的门牌不对：\(ptr.label)")
        let focus = byId(app, "echo_seg_focus")
        XCTAssertTrue(focus.waitForExistence(timeout: 10), "抽屉里没有门牌指的那段原文")
        XCTAssertTrue(waitLabel(focus, contains: "书店"), "门牌指的那段原文不对：\(focus.label)")
    }

    // —— 账本统计和筛选 ——

    /// -fake-ledger：账本概况写总行数和陈账（第 4 行是放了 10 天的承诺）；按「承诺」筛只列出 1 条。
    @MainActor
    func testLedgerStatsAndTypeFilter() throws {
        let app = launch(["-fake-ledger"])
        openTab(app, "记忆")
        let total = byId(app, "ledger_stats_total")
        XCTAssertTrue(total.waitForExistence(timeout: 15), "没看到账本概况")
        XCTAssertTrue(waitLabel(total, contains: "共 6 行"), "总行数不对：\(total.label)")
        let stale = byId(app, "ledger_open_stale")
        XCTAssertTrue(stale.waitForExistence(timeout: 5), "概况里没写陈账")
        XCTAssertTrue(waitLabel(stale, contains: "陈账 1"), "陈账数不对：\(stale.label)")
        let promise = app.buttons["ledger_filter_promise"]
        XCTAssertTrue(promise.waitForExistence(timeout: 5), "筛选条上没有「承诺」")
        promise.tap()
        // 列表上方那句话在筛选条下面：往上翻一点让它出来
        app.swipeUp()
        let head = byId(app, "ledger_list_head")
        XCTAssertTrue(head.waitForExistence(timeout: 10), "筛选后列表上方没写条件")
        XCTAssertTrue(waitLabel(head, contains: "列出 1 条"), "按承诺筛的条数不对：\(head.label)")
    }

    // —— 用量与花费 ——

    /// 设置 → 用量与花费：能打开，看得到汇总（请求数、花费）；没有价目时写清楚有几次请求没算进花费。
    @MainActor
    func testUsageShowsSummary() throws {
        let app = launch()
        openUsage(app)
        let requests = byId(app, "usage_kpi_requests")
        XCTAssertTrue(requests.waitForExistence(timeout: 15), "用量页没出汇总")
        XCTAssertTrue(waitLabel(requests, contains: "请求"), "汇总里没有请求数：\(requests.label)")
        XCTAssertTrue(byId(app, "usage_kpi_cost").exists, "汇总里没有花费")
        let unpriced = byId(app, "usage_unpriced")
        XCTAssertTrue(unpriced.waitForExistence(timeout: 5), "没有价目时没提示")
        XCTAssertTrue(unpriced.label.contains("没有价目"), "没价目的提示不对：\(unpriced.label)")
    }

    // —— 模型价格 ——

    /// 用量页上有去「模型价格」的入口，点了能打开价格页。
    @MainActor
    func testUsageLinksToPricing() throws {
        let app = launch()
        openUsage(app)
        let link = app.buttons["usage_open_pricing"]
        XCTAssertTrue(link.waitForExistence(timeout: 15), "用量页没有去「模型价格」的入口")
        link.tap()
        XCTAssertTrue(byId(app, "pricing_user_title").waitForExistence(timeout: 15), "从用量页没打开模型价格页")
        // 内置价目在最下面：不在屏幕里就往上翻一下
        let empty = byId(app, "pricing_presets_empty")
        if !empty.waitForExistence(timeout: 5) { app.swipeUp() }
        XCTAssertTrue(empty.waitForExistence(timeout: 5), "内置价目是空表时没说明（不编造价格）")
    }

    /// 设置 → 模型价格：从用过的模型加一条、填单价、保存；再删掉、保存，恢复成一条都没有。
    @MainActor
    func testPricingAddThenRemove() throws {
        let app = launch()
        openSetting(app, id: "open_pricing", title: "模型价格")
        let title = byId(app, "pricing_user_title")
        XCTAssertTrue(title.waitForExistence(timeout: 15), "没打开模型价格页")
        XCTAssertTrue(waitLabel(title, contains: "（0 条）"), "开始时应该没有自己填的价目：\(title.label)")

        let find = app.buttons["pricing_find_seen"]
        XCTAssertTrue(find.waitForExistence(timeout: 5), "没有「查一下」")
        XCTAssertTrue(waitEnabled(find, true), "「查一下」一直是灰的")
        find.tap()
        let add = app.buttons["pricing_seen_add_0"]
        XCTAssertTrue(add.waitForExistence(timeout: 15), "没列出用过的模型")
        add.tap()
        XCTAssertTrue(waitLabel(title, contains: "（1 条）"), "加了一条，条数没变：\(title.label)")

        let input = byId(app, "pricing_input_0")
        XCTAssertTrue(input.waitForExistence(timeout: 10), "新加的那条没有输入单价框")
        tapScrolling(app, input)
        input.typeText("2")
        let output = byId(app, "pricing_output_0")
        XCTAssertTrue(output.waitForExistence(timeout: 5), "新加的那条没有输出单价框")
        output.tap()
        output.typeText("8")
        let save = app.buttons["pricing_save"]
        XCTAssertTrue(save.waitForExistence(timeout: 5), "没有「保存」")
        XCTAssertTrue(waitEnabled(save, true), "改了价目「保存」还是灰的")
        save.tap()
        let notice = byId(app, "pricing_notice")
        XCTAssertTrue(notice.waitForExistence(timeout: 15), "保存后没有提示")
        XCTAssertTrue(waitLabel(notice, contains: "已保存"), "保存提示不对：\(notice.label)")
        XCTAssertTrue(waitLabel(title, contains: "（1 条）"), "保存后条数不对：\(title.label)")

        // 删掉再保存：恢复原状
        let remove = app.buttons["pricing_remove_0"]
        XCTAssertTrue(remove.waitForExistence(timeout: 10), "那条价目没有「删掉」")
        tapScrolling(app, remove)
        XCTAssertTrue(waitLabel(title, contains: "（0 条）"), "删掉后条数没变：\(title.label)")
        XCTAssertTrue(waitEnabled(save, true), "删了一条「保存」还是灰的")
        save.tap()
        XCTAssertTrue(notice.waitForExistence(timeout: 15), "删掉后保存没有提示")
        XCTAssertTrue(waitLabel(title, contains: "（0 条）"), "保存后没有恢复成 0 条：\(title.label)")
        XCTAssertTrue(waitGone(byId(app, "pricing_draft_0")), "删掉保存后那条价目还在")
        XCTAssertTrue(waitEnabled(save, false), "保存完「保存」应该回到灰色")
    }
}
