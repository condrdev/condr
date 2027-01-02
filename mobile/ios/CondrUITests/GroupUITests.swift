import XCTest

/// The demo's sample group chat (ADR 0120), which answers but sends nothing anywhere.
final class GroupUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    @MainActor private func launch(_ state: String, scene: String = "group") -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", scene, "-group", state]
        app.launch()
        return app
    }

    @MainActor private func element(_ id: String, _ app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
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

    @MainActor private func said(_ words: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any)["conversation"].descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        // What slides in has come to rest.
        Thread.sleep(forTimeInterval: 1)
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    @MainActor func testWhatTheMembersAskIsAnsweredInTheComposersPlace() {
        let app = launch("request")
        let asker = element("asker", app)
        XCTAssertTrue(asker.waitForExistence(timeout: 15))
        XCTAssertEqual(asker.label, "dev", "who asked first")
        XCTAssertFalse(element("message", app).exists)
        XCTAssertTrue(app.staticTexts["1 / 2"].exists)
        keep(app, "request")
        tap(app.buttons["nextAsked"])
        becomes(element("asker", app), "label == 'test'")
        tap(app.buttons["previousAsked"])
        becomes(element("asker", app), "label == 'dev'")

        tap(app.buttons["foldRequest"])
        XCTAssertTrue(element("message", app).waitForExistence(timeout: 5))
        keep(app, "requestFolded")
        tap(app.buttons["requestBar"])
        tap(app.buttons["allow"])
        becomes(element("asker", app), "label == 'test'")
        XCTAssertFalse(app.buttons["nextAsked"].exists, "the only one left")
        XCTAssertTrue(said("You allowed dev: sqlx", in: app).waitForExistence(timeout: 5))
        // The next one takes no tap meant for the last.
        Thread.sleep(forTimeInterval: 1)
        tap(app.buttons["allow"])
        XCTAssertTrue(element("message", app).waitForExistence(timeout: 5))
        XCTAssertTrue(element("atWork", app).waitForExistence(timeout: 5))
    }

    @MainActor func testAMembersFolderIsTrusted() {
        let app = launch("trust")
        keep(app, "trust")
        tap(app.buttons["trust"])
        XCTAssertTrue(element("message", app).waitForExistence(timeout: 5))
    }

    @MainActor func testAMessageGoesToWhomItNames() {
        let app = launch("done")
        let field = element("message", app)
        let goes = element("goes", app)
        tap(field)
        XCTAssertEqual(goes.label, "To lead", "the Leader, where it names nobody")
        field.typeText("@")
        XCTAssertTrue(app.buttons["person"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(app.buttons.matching(identifier: "person").count, 5, "four, and all")
        keep(app, "mention")
        field.typeText("auth")
        XCTAssertTrue(app.buttons["file"].firstMatch.waitForExistence(timeout: 5), "files too")
        XCTAssertFalse(app.buttons["person"].exists)
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 4) + "re")
        tap(app.buttons["person"].firstMatch)
        becomes(field, "value == '@review '")
        becomes(goes, "label == 'To review'")
        field.typeText("is it good?")
        keep(app, "written")
        tap(app.buttons["send"])
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
        becomes(goes, "label == 'To lead'")

        // Chosen without writing a name.
        tap(goes)
        keep(app, "goes")
        tap(app.buttons["all"])
        becomes(field, "value == '@all '")
        becomes(goes, "label == 'To all'")
    }

    @MainActor func testAMessageIsRepliedTo() {
        let app = launch("working")
        let message = said("All 3 fail", in: app)
        XCTAssertTrue(message.waitForExistence(timeout: 15))
        message.press(forDuration: 1)
        XCTAssertTrue(app.buttons["Copy"].waitForExistence(timeout: 5))
        keep(app, "held")
        tap(app.buttons["Reply"])
        XCTAssertTrue(app.buttons["cancelReply"].waitForExistence(timeout: 5))
        becomes(element("goes", app), "label == 'To test'")
        keep(app, "reply")
        tap(app.buttons["cancelReply"])
        becomes(element("goes", app), "label == 'To lead'")
        XCTAssertFalse(app.buttons["cancelReply"].exists)
    }

    @MainActor func testTheMembersOpenFromTheTitleAndEachOnAPageOfItsOwn() {
        let app = launch("working")
        keep(app, "working")
        tap(element("groupTitle", app))
        XCTAssertTrue(app.buttons["member-lead"].waitForExistence(timeout: 5))
        keep(app, "members")
        tap(element("addMember", app))
        tap(app.buttons["review"].firstMatch)
        XCTAssertTrue(app.buttons["member-review-2"].waitForExistence(timeout: 5))
        app.buttons["member-review-2"].press(forDuration: 1)
        tap(app.buttons["Remove from Group Chat"])
        tap(app.buttons["Remove"].firstMatch)
        XCTAssertTrue(app.buttons["member-review-2"].waitForNonExistence(timeout: 5))

        tap(app.buttons["member-dev"])
        XCTAssertTrue(said("once you are signed in", in: app).waitForExistence(timeout: 10))
        XCTAssertTrue(said("From lead", in: app).exists)
        keep(app, "member")
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(element("atWork", app).waitForExistence(timeout: 10), "back in the group")
        XCTAssertTrue(said("review-2 was removed", in: app).waitForExistence(timeout: 5))

        tap(element("atWork", app))
        tap(app.buttons["stopAll"])
        XCTAssertTrue(said("You stopped every Member", in: app).waitForExistence(timeout: 5))
        XCTAssertFalse(element("atWork", app).exists)
    }

    @MainActor func testAMemberOpensFromWhatItDid() {
        let app = launch("done")
        XCTAssertTrue(app.buttons["memberFiles"].waitForExistence(timeout: 15))
        keep(app, "done")
        tap(app.buttons["memberFiles"])
        let itsOwn = said("once you are signed in", in: app)
        XCTAssertTrue(itsOwn.waitForExistence(timeout: 10))
        // A swipe back that is given up leaves it as it was.
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
        edge.press(
            forDuration: 0.1, thenDragTo: edge.withOffset(CGVector(dx: 90, dy: 0)),
            withVelocity: .slow, thenHoldForDuration: 0.5)
        keep(app, "swipe given up")
        XCTAssertTrue(itsOwn.exists)
        app.navigationBars.buttons.firstMatch.tap()
        // A name in a text, which begins with it.
        let named = said("@review changed", in: app)
        XCTAssertTrue(named.waitForExistence(timeout: 10))
        named.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 30, dy: 10)).tap()
        XCTAssertTrue(said("From lead", in: app).waitForExistence(timeout: 10))
    }

    @MainActor func testAPausedGroupGoesOn() {
        let app = launch("paused")
        XCTAssertTrue(app.buttons["continue"].waitForExistence(timeout: 15))
        keep(app, "paused")
        let field = element("message", app)
        tap(field)
        field.typeText("Go on")
        tap(app.buttons["send"])
        XCTAssertTrue(app.buttons["takeBack"].waitForExistence(timeout: 5), "it waits")
        tap(app.buttons["continue"])
        XCTAssertTrue(said("nothing was sent", in: app).waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["continue"].exists)
    }

    @MainActor func testAMessageThatWaitsIsTakenBack() {
        let app = launch("queued")
        XCTAssertTrue(app.buttons["takeBack"].waitForExistence(timeout: 15))
        XCTAssertFalse(element("atWork", app).exists, "nobody else is")
        keep(app, "queued")
        tap(element("awaited", app))
        XCTAssertTrue(said("From lead", in: app).waitForExistence(timeout: 10), "its Chat")
        app.navigationBars.buttons.firstMatch.tap()
        tap(app.buttons["takeBack"])
        becomes(element("message", app), "value == 'Put it in the changelog too'")
    }

    @MainActor func testWhatFailedIsTriedAgain() {
        let app = launch("failed")
        XCTAssertTrue(app.buttons["Retry"].waitForExistence(timeout: 15))
        keep(app, "failed")
        tap(app.buttons["Retry"])
        XCTAssertTrue(app.buttons["Retry"].waitForNonExistence(timeout: 5))
        XCTAssertTrue(element("atWork", app).waitForExistence(timeout: 5))
    }

    @MainActor func testAnEmptyGroupShowsItsMembers() {
        let app = launch("empty")
        XCTAssertTrue(app.buttons["crew-lead"].waitForExistence(timeout: 15))
        keep(app, "empty")
        tap(app.buttons["crew-test"])
        XCTAssertTrue(said("From lead", in: app).waitForExistence(timeout: 10))
    }

    @MainActor func testTheListsShowAGroupAsOne() {
        let app = launch("request", scene: "agents")
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Full-stack team'"))
            .firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15))
        XCTAssertTrue(row.label.contains("sqlx"), "what is asked: \(row.label)")
        keep(app, "agents")
        tap(row)
        XCTAssertTrue(element("asker", app).waitForExistence(timeout: 10))
    }

    @MainActor func testAWorkspaceStartsOneWithATeamAndClosesIt() {
        let app = launch("working", scene: "device")
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Full-stack team'"))
            .firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15))
        XCTAssertTrue(row.label.contains("dev, test"), row.label)
        keep(app, "device")
        tap(app.buttons["condr Actions"])
        XCTAssertTrue(app.buttons["New Group Chat"].waitForExistence(timeout: 5))
        keep(app, "workspaceMenu")
        tap(app.buttons["New Group Chat"])
        XCTAssertTrue(app.buttons["team"].firstMatch.waitForExistence(timeout: 5))
        keep(app, "teams")
        tap(app.buttons["team"].firstMatch)
        // The demo starts none, and says so where it was asked.
        XCTAssertTrue(app.staticTexts["Pair a computer first."].waitForExistence(timeout: 5))
        keep(app, "teamsRefused")
        tap(app.navigationBars["New Group Chat"].buttons["Close"])

        tap(row)
        XCTAssertTrue(element("groupTitle", app).waitForExistence(timeout: 10))
        tap(app.buttons["More"].firstMatch)
        tap(app.buttons["Close Group Chat"].firstMatch)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label BEGINSWITH 'dev, test are at work and will be'")
            ).firstMatch.waitForExistence(timeout: 5))
        keep(app, "close")
    }
}
