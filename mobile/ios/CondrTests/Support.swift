import CondrKit
import Foundation
import Synchronization

@testable import Condr

/// The library's shape under a test's control: what it answers, and what it was asked.
nonisolated final class FakeClient: CompanionProtocol {
    nonisolated struct Shown: Equatable {
        let address: String?
        let pane: UInt64
        let rows: UInt16
        let columns: UInt16
    }

    nonisolated struct State {
        var devices: [DeviceView] = []
        var workspaces: [String: [WorkspaceView]] = [:]
        var screens: [PaneRef: TerminalScreen] = [:]
        var changes: [Change] = []
        var events: [Event] = []
        var shows: [Shown] = []
        var keys: [(Key, Bool)] = []
        var texts: [String] = []
        var forgotten: [String] = []
        var pairs: [(String, String?)] = []
        /// Each code redeemed, with the address or Device id it was redeemed at.
        var redeemed: [(code: String, address: String?, device: String?)] = []
        /// What the next redemption throws, if anything.
        var redeemFails: MobileError?
        var names: [String] = []
        var scrolls: [Int32] = []
        var clicks: [(UInt16, UInt16)] = []
        var pastes: [String] = []
        var submits: [String] = []
        var selections: [String] = []
        var lifecycle: [String] = []
        var pushes: [Bool] = []
        /// What was asked of the Workspaces, in words.
        var asked: [String] = []
        /// The Chats that can be opened, and each Pane one was opened for.
        var chat: Chat?
        var group: CondrKit.Group?
        var opened: [UInt64] = []
        /// What the next request that is waited on throws, if anything.
        var askFails: MobileError?
    }

    let state: Mutex<State>

    init(_ state: State = State()) {
        self.state = Mutex(state)
    }

    func update(_ change: (inout State) -> Void) {
        state.withLock { change(&$0) }
    }

    func shutdown() { state.withLock { $0.lifecycle.append("shutdown") } }
    func resume() { state.withLock { $0.lifecycle.append("resume") } }
    func suspend() { state.withLock { $0.lifecycle.append("suspend") } }
    func setActive(active: Bool) {
        state.withLock { $0.lifecycle.append(active ? "active" : "inactive") }
    }
    func networkChanged() { state.withLock { $0.lifecycle.append("network") } }
    func takeChanges() -> [Change] {
        state.withLock { state in
            let taken = state.changes
            state.changes = []
            return taken
        }
    }
    func takeEvents() -> [Event] {
        state.withLock { state in
            let taken = state.events
            state.events = []
            return taken
        }
    }
    func devices() -> [DeviceView] { state.withLock { $0.devices } }

    func needsYou() -> [NeedsYouItem] {
        state.withLock { state in
            state.devices.filter { $0.status == .connected }.flatMap { device in
                (state.workspaces[device.address] ?? []).flatMap { workspace in
                    workspace.panes.compactMap { pane -> NeedsYouItem? in
                        guard let agent = pane.agent, agent.status.needsYou
                        else { return nil }
                        return NeedsYouItem(
                            address: device.address, device: device.label,
                            workspace: workspace.name,
                            pane: pane.id, kind: agent.kind, agent: agent.label,
                            detail: agent.detail, group: pane.group)
                    }
                }
            }
        }
    }

    func workspaces(address: String) -> [WorkspaceView] {
        state.withLock { $0.workspaces[address] ?? [] }
    }

    func setName(name: String) { state.withLock { $0.names.append(name) } }
    func setPush(push: Bool) { state.withLock { $0.pushes.append(push) } }
    func cloudToken() -> String { "signed" }

    func pair(link: String, label: String?) throws -> SavedDevice {
        try state.withLock { state in
            guard link.hasPrefix("tcp://") || link.hasPrefix("p2p://") else {
                throw MobileError.Invalid(message: "not a link")
            }
            state.pairs.append((link, label))
            let address = String(link.prefix(while: { $0 != "." }))
            let device = DeviceView(
                address: address, deviceId: address, label: label ?? "desk", status: .connected)
            state.devices.append(device)
            return SavedDevice(address: device.address, label: device.label)
        }
    }

    func redeemCode(code: String, address: String?, device: String?) throws -> String {
        try state.withLock { state in
            state.redeemed.append((code, address, device))
            if let error = state.redeemFails { throw error }
            return "p2p://desk.secret"
        }
    }

    func forget(address: String) {
        state.withLock { state in
            state.forgotten.append(address)
            state.devices.removeAll { $0.address == address }
        }
    }

    func rename(address: String, label: String) {
        state.withLock { state in
            guard let index = state.devices.firstIndex(where: { $0.address == address }) else {
                return
            }
            state.devices[index].label = label
        }
    }

    func terminal(address: String, pane: UInt64) -> TerminalScreen? {
        state.withLock { $0.screens[PaneRef(address: address, pane: pane)] }
    }

    func terminalImage(key: String) -> Data? { nil }

    func showPane(
        address: String?, pane: UInt64, rows: UInt16, columns: UInt16, cellWidth: UInt16,
        cellHeight: UInt16
    ) {
        state.withLock {
            $0.shows.append(Shown(address: address, pane: pane, rows: rows, columns: columns))
        }
    }

    func sendText(address: String, pane: UInt64, text: String) {
        state.withLock { $0.texts.append(text) }
    }
    func sendKey(address: String, pane: UInt64, key: Key, control: Bool) {
        state.withLock { $0.keys.append((key, control)) }
    }
    func wheel(address: String, pane: UInt64, row: UInt16, column: UInt16, lines: Int32) {
        state.withLock { $0.scrolls.append(lines) }
    }
    func click(address: String, pane: UInt64, row: UInt16, column: UInt16) {
        state.withLock { $0.clicks.append((row, column)) }
    }
    func paste(address: String, pane: UInt64, text: String) {
        state.withLock { $0.pastes.append(text) }
    }
    func submit(address: String, pane: UInt64, text: String) {
        state.withLock { $0.submits.append(text) }
    }
    func selectWord(address: String, pane: UInt64, row: UInt16, column: UInt16) {
        state.withLock { $0.selections.append("word \(row):\(column)") }
    }
    func selectRange(
        address: String, pane: UInt64, fromRow: UInt16, fromColumn: UInt16, toRow: UInt16,
        toColumn: UInt16
    ) {
        state.withLock {
            $0.selections.append("range \(fromRow):\(fromColumn)-\(toRow):\(toColumn)")
        }
    }
    func clearSelection(address: String, pane: UInt64) {
        state.withLock { $0.selections.append("clear") }
    }
    func copySelection(address: String, pane: UInt64) {
        state.withLock { $0.selections.append("copy") }
    }
    func scrollToBottom(address: String, pane: UInt64) { state.withLock { $0.scrolls.append(0) } }

    private func ask(_ words: String) throws {
        try state.withLock { state in
            state.asked.append(words)
            if let error = state.askFails { throw error }
        }
    }

    func agentsToStart(address: String) throws -> [AgentChoice] {
        [
            AgentChoice(kind: "grok", label: "Grok"),
            AgentChoice(kind: "claude", label: "Claude", chat: true),
            AgentChoice(kind: "codex", label: "Codex", chat: true),
        ]
    }
    func places(address: String) -> [Folder] { [] }
    func browse(address: String, path: String) throws -> FolderListing {
        FolderListing(path: path, parent: nil, folders: [], truncated: false)
    }
    func worktreeOptions(address: String, workspace: UInt64) throws -> WorktreeOptions {
        WorktreeOptions(branches: [], current: nil, setup: nil, setupApproved: false)
    }
    /// Adds the Workspace before it answers, as the Server's event comes before its reply.
    func createWorkspace(address: String, place: NewWorkspace, agent: String?, chat: Bool) throws
        -> UInt64
    {
        try ask("create \(place) \(agent ?? "none")")
        state.withLock { state in
            state.workspaces[address]?.append(
                WorkspaceView(
                    id: 2, name: "web", root: "~/web",
                    panes: [
                        PaneView(id: 9, title: nil, agent: nil, attention: false, exited: false)
                    ]))
            state.changes.append(.device(address: address))
        }
        return 9
    }
    func createTerminal(address: String, workspace: UInt64, agent: String?) throws -> UInt64 {
        try ask("terminal \(workspace) \(agent ?? "none")")
        return 9
    }
    func openChat(address: String, pane: UInt64) throws -> Chat {
        try state.withLock { state in
            guard let chat = state.chat else { throw MobileError.ChatsUnsupported(message: "none") }
            state.opened.append(pane)
            return chat
        }
    }
    func openGroup(address: String, pane: UInt64) throws -> CondrKit.Group {
        try state.withLock { state in
            guard let group = state.group else {
                throw MobileError.ChatsUnsupported(message: "none")
            }
            state.opened.append(pane)
            return group
        }
    }
    func teams(address: String) throws -> [TeamChoice] {
        [TeamChoice(name: "web", kinds: ["claude", "codex"])]
    }
    func startGroup(address: String, workspace: UInt64, team: String) throws -> UInt64 {
        try ask("group \(workspace) \(team)")
        return 9
    }
    func createChat(address: String, workspace: UInt64, agent: String) throws -> UInt64 {
        try ask("chat \(workspace) \(agent)")
        return 9
    }
    func pastConversations(address: String, workspace: UInt64?, search: String, after: String?)
        throws -> PastConversations
    {
        throw MobileError.ChatsUnsupported(message: "none")
    }
    func openConversation(
        address: String, conversation: PastConversation, workspace: UInt64?, inTerminal: Bool,
        here: Bool
    ) throws -> UInt64 {
        throw MobileError.ChatsUnsupported(message: "none")
    }
    func handOver(address: String, pane: UInt64, toChat: Bool, endOthers: Bool) throws {
        try ask("hand over \(pane) \(toChat ? "chat" : "terminal")\(endOthers ? " alone" : "")")
    }
    func cancelHandover(address: String, pane: UInt64) {}
    func worktreeRemoval(address: String, workspace: UInt64) throws -> WorktreeRemoval {
        WorktreeRemoval(
            folder: "~/web", branch: nil, unmerged: nil, changes: [], changeCount: 0,
            teardown: nil, teardownApproved: false)
    }
    func removeWorktree(
        address: String, workspace: UInt64, shown: WorktreeRemoval, deleteBranch: Bool,
        skipTeardown: Bool
    ) throws { try ask("remove \(workspace)") }
    func renameWorkspace(address: String, workspace: UInt64, name: String) {}
    func pinWorkspace(address: String, workspace: UInt64, pinned: Bool) {}
    func moveWorkspace(address: String, workspace: UInt64, index: UInt32) {
        try? ask("move \(workspace) to \(index)")
    }
    func closeWorkspace(address: String, workspace: UInt64) {}
    func closeTerminal(address: String, pane: UInt64) {}
}

/// One computer with one Workspace and one Pane, whose Agent is in `status`.
enum Fixture {
    static let address = "tcp://server@127.0.0.1:1"
    static let ref = PaneRef(address: address, pane: 7)

    static func world(_ status: AgentStatus, detail: String? = nil) -> FakeClient.State {
        var state = FakeClient.State()
        state.devices = [
            DeviceView(address: address, deviceId: "server", label: "desk", status: .connected)
        ]
        state.workspaces = [
            address: [
                WorkspaceView(
                    id: 1, name: "condr", root: "~/condr",
                    panes: [
                        PaneView(
                            id: 7, title: "Fix the thing",
                            agent: AgentView(
                                kind: "claude", label: "Claude", status: status,
                                detail: detail),
                            attention: false, exited: false)
                    ])
            ]
        ]
        return state
    }

    /// Fresh defaults for one test, never shared with another.
    static func defaults() -> UserDefaults {
        let name = "test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name) ?? .standard
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    @MainActor
    static func session(
        _ client: FakeClient, saved: SavedDeviceStore? = nil, drafts: ChatDrafts? = nil
    ) -> (Session, Router, Alerts, SavedDeviceStore) {
        let router = Router()
        let alerts = Alerts()
        let store = saved ?? SavedDeviceStore(defaults: defaults())
        let session = Session(
            client: client, fingerprint: "fp", saved: store, alerts: alerts, router: router,
            drafts: drafts ?? ChatDrafts(defaults: defaults()))
        return (session, router, alerts, store)
    }
}
