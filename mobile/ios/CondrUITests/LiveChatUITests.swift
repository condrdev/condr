import XCTest

/// Chats of a real Server whose Agents are the stand-in CLI (`fake-agent` as `claude`, ADR
/// 0115, "Tests"), with a Workspace named "app":
/// `TEST_RUNNER_CONDR_CHAT_CODE=<condr server invite's code>
/// TEST_RUNNER_CONDR_ADDRESS=127.0.0.1:<port> xcodebuild test`. The simulator needs a photo
/// (`simctl addmedia`) and a file `notes.txt` on its "On My iPhone", the Server for a group chat
/// (ADR 0120) a Team whose Members are `lead` and `test`. Skipped without a code.
final class LiveChatUITests: XCTestCase {
    private var environment: [String: String] { ProcessInfo.processInfo.environment }

    /// The app at the Devices tab, paired once.
    @MainActor private func paired() throws -> XCUIApplication {
        guard let code = environment["CONDR_CHAT_CODE"], let address = environment["CONDR_ADDRESS"]
        else { throw XCTSkip("set TEST_RUNNER_CONDR_CHAT_CODE and _ADDRESS to use a real Server") }
        continueAfterFailure = false
        addTeardownBlock { @MainActor in self.shot("end") }
        let app = XCUIApplication()
        app.launch()
        let welcome = app.buttons["Pair with Your Computer"]
        if welcome.waitForExistence(timeout: 5) {
            welcome.tap()
            // A phone without a camera offers the code first.
            let instead = app.buttons["Enter a Code Instead"]
            (instead.waitForExistence(timeout: 3) ? instead : app.buttons["Enter a Code"]).tap()
            let field = app.descendants(matching: .any)["pairingCode"]
            XCTAssertTrue(field.waitForExistence(timeout: 5))
            field.tap()
            let introduction = app.otherElements["UIContinuousPathIntroductionView"]
            if introduction.waitForExistence(timeout: 2) { introduction.buttons["Continue"].tap() }
            field.typeText(code)
            let place = app.descendants(matching: .any)["pairingAddress"]
            place.tap()
            place.typeText(address)
            app.navigationBars["Enter a Code"].buttons["Continue"].tap()
            XCTAssertTrue(app.textFields["Name"].waitForExistence(timeout: 20))
            app.buttons["Continue"].tap()
            // Don't Allow keeps the run off Condr Cloud.
            let decline = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts
                .buttons.firstMatch
            if decline.waitForExistence(timeout: 15) { decline.tap() }
            let done = app.buttons["Show My Agents"]
            XCTAssertTrue(done.waitForExistence(timeout: 30))
            done.tap()
        }
        app.tabBars.buttons["Devices"].tap()
        return app
    }

    @MainActor private func element(_ id: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    @MainActor private func element(labelled label: String, in app: XCUIApplication)
        -> XCUIElement
    {
        app.descendants(matching: .any)[label].firstMatch
    }

    /// Taps it once it is there and takes taps.
    @MainActor private func tap(_ element: XCUIElement, _ seconds: Double = 20) {
        XCTAssertTrue(element.waitForExistence(timeout: seconds), "\(element)")
        expectation(for: NSPredicate(format: "isHittable == true"), evaluatedWith: element)
        waitForExpectations(timeout: 10)
        element.tap()
    }

    @MainActor private func shot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        (attachment.name, attachment.lifetime) = (name, .keepAlways)
        add(attachment)
    }

    @MainActor private func openMenu(_ app: XCUIApplication, _ item: String) {
        let menu = app.buttons["app Actions"]
        if !menu.waitForExistence(timeout: 5) {
            app.collectionViews.buttons.firstMatch.tap()
        }
        tap(menu)
        tap(app.buttons[item])
    }

    @MainActor private func newChat() throws -> XCUIApplication {
        let app = try paired()
        openMenu(app, "New Chat")
        let trust = app.buttons["Trust"]
        if trust.waitForExistence(timeout: 5) {
            shot("trust")
            trust.tap()
        }
        XCTAssertTrue(element("message", in: app).waitForExistence(timeout: 20))
        return app
    }

    @MainActor private func say(_ words: String, in app: XCUIApplication) {
        tap(element("message", in: app))
        element("message", in: app).typeText(words)
        tap(app.buttons["send"])
    }

    /// What the Agent asks after that, with the keyboard still up, waits on a bar.
    @MainActor private func ask(_ words: String, in app: XCUIApplication) {
        say(words, in: app)
        tap(element("requestBar", in: app), 40)
    }

    /// A Turn that is over leaves what was said and done, and nothing under way.
    @MainActor private func ended(_ app: XCUIApplication) {
        expectation(
            for: NSPredicate(format: "exists == false"),
            evaluatedWith: element("running", in: app))
        waitForExpectations(timeout: 40)
    }

    @MainActor func testStepsAndFiles() throws {
        let app = try newChat()
        shot("empty")
        say("scenario command", in: app)
        tap(app.buttons["steps"].firstMatch, 40)
        XCTAssertTrue(app.buttons["Copy"].firstMatch.waitForExistence(timeout: 10))
        shot("step")
        tap(app.buttons["BackButton"].firstMatch)
        tap(app.buttons["Close"].firstMatch)
        ask("scenario edit", in: app)
        tap(app.buttons["allow"], 40)
        // It asks for each of its two edits.
        if app.buttons["allow"].waitForExistence(timeout: 5) { app.buttons["allow"].tap() }
        tap(app.buttons["changedFile"], 40)
        shot("file")
    }

    @MainActor func testEachKindOfRequest() throws {
        let app = try newChat()
        ask("scenario permission-allow", in: app)
        XCTAssertTrue(app.buttons["allow"].waitForExistence(timeout: 40))
        shot("permission")
        tap(app.buttons["allow"])
        ended(app)

        ask("scenario permission-deny", in: app)
        tap(app.buttons["deny"], 40)
        tap(element("reason", in: app))
        element("reason", in: app).typeText("Use the other branch")
        tap(app.buttons["denyWithReason"])
        ended(app)

        ask("scenario question", in: app)
        tap(
            app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'answer-'")).firstMatch,
            40)
        shot("question")
        tap(app.buttons["nextQuestion"])
        tap(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'answer-'")).firstMatch)
        tap(app.buttons["nextQuestion"])
        ended(app)

        ask("scenario plan", in: app)
        tap(app.buttons["deny"], 40)
        shot("plan")
        tap(element("reason", in: app))
        element("reason", in: app).typeText("Name the file")
        tap(app.buttons["denyWithReason"])
        tap(app.buttons["allow"], 40)
        ended(app)
        shot("requests")
    }

    @MainActor func testInterruptingAndTheQueue() throws {
        let app = try newChat()
        say("scenario interrupt-command", in: app)
        XCTAssertTrue(element("running", in: app).waitForExistence(timeout: 20))
        say("scenario answer", in: app)
        say("and then this", in: app)
        XCTAssertTrue(app.buttons["takeBack"].firstMatch.waitForExistence(timeout: 10))
        shot("queue")
        tap(app.buttons.matching(identifier: "takeBack").element(boundBy: 1))
        XCTAssertTrue(app.buttons["send"].waitForExistence(timeout: 10), "its text is back")
        shot("taken-back")
        element("message", in: app).tap()
        element("message", in: app).typeText(
            String(repeating: XCUIKeyboardKey.delete.rawValue, count: 13))
        tap(app.buttons["interrupt"])
        XCTAssertTrue(app.buttons["Continue"].waitForExistence(timeout: 20), "the queue waits")
        shot("interrupted")
        tap(app.buttons["Continue"])
        XCTAssertTrue(app.buttons["Continue"].waitForNonExistence(timeout: 10))
        ended(app)
        shot("queue-went-on")
    }

    @MainActor func testAPhotoAndAFileAreSentAndTheBackgroundSurvived() throws {
        let app = try newChat()
        tap(app.buttons["add"])
        tap(app.buttons["Photos"])
        let photo = app.images.matching(NSPredicate(format: "label BEGINSWITH 'Photo'")).firstMatch
        XCTAssertTrue(photo.waitForExistence(timeout: 20))
        photo.tap()
        tap(app.navigationBars.buttons["Add"].firstMatch)
        tap(app.buttons["add"])
        tap(app.buttons["Files"])
        let file = app.cells.matching(NSPredicate(format: "label BEGINSWITH 'notes'")).firstMatch
        if !file.waitForExistence(timeout: 5) {
            tap(app.tabBars.buttons["Browse"].firstMatch)
            let phone = app.cells.matching(NSPredicate(format: "label BEGINSWITH 'On My'"))
                .firstMatch
            if phone.waitForExistence(timeout: 5) { phone.tap() }
        }
        tap(file)
        if app.buttons["Open"].exists { app.buttons["Open"].tap() }
        // The Device numbers it when it has one already.
        let sent = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'notes'"))
        XCTAssertTrue(sent.firstMatch.waitForExistence(timeout: 20))
        shot("attached")
        tap(element("message", in: app))
        element("message", in: app).typeText("scenario image")
        tap(app.buttons["send"])
        ended(app)
        shot("photo")

        XCUIDevice.shared.press(.home)
        sleep(3)
        app.activate()
        say("scenario answer", in: app)
        XCTAssertTrue(app.buttons["Copy"].firstMatch.waitForExistence(timeout: 40))
        shot("back")
    }

    @MainActor func testZAPastConversationGoesOn() throws {
        let app = try newChat()
        say("scenario answer", in: app)
        ended(app)
        tap(app.navigationBars.buttons["More"].firstMatch)
        tap(app.buttons["Close Chat"])
        let sure = app.buttons.matching(identifier: "Close Chat").firstMatch
        if sure.waitForExistence(timeout: 3) { sure.tap() }

        openMenu(app, "Past Conversations")
        let past = app.buttons.matching(
            NSPredicate(
                format: "identifier == 'pastConversation' AND NOT label CONTAINS 'Already open'")
        ).firstMatch
        XCTAssertTrue(past.waitForExistence(timeout: 20))
        shot("past")
        past.tap()
        XCTAssertTrue(element("message", in: app).waitForExistence(timeout: 20))
        XCTAssertTrue(element(labelled: "Sorting a list", in: app).waitForExistence(timeout: 20))
        say("scenario command", in: app)
        XCTAssertTrue(app.buttons["steps"].firstMatch.waitForExistence(timeout: 40))
        shot("past-went-on")
    }

    @MainActor private func newTerminal(_ agent: String) throws -> XCUIApplication {
        let app = try paired()
        openMenu(app, "New Terminal")
        // Not the tab bar's Agents. The last one picked is picked already.
        let picker = NSPredicate(
            format: "label BEGINSWITH 'Agent' AND NOT label BEGINSWITH 'Agents'")
        tap(app.buttons.matching(picker).firstMatch)
        tap(app.buttons[agent])
        tap(element("confirm", in: app))
        XCTAssertTrue(element("draft", in: app).waitForExistence(timeout: 20))
        return app
    }

    @MainActor private func type(_ line: String, in app: XCUIApplication) {
        tap(element("draft", in: app))
        element("draft", in: app).typeText(line)
        tap(app.buttons["sendReply"])
    }

    @MainActor private func change(to side: String, in app: XCUIApplication) {
        // Not offered while the Agent is at work.
        for _ in 0..<20 {
            tap(app.navigationBars.buttons["More"].firstMatch)
            if app.buttons["Continue in \(side)"].waitForExistence(timeout: 2) { break }
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.6)).tap()
        }
        app.buttons["Continue in \(side)"].tap()
    }

    @MainActor func testAConversationGoesToAChatAndBack() throws {
        let app = try newTerminal("Claude")
        sleep(3)
        type("scenario answer", in: app)
        sleep(2)
        change(to: "Chat", in: app)
        XCTAssertTrue(element("message", in: app).waitForExistence(timeout: 30))
        XCTAssertTrue(element(labelled: "Sorting a list", in: app).waitForExistence(timeout: 20))
        shot("in-chat")
        say("scenario command", in: app)
        ended(app)
        change(to: "Terminal", in: app)
        XCTAssertTrue(element("draft", in: app).waitForExistence(timeout: 30))
        shot("in-terminal")
    }

    /// Answers what a Member asks, which the keyboard has wait on a bar.
    @MainActor private func answer(_ id: String, in app: XCUIApplication) {
        let bar = element("requestBar", in: app)
        if bar.waitForExistence(timeout: 20) { bar.tap() }
        shot(id)
        // It takes no tap as it comes.
        Thread.sleep(forTimeInterval: 1)
        tap(app.buttons[id], 20)
    }

    @MainActor func testAGroupChat() throws {
        let app = try paired()
        openMenu(app, "New Group Chat")
        shot("teams")
        tap(app.buttons["team"].firstMatch)
        XCTAssertTrue(app.buttons["crew-lead"].waitForExistence(timeout: 20))
        shot("group")
        say("hello", in: app)
        // Asked once in a folder.
        if element("requestBar", in: app).waitForExistence(timeout: 10) {
            answer("trust", in: app)
        }
        XCTAssertTrue(app.buttons["speaker"].waitForExistence(timeout: 30), "the Leader answers")
        shot("answered")

        say("@test scenario permission-allow", in: app)
        answer("allow", in: app)
        let allowed = app.staticTexts.matching(
            NSPredicate(format: "label BEGINSWITH 'You allowed test'")
        ).firstMatch
        XCTAssertTrue(allowed.waitForExistence(timeout: 20))
        shot("allowed")

        tap(element("groupTitle", in: app))
        shot("members")
        tap(app.buttons["member-test"])
        XCTAssertTrue(
            element(labelled: "From you · group chat", in: app).waitForExistence(timeout: 20))
        shot("member")
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(allowed.waitForExistence(timeout: 20), "back in the group")

        tap(app.buttons["More"].firstMatch)
        tap(app.buttons["Close Group Chat"].firstMatch)
        shot("close")
        tap(app.buttons["Close Group Chat"].firstMatch)
        XCTAssertTrue(element("groupTitle", in: app).waitForNonExistence(timeout: 20))
    }
}
