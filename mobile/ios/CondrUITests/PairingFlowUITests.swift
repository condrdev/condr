import XCTest

final class PairingFlowUITests: XCTestCase {
    @MainActor func testTheWelcomeOffersPairing() {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", "welcome", "-static", "YES"]
        app.launch()
        XCTAssertTrue(app.buttons["Pair with Your Computer"].waitForExistence(timeout: 15))
        attach(app, "Welcome")
    }

    @MainActor func testThePairingPageOffersADemoAndReturnsWithoutPairing() {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", "pair", "-static", "YES"]
        app.launch()
        let demo = app.buttons["tryDemo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 15))
        XCTAssertTrue(demo.isHittable, "the demo is visible beside the pairing actions")
        attach(app, "Pairing with demo entry")
        demo.tap()

        XCTAssertTrue(app.staticTexts["Demo Mode"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Needs you"].exists)
        attach(app, "Demo home")
        app.staticTexts["Implement statistics page"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Escape"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["exitDemo"].isHittable, "the terminal also offers an exit")
        app.buttons["exitDemo"].tap()

        XCTAssertTrue(app.buttons["Scan Code"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Enter a Code Instead"].exists)
        XCTAssertFalse(app.tabBars.buttons["Agents"].exists, "sample Devices were not paired")

        demo.tap()
        XCTAssertTrue(app.staticTexts["Needs you"].waitForExistence(timeout: 5))
        app.tabBars.buttons["Devices"].tap()
        app.buttons["Pair a Computer"].tap()
        XCTAssertTrue(app.buttons["Scan Code"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Enter a Code Instead"].exists)
        XCTAssertFalse(app.staticTexts["Demo Mode"].exists)
        XCTAssertFalse(app.buttons["exitDemo"].exists)
        XCTAssertFalse(app.tabBars.buttons["Devices"].exists, "sample Devices were dismissed")
    }

    @MainActor func testAddingAComputerDoesNotOfferADemo() {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", "devices", "-static", "YES"]
        app.launch()
        XCTAssertTrue(app.buttons["Pair a Computer"].waitForExistence(timeout: 15))
        app.buttons["Pair a Computer"].tap()
        XCTAssertTrue(app.buttons["Scan Code"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Enter a Code Instead"].exists)
        XCTAssertFalse(app.buttons["tryDemo"].exists)
        attach(app, "Additional pairing without demo")
        XCTAssertTrue(app.buttons["Cancel"].waitForExistence(timeout: 5))
        app.buttons["Cancel"].tap()
        XCTAssertTrue(app.buttons["Pair a Computer"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.tabBars.buttons["Devices"].isSelected)
    }

    @MainActor func testAPairingCodeIsCheckedThenRedeemedForItsLink() {
        let app = XCUIApplication()
        app.launchArguments = ["-scene", "pair", "-static", "YES"]
        app.launch()
        let instead = app.buttons["Enter a Code Instead"]
        XCTAssertTrue(instead.waitForExistence(timeout: 15))
        instead.tap()
        let code = app.descendants(matching: .any)["pairingCode"]
        XCTAssertTrue(code.waitForExistence(timeout: 5))
        XCTAssertTrue(
            app.descendants(matching: .any)["pairingAddress"].exists,
            "a code may name the address to reach Direct")
        // The link has a field of its own, a switch away.
        let switcher = app.buttons["pairingSwitch"]
        switcher.tap()
        XCTAssertTrue(app.descendants(matching: .any)["pairingLink"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.navigationBars["Paste a Link"].exists)
        switcher.tap()
        XCTAssertTrue(code.waitForExistence(timeout: 5))
        code.tap()
        // The keyboard's first appearance may introduce slide to type, with a Continue of its own.
        let introduction = app.otherElements["UIContinuousPathIntroductionView"]
        if introduction.waitForExistence(timeout: 2) { introduction.buttons["Continue"].tap() }
        code.typeText("k7qf")
        XCTAssertEqual(code.value as? String, "K7QF", "the cells take the code in capitals")
        let next = app.navigationBars["Enter a Code"].buttons["Continue"]
        next.tap()
        XCTAssertTrue(
            app.staticTexts["A pairing code has 8 letters and digits, like K7QF-2M9X."]
                .waitForExistence(timeout: 5))
        attach(app, "A pairing code too short")
        code.typeText("-2m9x")
        next.tap()
        // The demo's Device holds every code; the flow goes on to name the phone.
        XCTAssertTrue(app.textFields["Name"].waitForExistence(timeout: 10))
    }

    @MainActor private func attach(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

}
