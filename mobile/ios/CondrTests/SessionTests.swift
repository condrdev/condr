import CondrKit
import Testing
import UIKit

@testable import Condr

struct SessionTests {
    @Test func anAgentElsewhereComingToNeedYouRaisesABanner() {
        let client = FakeClient(Fixture.world(.working))
        let (session, _, alerts, _) = Fixture.session(client)
        #expect(alerts.banner == nil)

        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].agent?.status = .blocked
            state.workspaces[Fixture.address]?[0].panes[0].agent?.detail = "Bash: rm -rf build"
            state.changes = [.device(address: Fixture.address)]
        }
        session.refresh()

        #expect(alerts.banner?.ref == Fixture.ref)
        #expect(alerts.banner?.title == "Claude needs you")
        #expect(alerts.banner?.detail == "Fix the thing · condr · desk")
        #expect(session.agents(.blocked).count == 1)
    }

    @Test func anAgentFirstSeenBlockedRaisesNothing() {
        let client = FakeClient(Fixture.world(.blocked, detail: "Bash: cargo test"))
        let (session, _, alerts, _) = Fixture.session(client)
        client.update { $0.changes = [.device(address: Fixture.address)] }
        session.refresh()
        #expect(alerts.banner == nil)
    }

    /// The Pane's page closes itself over a Pane it does not know, so a new one is read
    /// before it is opened (ADR 0112).
    @Test func aNewWorkspacesTerminalIsKnownOnceItIsMade() async throws {
        let client = FakeClient(Fixture.world(.idle))
        let (session, router, _, _) = Fixture.session(client)
        let ref = try await session.createWorkspace(
            Fixture.address, .open(path: "~/web"), agent: "claude")
        #expect(session.workspace(of: ref)?.name == "web")

        router.tab = .devices
        router.devicesPath = [.device(Fixture.address)]
        router.push(ref)
        #expect(router.devicesPath == [.device(Fixture.address), .pane(ref)])
        #expect(router.agentsPath.isEmpty)

        session.moveWorkspace(Fixture.address, 2, to: 0)
        #expect(session.workspaces[Fixture.address]?.map(\.id) == [2, 1])
        #expect(client.state.withLock { $0.asked.last } == "move 2 to 0")
    }

    @Test func aRefusedRequestIsShownInTheSheetThatAsked() async {
        let client = FakeClient(Fixture.world(.idle))
        client.update { $0.askFails = .Refused(message: "it is already there") }
        let (session, _, _, _) = Fixture.session(client)
        let asking = Asking()
        var made = false
        asking.run {
            _ = try await session.createTerminal(Fixture.address, 1, agent: nil)
            made = true
        }
        while asking.working { await Task.yield() }
        #expect(asking.error == "it is already there")
        #expect(!made)
    }

    @Test func thePaneOnScreenRaisesNoBanner() {
        let client = FakeClient(Fixture.world(.working))
        let (session, _, alerts, _) = Fixture.session(client)
        session.show(Fixture.ref, rows: 20, columns: 50, cellWidth: 0, cellHeight: 0)

        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].agent?.status = .done
            state.changes = [.device(address: Fixture.address)]
        }
        session.refresh()

        #expect(alerts.banner == nil)
    }

    @Test func showingAPaneSizesItAndLeavingGivesItBack() {
        let client = FakeClient(Fixture.world(.idle))
        let (session, _, _, _) = Fixture.session(client)
        session.show(Fixture.ref, rows: 0, columns: 0, cellWidth: 0, cellHeight: 0)
        session.show(Fixture.ref, rows: 18, columns: 44, cellWidth: 0, cellHeight: 0)
        session.hide(Fixture.ref)
        let shows = client.state.withLock { $0.shows }
        #expect(
            shows == [
                .init(address: Fixture.address, pane: 7, rows: 0, columns: 0),
                .init(address: Fixture.address, pane: 7, rows: 18, columns: 44),
                .init(address: nil, pane: 7, rows: 0, columns: 0),
            ])
        #expect(session.shown == nil)
    }

    @Test func theShownPanesScreenFollowsItsChanges() {
        let client = FakeClient(Fixture.world(.working))
        let (session, _, _, _) = Fixture.session(client)
        session.show(Fixture.ref, rows: 2, columns: 2, cellWidth: 0, cellHeight: 0)
        #expect(session.screen == nil)

        let screen = TerminalScreen(
            revision: 3, rows: 2, columns: 2, scrolledLines: 0, cells: [], cursor: nil,
            background: 0,
            mouseTracking: false, hasSelection: false, images: [])
        client.update { state in
            state.screens[Fixture.ref] = screen
            state.changes = [.terminal(address: Fixture.address, pane: 7)]
        }
        session.refresh()
        #expect(session.screen?.revision == 3)
    }

    @Test func aClipboardEventLandsOnThePasteboardWithANotice() {
        let client = FakeClient(Fixture.world(.working))
        let (session, _, alerts, _) = Fixture.session(client)
        client.update { $0.events = [.clipboard(text: "copied text")] }
        session.refresh()
        #expect(UIPasteboard.general.string == "copied text")
        #expect(alerts.notice == "Copied to clipboard")
    }

    @Test func anErrorEventBecomesTheErrorToast() {
        let client = FakeClient(Fixture.world(.working))
        let (session, _, alerts, _) = Fixture.session(client)
        client.update {
            $0.events = [.error(address: Fixture.address, message: "the connection closed")]
        }
        session.refresh()
        #expect(alerts.error == "the connection closed")
    }

    @Test func forgettingADeviceDropsItEverywhere() {
        let client = FakeClient(Fixture.world(.working))
        let store = SavedDeviceStore(defaults: Fixture.defaults())
        store.add(SavedDevice(address: Fixture.address, label: "desk"))
        let (session, router, _, _) = Fixture.session(client, saved: store)
        router.agentsPath = [.pane(Fixture.ref)]
        router.devicesPath = [.device(Fixture.address)]
        session.show(Fixture.ref, rows: 1, columns: 1, cellWidth: 0, cellHeight: 0)

        session.forget(Fixture.address)

        #expect(session.devices.isEmpty)
        #expect(session.workspaces[Fixture.address] == nil)
        #expect(session.shown == nil)
        #expect(store.devices.isEmpty)
        #expect(router.agentsPath.isEmpty)
        #expect(router.devicesPath.isEmpty)
        #expect(client.state.withLock { $0.forgotten } == [Fixture.address])
    }

    @Test func renamingADeviceRenamesItEverywhereAndKeepsABlankNameOut() {
        let client = FakeClient(Fixture.world(.working))
        let store = SavedDeviceStore(defaults: Fixture.defaults())
        store.add(SavedDevice(address: Fixture.address, label: "desk"))
        let (session, _, _, _) = Fixture.session(client, saved: store)

        session.rename(Fixture.address, to: "  studio ")
        #expect(session.device(Fixture.address)?.label == "studio")
        #expect(store.devices.map(\.label) == ["studio"])

        session.rename(Fixture.address, to: "   ")
        #expect(session.device(Fixture.address)?.label == "studio")
        #expect(store.devices.map(\.label) == ["studio"])
    }

    @Test func pairingKeepsTheDevice() async throws {
        let client = FakeClient()
        let (session, _, _, store) = Fixture.session(client)
        #expect(!session.paired)
        let device = try await session.pair(link: "tcp://key.invite@host:1", phoneName: "my iPhone")
        #expect(device.label == "desk", "the Server names the Device")
        #expect(session.paired)
        #expect(store.devices == [device])
        #expect(client.state.withLock { $0.names } == ["my iPhone"], "the phone's name went first")
        #expect(client.state.withLock { $0.pairs.map(\.1) } == [nil])
    }

    @Test func aRenameReachesEveryComputerAtOnce() async {
        let client = FakeClient()
        let (session, _, _, _) = Fixture.session(client)
        await session.rename("Rocky's iPhone")
        #expect(client.state.withLock { $0.names } == ["Rocky's iPhone"])
        #expect(client.state.withLock { $0.lifecycle } == ["suspend", "resume"])
    }

    @Test func aBadLinkIsRefusedInTheLibrarysWords() async {
        let client = FakeClient()
        let (session, _, _, store) = Fixture.session(client)
        let pairing = Pairing(
            session: session, preferences: Preferences(defaults: Fixture.defaults()),
            link: "http://nope", name: "x")
        while pairing.phase == .pairing { await Task.yield() }
        #expect(pairing.phase == .failed("not a link"))
        #expect(store.devices.isEmpty)
    }

    @Test func inputGoesToTheShownPane() {
        let client = FakeClient(Fixture.world(.blocked, detail: "Bash: ls"))
        let (session, _, _, _) = Fixture.session(client)
        session.send(key: .enter)
        #expect(client.state.withLock { $0.keys.isEmpty }, "nothing is sent before a Pane is shown")
        session.show(Fixture.ref, rows: 10, columns: 40, cellWidth: 0, cellHeight: 0)
        session.send(key: .character(text: "c"), control: true)
        session.send(text: "yes")
        session.wheel(row: 2, column: 5, lines: 3)
        session.scrollToBottom()
        session.paste(text: "a\nb")
        session.submit(text: "ship it\nplease")
        session.click(row: 1, column: 2)
        session.selectWord(row: 0, column: 4)
        session.selectRange(from: (0, 4), to: (2, 1))
        session.copySelection()
        session.clearSelection()
        let state = client.state.withLock { $0 }
        #expect(state.keys.map(\.1) == [true])
        #expect(state.texts == ["yes"])
        #expect(state.scrolls == [3, 0])
        #expect(state.pastes == ["a\nb"])
        #expect(state.submits == ["ship it\nplease"])
        #expect(state.clicks.map { [$0.0, $0.1] } == [[1, 2]])
        #expect(state.selections == ["word 0:4", "range 0:4-2:1", "copy", "clear"])
    }
}
