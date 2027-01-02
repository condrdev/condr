import CondrKit
import Observation
import Synchronization
import UIKit

/// A Pane on a Device, as the lists and routes name one.
nonisolated struct PaneRef: Hashable, Sendable {
    let address: String
    let pane: UInt64
}

/// One Agent with where it runs, for the lists.
struct AgentItem: Identifiable {
    var id: PaneRef { ref }
    let ref: PaneRef
    /// The Device's name.
    let device: String
    let workspace: String
    let pane: PaneView
    let agent: AgentView
}

/// What the library tells the app: the paired Devices, their Workspaces and Agents, the
/// "Needs you" list, and the screen of the one Pane on display (ADR 0039, ADR 0041). It
/// re-reads what `changed` names and turns what it saw change into banners.
@Observable
@MainActor
final class Session {
    private(set) var devices: [DeviceView] = []
    private(set) var workspaces: [String: [WorkspaceView]] = [:]
    private(set) var needsYou: [NeedsYouItem] = []
    /// The Pane on screen: the one the phone watches and sizes (ADR 0041).
    private(set) var shown: PaneRef?
    /// The shown Pane's screen, once its first full frame arrived.
    private(set) var screen: TerminalScreen?
    /// The Chat on screen, when that is what the shown Pane holds (ADR 0115).
    private(set) var chat: ChatRoom?
    /// The group chat on screen, or under the page of one of its Members (ADR 0120).
    private(set) var group: GroupRoom?
    private(set) var handovers: [PaneRef: PaneHandover] = [:]
    @ObservationIgnored private var forking = false
    /// What is written in each Chat and not sent, as it is stored and as it is at hand.
    private let drafts: ChatDrafts
    private var writers: [PaneRef: ChatWriter] = [:]
    /// This phone's key, as a Device's Pair device page shows it.
    let fingerprint: String

    private let client: any CompanionProtocol
    private let saved: SavedDeviceStore
    private let alerts: Alerts
    private let router: Router
    /// The Device id showing a pairing code with a slot, from Condr Cloud (ADR 0098).
    private let findDevice: @Sendable (String) async throws -> String
    /// Every Agent's last seen status, to notice the changes worth a banner.
    private var statuses: [PaneRef: AgentView] = [:]

    init(
        client: any CompanionProtocol, fingerprint: String, saved: SavedDeviceStore,
        alerts: Alerts, router: Router, drafts: ChatDrafts = ChatDrafts(defaults: .standard),
        findDevice: @escaping @Sendable (String) async throws -> String = {
            try await PairingLookup.device(slot: $0)
        }
    ) {
        self.client = client
        self.fingerprint = fingerprint
        self.saved = saved
        self.alerts = alerts
        self.router = router
        self.drafts = drafts
        self.findDevice = findDevice
        devices = client.devices()
        for device in devices { workspaces[device.address] = read(device.address) }
        needsYou = client.needsYou()
        statuses = Dictionary(uniqueKeysWithValues: agents.map { ($0.ref, $0.agent) })
    }

    /// At least one Device is paired, so the app shows its tabs rather than the welcome.
    var paired: Bool { !devices.isEmpty }

    // MARK: Hearing the library

    /// The library said something changed: read what, on the main thread.
    func refresh() {
        for change in client.takeChanges() {
            switch change {
            case .devices:
                devices = client.devices()
                for device in devices where workspaces[device.address] == nil {
                    workspaces[device.address] = read(device.address)
                }
                workspaces = workspaces.filter { address, _ in
                    devices.contains { $0.address == address }
                }
            case .needsYou:
                needsYou = client.needsYou()
            case .device(let address):
                workspaces[address] = read(address)
                forgetDrafts(address)
            case .terminal(let address, let pane):
                if shown == PaneRef(address: address, pane: pane) {
                    screen = client.terminal(address: address, pane: pane)
                }
            case .chat(let address, let pane):
                if chat?.ref == PaneRef(address: address, pane: pane) { chat?.refresh() }
                if group?.ref.address == address { group?.refresh(pane) }
            case .group(let address, let pane):
                if group?.ref == PaneRef(address: address, pane: pane) { group?.refresh() }
            }
        }
        for event in client.takeEvents() {
            switch event {
            case .error(_, let message):
                alerts.report(message)
            case .copied(let text), .clipboard(let text):
                UIPasteboard.general.string = text
                alerts.notify(localized("Copied to clipboard"))
            }
        }
        noticeChanges()
    }

    /// The Device's Workspaces. To the lists a group chat is one Agent, as which it goes by its
    /// own mark and its Team's name.
    private func read(_ address: String) -> [WorkspaceView] {
        var all = client.workspaces(address: address)
        for at in all.indices {
            for pane in all[at].panes.indices where all[at].panes[pane].group {
                let team = all[at].panes[pane].title
                all[at].panes[pane].agent?.kind = AgentMarks.group
                all[at].panes[pane].agent?.label = team ?? localized(.groupChat)
            }
        }
        return all
    }

    /// An Agent elsewhere that came to need you or finished since the last look earns a
    /// banner (ADR 0024); one first seen in that state does not, the list shows it.
    private func noticeChanges() {
        var seen: [PaneRef: AgentView] = [:]
        for item in agents {
            seen[item.ref] = item.agent
            guard let before = statuses[item.ref],
                item.agent.calls(since: before, inGroup: item.pane.group), !shows(item)
            else { continue }
            let title =
                switch item.agent.status {
                case .blocked: localized("\(item.agent.label) needs you")
                case .error: localized("\(item.agent.label) failed")
                default: localized("\(item.agent.label) is done")
                }
            alerts.raise(
                Banner(
                    ref: item.ref, status: item.agent.status, kind: item.agent.kind,
                    title: title,
                    detail: item.pane.place(in: item.workspace, on: item.device),
                    quiet: router.showsHome))
        }
        statuses = seen
    }

    // MARK: Lifecycle (ADR 0040)

    /// The app came to the foreground: connect to every Device, each with a fresh Bootstrap.
    func resume() {
        client.resume()
    }

    /// The app is leaving the screen: close every connection now, off the main thread,
    /// and return once they are closed, for the background task that covers it.
    func suspend() async {
        let client = client
        await Task.detached { client.suspend() }.value
    }

    func networkChanged() {
        client.networkChanged()
    }

    /// The app is on screen but not active, under Control Center, a call or the app
    /// switcher: the shown Pane's focus and size go back until it is active again, and
    /// are taken back then (ADR 0041).
    func setActive(_ active: Bool) {
        client.setActive(active: active)
    }

    /// The phone's new name (ADR 0040). A Server takes the name each `Hello` carries, so
    /// every connection is made again now and each computer lists the phone by it at once.
    func rename(_ name: String) async {
        client.setName(name: name)
        await suspend()
        resume()
    }

    // MARK: Devices

    /// Pairs with the Device an Invite link names (ADR 0040), as the phone named
    /// `phoneName`; the handshake runs off the main thread. The Device is kept here under
    /// the name its Server gave, and the library connects to it.
    func pair(link: String, phoneName: String) async throws -> SavedDevice {
        let client = client
        client.setName(name: phoneName)
        let device = try await Task.detached {
            try client.pair(link: link, label: nil)
        }.value
        saved.add(device)
        devices = client.devices()
        workspaces[device.address] = read(device.address)
        return device
    }

    /// The link a pairing code stands for (ADR 0098), which `pair(link:phoneName:)` then
    /// takes: redeemed Direct at `address`, or without one at the Device Condr Cloud finds
    /// by the code's slot. The exchange runs off the main thread.
    func redeem(code: String, address: String?) async throws -> String {
        let client = client
        let device: String? =
            if address == nil { try await findDevice(try pairingSlot(code: code)) } else { nil }
        return try await Task.detached {
            try client.redeemCode(code: code, address: address, device: device)
        }.value
    }

    /// The name this iPhone shows a Device under from now on; a blank one changes nothing.
    func rename(_ address: String, to label: String) {
        let label = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !label.isEmpty else { return }
        client.rename(address: address, label: label)
        saved.rename(address, to: label)
        devices = client.devices()
        needsYou = client.needsYou()
    }

    /// Stops using a Device here; revoking the phone is done on the Device (ADR 0040).
    func forget(_ address: String) {
        if shown?.address == address {
            shown = nil
            screen = nil
            chat = nil
            group = nil
        }
        client.forget(address: address)
        saved.remove(address)
        keepDrafts([], of: address)
        devices = client.devices()
        workspaces[address] = nil
        needsYou = client.needsYou()
        statuses = statuses.filter { $0.key.address != address }
        router.forget(address)
    }

    func device(_ address: String) -> DeviceView? {
        devices.first { $0.address == address }
    }

    /// The Pane a notification names, on a Device paired here.
    func ref(_ pushed: PushedPane) -> PaneRef? {
        devices.first { $0.deviceId == pushed.device }
            .map { PaneRef(address: $0.address, pane: pushed.pane) }
    }

    /// A notification shows in the foreground only while its Device is not connected here:
    /// a connected one's change already raises a `Banner`, and the Pane on screen none.
    func presents(_ pushed: PushedPane) -> Bool {
        guard let ref = ref(pushed) else { return true }
        return device(ref.address)?.status != .connected && !shows(ref)
    }

    /// The person looks at it; at a group chat on the page of one of its Members too.
    func shows(_ ref: PaneRef) -> Bool { shown == ref || group?.ref == ref }

    /// Whether the person sees there what it calls for. On a Member's page that is what the
    /// Member needs itself, and what its group answers.
    private func shows(_ item: AgentItem) -> Bool {
        guard shown != item.ref, item.agent.status.needsYou, let shown,
            isMember(shown, of: item.ref)
        else { return shows(item.ref) }
        let asker = item.agent.detail.flatMap { BlockedOn($0, inGroup: true).member }
        return asker != nil && asker == pane(shown)?.title
    }

    /// A Member's Chat too, which no list has.
    func pane(_ ref: PaneRef) -> PaneView? {
        workspaces[ref.address]?.lazy.flatMap { $0.panes + $0.members }.first { $0.id == ref.pane }
    }

    func workspace(of ref: PaneRef) -> WorkspaceView? {
        workspaces[ref.address]?.first { ($0.panes + $0.members).contains { $0.id == ref.pane } }
    }

    // MARK: Workspaces (ADR 0112)

    /// A Call the library waits on, off the main thread. What it changed is read before
    /// this returns, so a new Pane is known by the time its page opens.
    private func ask<Answer: Sendable>(
        _ call: @escaping @Sendable (any CompanionProtocol) throws -> Answer
    ) async throws -> Answer {
        let client = client
        let answer = try await Task.detached { try call(client) }.value
        refresh()
        return answer
    }

    func agentsToStart(_ address: String) async throws -> [AgentChoice] {
        try await ask { try $0.agentsToStart(address: address) }
    }

    func places(_ address: String) -> [Folder] {
        client.places(address: address)
    }

    func browse(_ address: String, path: String) async throws -> FolderListing {
        try await ask { try $0.browse(address: address, path: path) }
    }

    /// Opens a new Chat in the Workspace with the Agent last started here, or with the first
    /// that has one.
    func createChat(_ address: String, _ workspace: UInt64, preferring last: String?) async throws
        -> PaneRef
    {
        let pane = try await ask { client in
            let agents = try client.agentsToStart(address: address).filter(\.chat)
            guard let agent = agents.first(where: { $0.kind == last }) ?? agents.first else {
                throw MobileError.Refused(message: localized("No supported Agent installed"))
            }
            return try client.createChat(
                address: address, workspace: workspace, agent: agent.kind)
        }
        return PaneRef(address: address, pane: pane)
    }

    func teams(_ address: String) async throws -> [TeamChoice] {
        try await ask { try $0.teams(address: address) }
    }

    /// Opens a group chat with the Team in the Workspace (ADR 0120).
    func startGroup(_ address: String, _ workspace: UInt64, team: String) async throws -> PaneRef {
        let pane = try await ask {
            try $0.startGroup(address: address, workspace: workspace, team: team)
        }
        return PaneRef(address: address, pane: pane)
    }

    func pastConversations(
        _ address: String, _ workspace: UInt64?, search: String, after: String?
    ) async throws -> PastConversations {
        try await ask {
            try $0.pastConversations(
                address: address, workspace: workspace, search: search, after: after)
        }
    }

    /// Goes on with a past conversation, or goes to the Pane that has it open. `here` puts it
    /// in the Workspace when its own folder is gone.
    func openConversation(
        _ address: String, _ conversation: PastConversation, _ workspace: UInt64?,
        inTerminal: Bool, here: Bool
    ) async throws -> PaneRef {
        let pane = try await ask {
            try $0.openConversation(
                address: address, conversation: conversation, workspace: workspace,
                inTerminal: inTerminal, here: here)
        }
        return PaneRef(address: address, pane: pane)
    }

    /// Moves the Pane's conversation into a Chat, or into a terminal. `endOthers` once the
    /// person has seen what else that ends.
    func change(_ ref: PaneRef, toChat: Bool, endOthers: Bool = false) {
        let agent = pane(ref)?.agent?.label ?? handovers[ref]?.agent ?? ""
        handovers[ref] = PaneHandover(toChat: toChat, agent: agent)
        Task {
            do {
                try await ask {
                    try $0.handOver(
                        address: ref.address, pane: ref.pane, toChat: toChat, endOthers: endOthers)
                }
            } catch MobileError.OtherProcesses(let running) {
                handovers[ref]?.stop = .others(running)
            } catch {
                refresh()
                let cut = if case .Interrupted? = error as? MobileError { true } else { false }
                if pane(ref)?.chat != toChat {
                    if !cut || handovers[ref]?.givenUp != true { alerts.report(error.words) }
                } else if !toChat, !cut {
                    handovers[ref]?.stop = .failed(error.words)
                }  // A Chat says itself what went wrong with it.
            }
        }
    }

    /// The person has read why the handover stopped.
    func readStop(_ ref: PaneRef) { handovers[ref]?.stop = nil }

    func cancelChange(_ ref: PaneRef) {
        handovers[ref]?.givenUp = true
        client.cancelHandover(address: ref.address, pane: ref.pane)
        refresh()
    }

    func worktreeOptions(_ address: String, _ workspace: UInt64) async throws -> WorktreeOptions {
        try await ask { try $0.worktreeOptions(address: address, workspace: workspace) }
    }

    /// Makes the Workspace and returns its Pane, where `agent` starts, in a Chat if `chat`.
    func createWorkspace(
        _ address: String, _ place: NewWorkspace, agent: String?, chat: Bool = false
    ) async throws -> PaneRef {
        let pane = try await ask {
            try $0.createWorkspace(address: address, place: place, agent: agent, chat: chat)
        }
        return PaneRef(address: address, pane: pane)
    }

    func createTerminal(_ address: String, _ workspace: UInt64, agent: String?) async throws
        -> PaneRef
    {
        let pane = try await ask {
            try $0.createTerminal(address: address, workspace: workspace, agent: agent)
        }
        return PaneRef(address: address, pane: pane)
    }

    func worktreeRemoval(_ address: String, _ workspace: UInt64) async throws -> WorktreeRemoval {
        try await ask { try $0.worktreeRemoval(address: address, workspace: workspace) }
    }

    func removeWorktree(
        _ address: String, _ workspace: UInt64, shown: WorktreeRemoval, deleteBranch: Bool,
        skipTeardown: Bool
    ) async throws {
        try await ask {
            try $0.removeWorktree(
                address: address, workspace: workspace, shown: shown, deleteBranch: deleteBranch,
                skipTeardown: skipTeardown)
        }
    }

    func renameWorkspace(_ address: String, _ workspace: UInt64, to name: String) {
        client.renameWorkspace(address: address, workspace: workspace, name: name)
        refresh()
    }

    func pinWorkspace(_ address: String, _ workspace: UInt64, _ pinned: Bool) {
        client.pinWorkspace(address: address, workspace: workspace, pinned: pinned)
        refresh()
    }

    /// Moves the Workspace here at once, so a dropped row stays where it was dropped until
    /// the Server's own order comes.
    func moveWorkspace(_ address: String, _ workspace: UInt64, to index: Int) {
        guard var list = workspaces[address],
            let from = list.firstIndex(where: { $0.id == workspace }), from != index
        else { return }
        list.insert(list.remove(at: from), at: index)
        workspaces[address] = list
        client.moveWorkspace(address: address, workspace: workspace, index: UInt32(index))
        refresh()
    }

    func closeWorkspace(_ address: String, _ workspace: UInt64) {
        client.closeWorkspace(address: address, workspace: workspace)
        refresh()
    }

    func closeTerminal(_ ref: PaneRef) {
        client.closeTerminal(address: ref.address, pane: ref.pane)
        refresh()
    }

    // MARK: Agents

    /// Every Agent on every connected Device, in Device and Workspace order.
    var agents: [AgentItem] {
        devices.filter { $0.status == .connected }.flatMap(agents(of:))
    }

    func agents(_ statuses: AgentStatus...) -> [AgentItem] {
        agents.filter { statuses.contains($0.agent.status) }
    }

    /// A Device's Agents, whatever its connection.
    func agents(of device: DeviceView) -> [AgentItem] {
        (workspaces[device.address] ?? []).flatMap { workspace in
            workspace.panes.compactMap { pane in
                pane.agent.map {
                    AgentItem(
                        ref: PaneRef(address: device.address, pane: pane.id),
                        device: device.label, workspace: workspace.name, pane: pane, agent: $0)
                }
            }
        }
    }

    // MARK: The Pane on screen (ADR 0041)

    /// The Pane now on screen, at the grid its font and visible area give: the phone
    /// reports focus and sizes the terminal like a window. Opening it marks it seen.
    func show(
        _ ref: PaneRef, rows: UInt16, columns: UInt16, cellWidth: UInt16, cellHeight: UInt16
    ) {
        // The Pane may have been a Chat a moment ago.
        if shown != ref || chat != nil || group != nil {
            giveWay()
            shown = ref
            screen = client.terminal(address: ref.address, pane: ref.pane)
            alerts.dismissBanner(for: ref)
        }
        client.showPane(
            address: ref.address, pane: ref.pane, rows: rows, columns: columns,
            cellWidth: cellWidth, cellHeight: cellHeight)
    }

    /// The Pane left the screen or the app went inactive: focus and sizing go back.
    func hide(_ ref: PaneRef) {
        guard shown == ref, chat == nil, group == nil else { return }
        hideTerminal(ref)
        shown = nil
    }

    private func hideTerminal(_ ref: PaneRef) {
        client.showPane(
            address: nil, pane: ref.pane, rows: 0, columns: 0, cellWidth: 0, cellHeight: 0)
        screen = nil
    }

    // MARK: The Chat or group chat on screen (ADR 0115, ADR 0120)

    /// What was on screen goes, but for the group chat `member` is of, which its page is over.
    private func giveWay(to member: PaneRef? = nil) {
        if let shown, chat == nil, group == nil { hideTerminal(shown) }
        chat?.leave()
        chat = nil
        if let group, member.map({ isMember($0, of: group.ref) }) != true {
            group.leave()
            self.group = nil
        }
    }

    private func isMember(_ ref: PaneRef, of group: PaneRef) -> Bool {
        ref.address == group.address && pane(ref)?.memberOf == group.pane
    }

    private func writer(_ ref: PaneRef) -> ChatWriter {
        let writer = writers[ref] ?? ChatWriter(ref, drafts: drafts, alerts: alerts)
        writers[ref] = writer
        return writer
    }

    /// The Chat in `ref` is now on screen: its watch begins, and it is seen.
    @discardableResult
    func enter(_ ref: PaneRef) -> ChatRoom? {
        if let chat, chat.ref == ref { return chat }
        giveWay(to: ref)
        do {
            let opened = try client.openChat(address: ref.address, pane: ref.pane)
            chat = ChatRoom(ref, chat: opened, writer: writer(ref), alerts: alerts)
            shown = ref
            alerts.dismissBanner(for: ref)
        } catch {
            alerts.report(error.words)
        }
        return chat
    }

    /// The group chat in `ref` is now on screen, or again once a Member's page is gone.
    @discardableResult
    func enterGroup(_ ref: PaneRef) -> GroupRoom? {
        if let group, group.ref == ref {
            chat?.leave()
            chat = nil
            shown = ref
            return group
        }
        giveWay()
        do {
            let opened = try client.openGroup(address: ref.address, pane: ref.pane)
            group = GroupRoom(
                ref, group: opened, writer: writer(ref), drafts: drafts, alerts: alerts)
            shown = ref
            alerts.dismissBanner(for: ref)
        } catch {
            alerts.report(error.words)
        }
        return group
    }

    /// Watches it anew, after its Server stopped showing it.
    func enterAgain(_ ref: PaneRef) {
        let old: Room? = group?.ref == ref ? group : chat
        let style = old?.style
        let room: Room?
        if old is GroupRoom {
            giveWay()
            room = enterGroup(ref)
        } else {
            leave(ref)
            room = enter(ref)
        }
        // Its page is as wide as before, and says so only when that changes.
        if let style { room?.lay(style) }
    }

    /// Its page is gone, or another is over it.
    func leave(_ ref: PaneRef) {
        if let chat, chat.ref == ref {
            chat.leave()
            self.chat = nil
            shown = nil
            // The pages under it may have gone with it.
            guard let group, !router.holds(group.ref) else { return }
            group.leave()
            self.group = nil
        } else if let group, group.ref == ref,
            router.over(ref).map({ isMember($0, of: ref) }) != true
        {
            group.leave()
            self.group = nil
            if shown == ref { shown = nil }
        }
    }

    /// Opens another Chat that begins as the one on screen, up to the answer in `row`.
    func fork(_ row: String) {
        guard let chat, !forking else { return }
        forking = true
        Task {
            do {
                let pane = try await chat.ask { try $0.fork(row: row) }
                refresh()
                router.push(PaneRef(address: chat.ref.address, pane: pane))
            } catch { alerts.report(error.words) }
            forking = false
        }
    }

    /// A Chat that closed takes what was written to it along.
    private func forgetDrafts(_ address: String) {
        guard device(address)?.connected == true, let workspaces = workspaces[address],
            !workspaces.isEmpty
        else { return }
        keepDrafts(workspaces.flatMap { $0.panes + $0.members }.map(\.id), of: address)
    }

    /// Forgets what was written to the Device's Chats but these.
    private func keepDrafts(_ panes: [UInt64], of address: String) {
        for (ref, writer) in writers where ref.address == address && !panes.contains(ref.pane) {
            writer.forget()
            writers[ref] = nil
        }
        drafts.keep(panes, of: address)
    }

    /// A terminal image's PNG once the library fetched it (ADR 0065).
    func terminalImage(_ key: String) -> Data? {
        client.terminalImage(key: key).map { Data($0) }
    }

    func send(text: String) {
        guard let shown else { return }
        client.sendText(address: shown.address, pane: shown.pane, text: text)
    }

    /// A key from the row above the keyboard, with its sticky Ctrl (ADR 0041).
    func send(key: Key, control: Bool = false) {
        guard let shown else { return }
        client.sendKey(address: shown.address, pane: shown.pane, key: key, control: control)
    }

    /// Pasted text, which the Server brackets when the program asked (ADR 0041).
    func paste(text: String) {
        guard let shown else { return }
        client.paste(address: shown.address, pane: shown.pane, text: text)
    }

    /// The field's draft: a paste, then Return once the program has taken it, as the
    /// Server submits an agent prompt (ADR 0041).
    func submit(text: String) {
        guard let shown else { return }
        client.submit(address: shown.address, pane: shown.pane, text: text)
    }

    /// A swipe of `lines` over a cell, positive towards what came before: wheel motion, as
    /// the desktop sends a trackpad's. The Server gives it to a program that tracks the
    /// mouse, turns it into arrow keys on an alternate screen, or scrolls the Pane for
    /// every viewer (ADR 0036, ADR 0041).
    func wheel(row: UInt16, column: UInt16, lines: Int32) {
        guard let shown else { return }
        client.wheel(
            address: shown.address, pane: shown.pane, row: row, column: column, lines: lines)
    }

    /// A tap where the program tracks the mouse: a click on the cell (ADR 0041).
    func click(row: UInt16, column: UInt16) {
        guard let shown else { return }
        client.click(address: shown.address, pane: shown.pane, row: row, column: column)
    }

    // MARK: The Pane's selection, the one every viewer shares (ADR 0008)

    /// A long press: the word around the cell.
    func selectWord(row: UInt16, column: UInt16) {
        guard let shown else { return }
        client.selectWord(address: shown.address, pane: shown.pane, row: row, column: column)
        refresh()
    }

    /// A drag after a long press: the cells from one to the other.
    func selectRange(from: (row: UInt16, column: UInt16), to: (row: UInt16, column: UInt16)) {
        guard let shown else { return }
        client.selectRange(
            address: shown.address, pane: shown.pane, fromRow: from.row, fromColumn: from.column,
            toRow: to.row, toColumn: to.column)
        refresh()
    }

    func clearSelection() {
        guard let shown else { return }
        client.clearSelection(address: shown.address, pane: shown.pane)
        refresh()
    }

    /// Copies the selection; its text comes back as an event, onto the clipboard.
    func copySelection() {
        guard let shown else { return }
        client.copySelection(address: shown.address, pane: shown.pane)
        refresh()
    }

    func scrollToBottom() {
        guard let shown else { return }
        client.scrollToBottom(address: shown.address, pane: shown.pane)
    }
}

/// Wakes the Session on the main thread when the library reports a change. The library
/// calls `changed` from its own thread, once until `takeChanges` ran (ADR 0039). It is
/// handed to the library before the Session exists, so the Session binds itself after.
nonisolated final class SessionListener: Listener {
    private let handler = Mutex<(@Sendable () -> Void)?>(nil)

    func bind(_ handler: @escaping @Sendable () -> Void) {
        self.handler.withLock { $0 = handler }
    }

    func changed() {
        handler.withLock { $0 }?()
    }
}
