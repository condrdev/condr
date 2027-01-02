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

    /// ADR 0119: what the Agent expects next is written by a tap, without the keyboard.
    @MainActor func testASuggestionIsWrittenByATapAndSent() {
        let app = launch("done")
        let suggestion = app.buttons["suggestion"]
        let field = app.descendants(matching: .any)["message"]
        XCTAssertTrue(suggestion.waitForExistence(timeout: 15))
        XCTAssertEqual(field.label, "Message")
        keep(app, "suggestion")
        tap(suggestion)
        becomes(field, "value == %@", "Commit this and open a pull request")
        XCTAssertFalse(suggestion.exists)
        XCTAssertFalse(app.keyboards.firstMatch.exists)
        keep(app, "suggestionTaken")
        tap(app.buttons["send"])
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
        XCTAssertFalse(suggestion.exists)
        // With the cursor in the field, what is typed next goes after it.
        app.terminate()
        app.launch()
        tap(field)
        tap(suggestion)
        field.typeText("!")
        becomes(field, "value == %@", "Commit this and open a pull request!")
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
        // The first time a simulator has to make its library.
        XCTAssertTrue(photo.waitForExistence(timeout: 60), app.debugDescription)
        // The picker is another process's, whose photos iOS 26 calls not hittable.
        photo.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        tap(app.navigationBars.buttons["Add"].firstMatch)
        XCTAssertTrue(app.buttons["Remove"].waitForExistence(timeout: 10))
        tap(app.buttons["add"])
        tap(app.buttons["Files"])
        XCTAssertTrue(app.buttons["Files"].waitForNonExistence(timeout: 5), "the menu closed")
    }

    /// A row of steps shows a line of what they gave, then all of it, and each opens with those
    /// beside it.
    @MainActor func testAnImageOpensAndLeadsToThoseBesideIt() {
        let app = launch("images")
        let picture = { (name: String) in app.buttons[name] }
        tap(app.buttons["moreImages"])
        XCTAssertTrue(picture("light.png").waitForExistence(timeout: 5))
        XCTAssertFalse(picture("gone.png").exists, "one that is gone opens nothing")
        tap(app.buttons["fewerImages"])
        XCTAssertTrue(picture("light.png").waitForNonExistence(timeout: 5))

        tap(picture("before.png"))
        let large = { (name: String) in app.images.matching(identifier: "largeImage")[name] }
        XCTAssertTrue(large("before.png").waitForExistence(timeout: 10), app.debugDescription)
        app.swipeLeft()
        becomes(large("after.png"), "isHittable == true")
        // Brought near, a swipe moves it instead of leaving it.
        large("after.png").doubleTap()
        keep(app, "near")
        app.swipeLeft(velocity: .slow)
        XCTAssertTrue(app.staticTexts["2 / 5"].exists)
        large("after.png").doubleTap()
        app.swipeLeft()
        XCTAssertTrue(app.staticTexts["3 / 5"].waitForExistence(timeout: 5))
        keep(app, "phone")
        app.swipeLeft()
        let gone = NSPredicate(format: "label CONTAINS 'it was removed'")
        XCTAssertTrue(app.staticTexts.matching(gone).firstMatch.waitForExistence(timeout: 5))
        keep(app, "gone")
        tap(app.navigationBars.buttons["Close"])
        tap(picture("after.png"))
        becomes(large("after.png"), "isHittable == true")
        app.swipeDown(velocity: .fast)
        XCTAssertTrue(large("after.png").waitForNonExistence(timeout: 5), "a pull closes it")
        becomes(picture("after.png"), "isHittable == true")
    }

    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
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

    /// A step there is alone opens its page, several open a list of them, and what was done
    /// stays once the Turn is over.
    @MainActor func testTheStepsOpenFromTheirRow() {
        let app = launch("done")
        let row = { (label: String) in
            app.buttons.matching(identifier: "steps")
                .matching(NSPredicate(format: "label CONTAINS %@", label)).firstMatch
        }
        tap(row("Ran 3 commands"))
        XCTAssertTrue(
            app.staticTexts["cargo clippy --all-targets"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(app.buttons.matching(identifier: "step").count, 3)
        tap(app.buttons["Close"].firstMatch)
        tap(row("diff_pane.rs"))
        let line = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "self.content.stale = resumed"))
        XCTAssertTrue(line.firstMatch.waitForExistence(timeout: 5), "an edit shows its diff")
    }

    @MainActor func testTheToDosOpenFromTheirTag() {
        let app = launch("working")
        tap(app.buttons["nowTags"])
        let todo = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "Do the same in the Diff Pane"))
        XCTAssertTrue(todo.firstMatch.waitForExistence(timeout: 5))
    }

    /// Its row opens its step, and the button on it stops that one alone.
    @MainActor func testABackgroundTaskOpensItsStepAndIsStopped() {
        let app = launch("working")
        tap(app.buttons["nowTags"])
        tap(app.staticTexts["Run the dev server"])
        let output = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "ready in 420 ms"))
        XCTAssertTrue(output.firstMatch.waitForExistence(timeout: 5))
        tap(app.navigationBars["Run"].buttons.firstMatch)
        // The row it is on is a button that has it, too.
        let stop = app.buttons.matching(identifier: "stopStep")
            .matching(NSPredicate(format: "label == %@", "Stop")).firstMatch
        XCTAssertTrue(stop.waitForExistence(timeout: 5))
        stop.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.1)).tap()
        XCTAssertTrue(stop.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Run clippy"].exists, "the list is still open")
    }

    @MainActor func testTheQueueIsTakenBackAndTheTurnInterrupted() {
        let app = launch("queued")
        tap(app.buttons.matching(identifier: "takeBack").firstMatch)
        let field = app.descendants(matching: .any)["message"]
        becomes(field, "value CONTAINS %@", "Once the tests pass")
        XCTAssertFalse(app.buttons["interrupt"].exists, "with a text, the button sends it")
        app.buttons["send"].press(forDuration: 1)
        tap(app.buttons["Queue"])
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

    /// Send goes into the Turn under way, and held down offers the queue.
    @MainActor func testSendSteers() {
        let app = launch("working")
        let field = app.descendants(matching: .any)["message"]
        tap(field)
        field.typeText("Stop there")
        tap(app.buttons["send"])
        XCTAssertTrue(said("Stop there", in: app).waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["takeBack"].exists, "it does not wait")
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

    @MainActor private func hold(_ words: String, _ item: String, in app: XCUIApplication) {
        let message = said(words, in: app)
        XCTAssertTrue(message.waitForExistence(timeout: 15))
        message.press(forDuration: 1)
        let item = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", item)).firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5))
        if item.isEnabled { tap(item) }
    }

    /// A Request gives the composer its place while a message is edited. What the Agent left
    /// running is asked about before the message goes.
    @MainActor func testAMessageIsEditedAndSentInItsPlace() {
        let app = launch("asks")
        hold("Do the first", "Edit", in: app)
        let field = app.descendants(matching: .any)["message"]
        becomes(field, "value CONTAINS %@", "Do the first")
        XCTAssertFalse(app.buttons["allow"].exists)
        tap(app.buttons["cancelEdit"])
        XCTAssertTrue(app.buttons["allow"].waitForExistence(timeout: 5), "as if nothing happened")

        hold("Do the first", "Edit", in: app)
        becomes(field, "hasKeyboardFocus == true")
        field.typeText(" Now.")
        tap(app.buttons["send"])
        XCTAssertTrue(app.staticTexts["Send the edited message?"].waitForExistence(timeout: 5))
        becomes(field, "value CONTAINS %@", "a test while you are at it. Now.")
        tap(
            app.buttons.matching(NSPredicate(format: "label == 'Send' AND identifier != 'send'"))
                .firstMatch)
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
        XCTAssertTrue(said("Now.", in: app).exists)
        XCTAssertFalse(said("The old content now stays", in: app).exists, "what came after is gone")
        XCTAssertFalse(app.buttons["cancelEdit"].exists)
    }

    @MainActor func testAnEditedMessageThatWaitsIsEditedAgain() {
        let app = launch("paused")
        tap(app.buttons.matching(identifier: "takeBack").firstMatch)
        XCTAssertTrue(app.buttons["cancelEdit"].waitForExistence(timeout: 5))
        becomes(
            app.descendants(matching: .any)["message"], "value == %@", "Show a placeholder instead")
    }

    @MainActor func testAConversationThatComesBackSaysSo() {
        let app = launch("restoring")
        let restoring = app.descendants(matching: .any)["restoring"]
        XCTAssertTrue(restoring.waitForExistence(timeout: 15))
        XCTAssertTrue(app.descendants(matching: .any)["message"].isHittable)
    }

    /// What is read stays where it is while the Agent writes, until the arrow is tapped, which
    /// takes what lands just beside it too.
    @MainActor func testTheArrowLeadsToTheEndAndNothingElseDoes() {
        let app = launch("writing")
        let list = app.descendants(matching: .any)["conversation"]
        XCTAssertTrue(list.waitForExistence(timeout: 15))
        let arrow = app.buttons["toEnd"]
        // The second and third are outside its circle.
        for (x, y) in [(0.5, 0.5), (0.08, 0.5), (0.5, 0.92), (0.7, 0.7)] {
            list.swipeDown()
            XCTAssertTrue(arrow.waitForExistence(timeout: 5), "\(x), \(y)")
            Thread.sleep(forTimeInterval: 2)
            XCTAssertTrue(arrow.exists, "it went back by itself")
            arrow.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)).tap()
            XCTAssertTrue(arrow.waitForNonExistence(timeout: 3), "no answer at \(x), \(y)")
            Thread.sleep(forTimeInterval: 1)
            XCTAssertFalse(arrow.exists, "it did not stay at the end")
        }
    }

    /// However little the list was moved up, what is read stays where it is.
    @MainActor func testWhatIsReadStaysAsTheAnswerBelowGrows() {
        let app = launch("writing")
        let list = app.descendants(matching: .any)["conversation"]
        XCTAssertTrue(list.waitForExistence(timeout: 15))
        let middle = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        for far in [12.0, 200] {
            middle.press(
                forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: far)),
                withVelocity: .slow, thenHoldForDuration: 0.2)
            XCTAssertTrue(app.buttons["toEnd"].waitForExistence(timeout: 3), "\(far)")
            // Any text there: how much was written by now depends on the machine.
            let shown = list.staticTexts.firstMatch
            let (text, was) = (String(shown.label.prefix(20)), shown.frame)
            let read = list.staticTexts.matching(
                NSPredicate(format: "label BEGINSWITH %@", text)
            ).firstMatch
            Thread.sleep(forTimeInterval: 2)
            XCTAssertTrue(app.buttons["toEnd"].exists, "\(far): it went back by itself")
            XCTAssertEqual(read.frame.minY, was.minY, accuracy: 1, "\(far)")
        }
    }

    /// An Agent cannot go back past what it shortened, but another Chat can begin there.
    @MainActor func testAMessageFromBeforeACompactionIsNotEdited() {
        let app = launch("marks")
        app.descendants(matching: .any)["conversation"].swipeDown()
        hold("The Preview Pane flickers", "Edit", in: app)
        let edit = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Edit'")).firstMatch
        XCTAssertFalse(edit.isEnabled)
        XCTAssertTrue(
            app.descendants(matching: .any).matching(
                NSPredicate(format: "label CONTAINS 'Fork it instead'")
            ).firstMatch.exists)
    }

    @MainActor func testAnAnswerIsForked() {
        let app = launch("editing")
        XCTAssertTrue(app.buttons["cancelEdit"].waitForExistence(timeout: 15))
        app.buttons["cancelEdit"].tap()
        hold("All tests and clippy pass", "Fork from Here", in: app)
        XCTAssertTrue(app.staticTexts["Pair a computer first."].waitForExistence(timeout: 5))
    }

    /// `/` lists the commands, and Condr's own opens what it chooses.
    @MainActor func testACommandIsChosenFromTheList() {
        let app = launch("done")
        let field = app.descendants(matching: .any)["message"]
        tap(field)
        field.typeText("/mod")
        tap(app.buttons.matching(identifier: "command").firstMatch)
        XCTAssertTrue(app.buttons["effort"].waitForExistence(timeout: 5), "the model's sheet")
        let fast = app.switches["fast"]
        XCTAssertEqual(fast.value as? String, "0")
        fast.switches.firstMatch.tap()
        let on = expectation(for: NSPredicate(format: "value == '1'"), evaluatedWith: fast)
        wait(for: [on], timeout: 5)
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
        // On a second line, which is part of the label from iOS 27 on.
        let height = app.buttons["New Terminal"].frame.height
        XCTAssertGreaterThan(chat.frame.height, height, "it says why")
        if #available(iOS 27, *) {
            XCTAssertTrue(chat.label.contains("Update Condr on jpdev first"))
        }
    }
}
