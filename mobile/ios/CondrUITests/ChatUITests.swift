import XCTest

/// The demo's sample Chat (ADR 0115), which answers but sends nothing anywhere: what can be
/// done in a Chat, and the ways into one.
final class ChatUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    @MainActor private func launch(_ state: String, _ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", "chat", "-chat", state] + arguments
        app.launch()
        return app
    }

    @MainActor private func device(_ scene: String = "device") -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", scene]
        app.launch()
        return app
    }

    @MainActor private func becomes(_ element: XCUIElement, _ format: String, _ arguments: Any...) {
        expectation(
            for: NSPredicate(format: format, argumentArray: arguments), evaluatedWith: element)
        waitForExpectations(timeout: 10)
    }

    /// Taps `element` once it takes taps: a Request does only after a moment.
    @MainActor private func tap(_ element: XCUIElement, _ message: String = "") {
        XCTAssertTrue(element.waitForExistence(timeout: 15), "\(element) \(message)")
        becomes(element, "isHittable == true")
        element.tap()
    }

    /// The conversation's text: each piece of it is an element with that label.
    @MainActor private func said(_ words: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any)["conversation"].descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    @MainActor func testWhatTheAgentAsksIsAnsweredAndAMessageSent() {
        let app = launch("asks")
        XCTAssertTrue(app.staticTexts["Allow this command?"].waitForExistence(timeout: 15))
        XCTAssertFalse(app.textFields["message"].exists, "a Request takes the composer's place")
        Thread.sleep(forTimeInterval: 1)
        tap(app.buttons["allow"])

        tap(app.buttons["answer-Dimmed"], "the next Request comes")
        XCTAssertTrue(app.buttons["answer-Dimmed"].isSelected)
        tap(app.buttons["nextQuestion"])

        XCTAssertTrue(app.staticTexts["Plan review"].waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        // Sent back to planning with a word on it, or not after all.
        app.buttons["deny"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["reason"].waitForExistence(timeout: 5))
        app.buttons["Back"].tap()
        tap(app.buttons["allow"])

        XCTAssertTrue(said("no longer flickers", in: app).waitForExistence(timeout: 5))
        let field = app.descendants(matching: .any)["message"]
        tap(field)
        XCTAssertFalse(app.buttons["send"].isEnabled, "nothing to send yet")
        field.typeText("Thanks")
        tap(app.buttons["send"])
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
        becomes(app.buttons["send"], "isEnabled == false")
    }

    @MainActor func testARequestIsPutAsideAndTakenUpAgain() {
        let app = launch("asks")
        tap(app.buttons["foldRequest"])
        XCTAssertTrue(app.descendants(matching: .any)["message"].waitForExistence(timeout: 5))
        tap(app.buttons["requestBar"])
        XCTAssertTrue(app.buttons["allow"].waitForExistence(timeout: 5))
    }

    /// The menu opens over the composer, which must not take its taps.
    @MainActor func testAFileCanGoWithAPhoto() {
        let app = launch("done")
        tap(app.buttons["add"])
        tap(app.buttons["Photos"])
        let photo = app.images.matching(NSPredicate(format: "label BEGINSWITH 'Photo'")).firstMatch
        XCTAssertTrue(photo.waitForExistence(timeout: 20))
        photo.tap()
        tap(app.navigationBars.buttons["Add"].firstMatch)
        XCTAssertTrue(app.buttons["Remove"].waitForExistence(timeout: 10))
        tap(app.buttons["add"])
        tap(app.buttons["Files"])
        XCTAssertTrue(app.buttons["Files"].waitForNonExistence(timeout: 5), "the menu closed")
    }

    /// Several questions are answered one after the other, and one can be passed over.
    @MainActor func testQuestionsAreAnsweredOneAfterTheOther() {
        let app = launch("several")
        tap(app.buttons["answer-Dimmed"])
        tap(app.buttons["nextQuestion"])
        tap(app.buttons["answer-Files"], "the second question")
        tap(app.buttons["answer-Diff"])
        XCTAssertTrue(app.buttons["answer-Files"].isSelected, "it takes several")
        app.buttons["Back"].tap()
        XCTAssertTrue(app.buttons["answer-Dimmed"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["answer-Dimmed"].isSelected, "the first answer is kept")
        tap(app.buttons["nextQuestion"])
        tap(app.buttons["nextQuestion"])
        XCTAssertTrue(said("no longer flickers", in: app).waitForExistence(timeout: 5))
    }

    /// The step under way opens the list of them, and each has a page.
    @MainActor func testTheStepsOpenFromTheOneUnderWay() {
        let app = launch("working")
        tap(app.buttons["presentStep"])
        let todo = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "Do the same in the Diff Pane"))
        XCTAssertTrue(todo.firstMatch.waitForExistence(timeout: 5), "the to-dos are over them")
        app.swipeUp()
        tap(app.buttons.matching(identifier: "step").element(boundBy: 2))
        let line = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "self.content.stale = resumed"))
        XCTAssertTrue(line.firstMatch.waitForExistence(timeout: 5), "an edit shows its diff")
    }

    @MainActor func testTheQueueIsTakenBackAndTheTurnInterrupted() {
        let app = launch("queued")
        tap(app.buttons.matching(identifier: "takeBack").firstMatch)
        let field = app.descendants(matching: .any)["message"]
        becomes(field, "value CONTAINS %@", "Once the tests pass")
        XCTAssertFalse(app.buttons["interrupt"].exists, "with a text, the button sends it")
        tap(app.buttons["send"])
        XCTAssertTrue(app.buttons["interrupt"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.buttons.matching(identifier: "takeBack").count, 2)
        app.buttons["interrupt"].tap()
        tap(app.buttons["Continue"], "the paused queue goes on when told to")
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
    }

    /// What was written into a question is there again after it was put aside.
    @MainActor func testAnAnswerBegunIsKept() {
        let app = launch("question")
        let own = app.descendants(matching: .any)["ownWords"]
        tap(own)
        own.typeText("Greyed")
        tap(app.buttons["foldRequest"])
        tap(app.buttons["requestBar"])
        becomes(own, "value == %@", "Greyed")
    }

    /// Send held down offers to send now instead of after the Turn.
    @MainActor func testSendHeldDownSteers() {
        let app = launch("working")
        let field = app.descendants(matching: .any)["message"]
        tap(field)
        field.typeText("Stop there")
        app.buttons["send"].press(forDuration: 1)
        tap(app.buttons["Steer"])
        XCTAssertTrue(said("Stop there", in: app).waitForExistence(timeout: 5))
    }

    @MainActor func testChangedFilesAndTextToSelectOpenOnPagesOfTheirOwn() {
        let app = launch("done")
        tap(app.buttons.matching(identifier: "changedFile").firstMatch)
        XCTAssertTrue(app.navigationBars["preview_pane.rs"].waitForExistence(timeout: 5))
        app.buttons["Close"].tap()
        let answer = said("no longer flickers", in: app)
        XCTAssertTrue(answer.waitForExistence(timeout: 5))
        answer.press(forDuration: 1)
        tap(app.buttons["Select Text"])
        let text = app.textViews["selectText"]
        XCTAssertTrue(text.waitForExistence(timeout: 5))
        becomes(text, "value CONTAINS %@", "no longer flickers")
    }

    /// `/` lists the commands, and Condr's own opens what it chooses.
    @MainActor func testACommandIsChosenFromTheList() {
        let app = launch("done")
        let field = app.descendants(matching: .any)["message"]
        tap(field)
        field.typeText("/mod")
        tap(app.buttons.matching(identifier: "command").firstMatch)
        XCTAssertTrue(app.buttons["effort"].waitForExistence(timeout: 5), "the model's sheet")
    }

    @MainActor func testAFolderIsTrustedFirst() {
        let app = launch("trust")
        tap(app.buttons["Trust"])
        XCTAssertTrue(app.staticTexts["Start a chat with Claude"].waitForExistence(timeout: 5))
    }

    /// A Workspace's menu opens a Chat and the conversations there were.
    @MainActor func testPastConversationsAreInTheWorkspacesMenu() {
        let app = device()
        tap(app.buttons["condr Actions"])
        XCTAssertTrue(app.buttons["New Chat"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["New Chat"].isEnabled)
        tap(app.buttons["Past Conversations"])
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5))
        // The one that is open is gone to.
        tap(app.buttons.matching(identifier: "pastConversation").firstMatch)
        XCTAssertTrue(app.staticTexts["Allow this command?"].waitForExistence(timeout: 10))
    }

    /// A Device whose Condr has no Chats yet says so where one would be opened.
    @MainActor func testAnOlderDeviceSaysWhyItHasNoChats() {
        let app = device("devices")
        tap(app.staticTexts["jpdev"].firstMatch)
        let menu = app.buttons.matching(NSPredicate(format: "label ENDSWITH %@", " Actions"))
        tap(menu.firstMatch)
        let chat = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "New Chat"))
            .firstMatch
        XCTAssertTrue(chat.waitForExistence(timeout: 5))
        XCTAssertFalse(chat.isEnabled)
        XCTAssertTrue(chat.label.contains("Update Condr on jpdev first"))
    }
}
