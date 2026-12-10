import XCTest

/// UI 冒烟测试。启动参数 -ui-testing：App 用假引擎（不联网、不碰钥匙串），每次都是全新的数据。
final class SmokeTests: XCTestCase {

    /// 启动后看到首启向导第一步：「第一次见面」、它叫什么、下一步。
    @MainActor
    func testLaunchShowsOnboardingFirstStep() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing"]
        app.launch()
        XCTAssertTrue(app.staticTexts["第一次见面"].waitForExistence(timeout: 30), "没看到首启第一步「第一次见面」")
        XCTAssertTrue(app.textFields["onboarding_name"].waitForExistence(timeout: 5), "没有「它叫什么」输入框")
        XCTAssertTrue(app.buttons["onboarding_next"].exists, "没有「下一步」按钮")
    }

    /// 跳过首启（-onboarded，假引擎预先选好免 key 的模拟供应商）：发一句话，流式回复出现，回合结束后「停止」消失。
    @MainActor
    func testFakeChatRoundStreams() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-ui-testing", "-onboarded"]
        app.launch()
        // 多行输入框在 iOS 16 上是 TextView，按标识找，不管类型
        let input = app.descendants(matching: .any).matching(identifier: "chat_input").firstMatch
        XCTAssertTrue(input.waitForExistence(timeout: 30), "没看到对话输入框")
        input.tap()
        input.typeText("你好")
        let send = app.buttons["chat_send"]
        XCTAssertTrue(send.waitForExistence(timeout: 5), "没有发送按钮")
        send.tap()
        let reply = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "收到：你好")).firstMatch
        XCTAssertTrue(reply.waitForExistence(timeout: 30), "没看到流式回复")
        let stop = app.buttons["chat_stop"]
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: stop)
        waitForExpectations(timeout: 30)
    }
}
