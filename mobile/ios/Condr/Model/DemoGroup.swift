import CondrKit
import Foundation
import Synchronization

/// The sample group chat (ADR 0120), in which what is asked can be answered and what is written
/// shows, as in the sample Chat. `-group <state>` opens it in one of these; the lists have it
/// only then.
nonisolated enum DemoGroupState: String {
    /// Two Members are at it; two of them ask; one asks whether its folder is trusted.
    case working, request, trust
    case paused, queued, done, failed
    case empty, ended, updating

    static var launched: DemoGroupState? {
        UserDefaults.standard.string(forKey: "group").flatMap(DemoGroupState.init(rawValue:))
    }
}

nonisolated final class DemoGroup: CondrKit.Group, @unchecked Sendable {
    static let pane: UInt64 = 6
    static let team = "Full-stack team"
    /// What the Leader said, which its Members were given.
    static let found =
        "The reason is in `auth/session.rs`: it drops `return_to` once you are signed in.\n@dev keep it with the session, and take only paths of this site.\n@test write a case that fails first."

    private struct State {
        var rows: [GroupRow] = []
        var now: GroupNow
        var at = UInt64(Date.now.timeIntervalSince1970 * 1000) - 1_500_000

        mutating func add(_ content: GroupRowContent, after minutes: UInt64 = 1) {
            at += minutes * 60_000
            rows.append(GroupRow(id: (rows.last?.id ?? 0) + 1, at: at, content: content))
        }

        mutating func say(
            _ name: String, _ words: String, reply: String? = nil, changed: GroupChanged? = nil,
            after minutes: UInt64 = 1
        ) {
            add(
                .said(
                    by: speaker(name), blocks: DemoGroup.blocks(words),
                    reply: reply.map { .other(sender: DemoGroup.sender($0)) }, undelivered: [],
                    changed: changed), after: minutes)
        }

        func author(_ row: UInt64) -> GroupAuthor? {
            switch rows.first(where: { $0.id == row })?.content {
            case .said(let by, _, _, _, _): .other(sender: DemoGroup.sender(by.name ?? ""))
            case .mine: .you
            default: nil
            }
        }

        func speaker(_ name: String) -> GroupSpeaker {
            let member = now.members.first { $0.name == name }
            return GroupSpeaker(name: name, kind: member?.kind, member: member?.pane, pane: nil)
        }

        mutating func set(_ name: String, _ status: AgentStatus, _ activity: GroupActivity? = nil) {
            guard let at = now.members.firstIndex(where: { $0.name == name }) else { return }
            now.members[at].status = status
            now.members[at].activity = activity
            now.members[at].detail = nil
            now.members[at].since =
                status == .working || status == .blocked
                ? UInt64(Date.now.timeIntervalSince1970 * 1000) - 72_000 : nil
        }

        /// It was the person who asked it.
        mutating func wait(for name: String) {
            guard let at = now.members.firstIndex(where: { $0.name == name }) else { return }
            now.members[at].awaited = true
        }
    }

    private let state: Mutex<State>
    /// The Members' Chats, by their Panes.
    private let chats: Mutex<[UInt64: DemoChat]>
    private let asks: [UInt64: DemoChatState]
    /// Says that there is something to take in it, or in a Member's Chat.
    private let changed: @Sendable (UInt64?) -> Void

    init(_ shown: DemoGroupState, changed: @escaping @Sendable (UInt64?) -> Void) {
        self.changed = changed
        state = Mutex(Self.state(shown))
        chats = Mutex([:])
        asks =
            switch shown {
            case .request: [62: .migrate, 64: .fixture]
            case .trust: [62: .trust]
            default: [:]
            }
        super.init(noHandle: CondrKit.Group.NoHandle())
    }

    @available(*, unavailable)
    required init(unsafeFromHandle handle: UInt64) { fatalError() }

    private func change<Answer>(_ change: (inout sending State) -> sending Answer) -> Answer {
        defer { changed(nil) }
        return state.withLock(change)
    }

    /// How the whole of it is, as its Pane says.
    var agent: AgentView {
        let now = state.withLock { $0.now }
        func first(_ status: AgentStatus) -> String? {
            now.members.first { $0.status == status }.map {
                [$0.name, $0.detail].compactMap(\.self).joined(separator: ": ")
            }
        }
        let (status, detail): (AgentStatus, String?) =
            if let blocked = first(.blocked) {
                (.blocked, blocked)
            } else if let failed = first(.error) {
                (.error, failed)
            } else if now.paused != nil {
                (.blocked, nil)
            } else if first(.working) != nil {
                (.working, nil)
            } else {
                (.idle, nil)
            }
        return AgentView(kind: "claude", label: "Claude", status: status, detail: detail)
    }

    var atWork: [String] {
        guard agent.status == .working else { return [] }
        return state.withLock { $0.now.members.filter { $0.status == .working }.map(\.name) }
    }

    /// The Panes of its Members, as the Workspace has them.
    static let members = state(.empty).now.members.map { member in
        PaneView(
            id: member.pane, title: member.name,
            agent: AgentView(
                kind: member.kind, label: member.agent, status: .unknown, detail: nil),
            attention: false, exited: false, chat: true, memberOf: pane)
    }

    func chat(_ pane: UInt64) -> DemoChat {
        chats.withLock { chats in
            if let chat = chats[pane] { return chat }
            let chat = DemoChat(asks[pane] ?? .member) { [weak self] status in
                self?.changed(pane, status)
            }
            chats[pane] = chat
            return chat
        }
    }

    /// A Member was answered, here or on its own page.
    private func changed(_ pane: UInt64, _ status: AgentStatus) {
        let asked = state.withLock { state in
            guard let at = state.now.members.firstIndex(where: { $0.pane == pane }),
                state.now.members[at].status == .blocked, status != .blocked
            else { return false }
            let member = state.now.members[at]
            let request = (member.detail ?? "").replacing("Bash: ", with: "")
            if !request.isEmpty {
                state.add(
                    .answered(
                        member: member.name, request: request, outcome: .allowed, by: .you))
            }
            state.set(
                member.name, .working, GroupActivity(kind: .edit, title: "auth/session.rs"))
            return true
        }
        changed(pane)
        if asked { changed(nil) }
    }

    // MARK: What there is

    override func take() -> GroupChanges {
        state.withLock { GroupChanges(order: $0.rows.map(\.id), rows: $0.rows, now: $0.now) }
    }

    override func text(row: UInt64) -> String? {
        state.withLock { state in
            switch state.rows.first(where: { $0.id == row })?.content {
            case .mine(_, let parts, _, _): parts.text
            case .said(_, let blocks, _, _, _): blocks.map(\.plain).joined(separator: "\n")
            default: nil
            }
        }
    }

    override func goes(parts: [ChatPart], replyTo: UInt64?) -> GroupGoes {
        let text = parts.text
        let (names, author) = state.withLock { state in
            (
                state.now.members.map(\.name),
                { () -> String? in
                    if case .said(let by, _, _, _, _) = state.rows.first(where: { $0.id == replyTo }
                    )?.content {
                        by.name
                    } else {
                        nil
                    }
                }()
            )
        }
        if everyone.contains(where: { text.contains("@" + $0) }) { return .everyone }
        let named = names.filter { text.contains("@" + $0) }
        return .to(names: named.isEmpty ? [author ?? names[0]] : named)
    }

    override func member(pane: UInt64) throws -> Chat { chat(pane) }

    override func image(id: String) throws -> Data { try chat(61).image(id: id) }

    override func searchFiles(query: String) throws -> [ChatFile] {
        [
            ChatFile(path: "auth/session.rs", folder: false),
            ChatFile(path: "auth/tests/sign_in.rs", folder: false),
            ChatFile(path: "web/src/login", folder: true),
        ].filter { query.isEmpty || $0.path.localizedCaseInsensitiveContains(query) }
    }

    override func uploadImage(image: Data, mime: String, name: String?) throws -> ChatPart {
        try chat(61).uploadImage(image: image, mime: mime, name: name)
    }

    override func uploadFile(path: String) throws -> ChatPart {
        try chat(61).uploadFile(path: path)
    }

    // MARK: What is done to it

    override func send(parts: [ChatPart], replyTo: UInt64?, steer: Bool) throws -> GroupSent {
        let goes = goes(parts: parts, replyTo: replyTo)
        return change { state in
            let to =
                switch goes {
                case .everyone: state.now.members.map(\.name)
                case .to(let names): names
                }
            if state.now.paused != nil
                || !steer && state.now.members.contains(where: { $0.status == .working })
            {
                state.now.queue.append(
                    GroupQueued(
                        id: UUID().uuidString, parts: parts, sender: nil, to: to))
                return GroupSent(to: to, queued: true)
            }
            Self.receive(parts, replyTo.flatMap(state.author), by: to[0], &state)
            return GroupSent(to: to, queued: false)
        }
    }

    private static func receive(
        _ parts: [ChatPart], _ reply: GroupAuthor?, by name: String, _ state: inout State
    ) {
        state.add(.mine(sender: nil, parts: named(parts), reply: reply, undelivered: []))
        state.say(
            name, "This is sample data, so nothing was sent. Pair a computer to start a chat.",
            after: 0)
    }

    override func takeBack(message: String) throws -> GroupTaken {
        change { state in
            let parts = state.now.queue.first { $0.id == message }?.parts ?? []
            state.now.queue.removeAll { $0.id == message }
            return GroupTaken(parts: parts, reply: nil)
        }
    }

    override func reply(row: UInt64) -> GroupReplied? {
        guard let by = state.withLock({ $0.author(row) }) else { return nil }
        return GroupReplied(row: row, by: by, parts: [.text(text: text(row: row) ?? "")])
    }

    override func goOn() throws {
        change { state in
            state.now.paused = nil
            let waiting = state.now.queue
            state.now.queue = []
            for message in waiting { Self.receive(message.parts, nil, by: message.to[0], &state) }
        }
    }

    override func stop() throws {
        change { state in
            for member in state.now.members where member.isAtIt {
                state.set(member.name, .idle)
            }
            state.add(.stopped(member: nil, by: .you))
            if !state.now.queue.isEmpty { state.now.paused = .stopped }
        }
    }

    override func retry(row: UInt64) throws {
        change { state in
            guard let at = state.rows.firstIndex(where: { $0.id == row }),
                case .failed(let by, let detail, true) = state.rows[at].content
            else { return }
            state.rows[at].content = .failed(by: by, detail: detail, retries: false)
            state.set(by.name ?? "", .working)
        }
    }

    override func addMember(role: String) throws {
        change { state in
            let members = state.now.members
            guard let kind = state.now.roles.first(where: { $0.name == role })?.kind else { return }
            let name = "\(role)-\(members.count { $0.name.hasPrefix(role) } + 1)"
            state.now.members.append(
                Self.member(name, kind, pane: (members.map(\.pane).max() ?? 60) + 1))
            state.add(.joined(member: name))
        }
    }

    override func removeMember(member: String) throws {
        change { state in
            state.now.members.removeAll { $0.name == member }
            state.add(.left(member: member))
        }
    }

    override func loadEarlier() throws {}
    override func leave() {}
}

// MARK: - Its content

nonisolated extension GroupMember {
    fileprivate var isAtIt: Bool { status == .working || status == .blocked }
}

nonisolated extension DemoGroup {
    private static func member(
        _ name: String, _ kind: String, pane: UInt64, leader: Bool = false
    ) -> GroupMember {
        GroupMember(
            name: name, leader: leader, pane: pane, kind: kind,
            agent: kind == "codex" ? "Codex" : "Claude", status: .idle, detail: nil,
            activity: nil, since: nil, waiting: 0, awaited: false)
    }

    private static func sender(_ name: String) -> ChatSender {
        ChatSender(kind: .teamMember, name: name, origin: .server)
    }

    /// Each `@name` of a Member, where it stands.
    private static func mentions(_ text: String) -> [Range<String.Index>] {
        text.ranges(of: /@(lead|dev|review|test|all|所有人|全員)/)
    }

    private static func blocks(_ text: String) -> [ChatBlock] {
        text.split(separator: "\n").enumerated().map { index, line in
            var rich = DemoChat.rich(String(line))
            for range in mentions(rich.text) {
                let start = UInt32(range.lowerBound.utf16Offset(in: rich.text))
                let end = UInt32(range.upperBound.utf16Offset(in: rich.text))
                let name = rich.text[range].dropFirst()
                rich.spans.append(
                    TextSpan(
                        start: start, end: end,
                        style: .link(
                            target: "\(memberScheme):\(everyone.contains(String(name)) ? "" : name)"
                        )))
            }
            return ChatBlock(
                id: UInt32(index), insets: [], marker: nil, content: .paragraph(text: rich))
        }
    }

    /// The parts with each Member they name as one of its own.
    private static func named(_ parts: [ChatPart]) -> [ChatPart] {
        parts.flatMap { part -> [ChatPart] in
            guard case .text(let text) = part else { return [part] }
            var shown: [ChatPart] = []
            var from = text.startIndex
            for range in mentions(text) {
                if from < range.lowerBound {
                    shown.append(.text(text: String(text[from..<range.lowerBound])))
                }
                shown.append(.mention(text: String(text[range])))
                from = range.upperBound
            }
            if from < text.endIndex { shown.append(.text(text: String(text[from...]))) }
            return shown
        }
    }

    private static func state(_ shown: DemoGroupState) -> State {
        var state = State(
            now: GroupNow(
                updating: shown == .updating, ended: nil, earlier: false,
                members: [
                    member("lead", "claude", pane: 61, leader: true),
                    member("dev", "codex", pane: 62),
                    member("review", "claude", pane: 63),
                    member("test", "codex", pane: 64),
                ],
                roles: [
                    GroupRole(name: "dev", kind: "codex"),
                    GroupRole(name: "review", kind: "claude"),
                    GroupRole(name: "test", kind: "codex"),
                ], queue: [], paused: nil))
        if shown == .empty { return state }
        if shown == .ended {
            state.now.ended = .failed("The group chat is gone")
        }
        state.add(
            .mine(
                sender: nil,
                parts: [
                    .text(
                        text:
                            "After signing in you always land on the home page, not where you were headed. Find out why and fix it."
                    )
                ], reply: nil, undelivered: []))
        state.say("lead", found, after: 2)
        state.say("test", "The cases are written. All 3 fail for now.", reply: "lead", after: 3)
        let (edits, runs) = (
            GroupActivity(kind: .edit, title: "auth/session.rs"),
            GroupActivity(kind: .run, title: "cargo test")
        )
        switch shown {
        case .working, .updating:
            state.set("dev", .working, edits)
            state.set("test", .working, runs)
        case .request:
            for (name, command) in [
                ("dev", "sqlx migrate run --database-url postgres://localhost/app_dev"),
                ("test", "docker compose up -d database"),
            ] {
                state.set(name, .blocked)
                if let at = state.now.members.firstIndex(where: { $0.name == name }) {
                    state.now.members[at].detail = "Bash: " + command
                }
            }
        case .trust: state.set("dev", .blocked)
        case .queued:
            state.set("dev", .working, edits)
            state.wait(for: "dev")
            state.now.queue = [
                GroupQueued(
                    id: "a", parts: [.text(text: "Put it in the changelog too")], sender: nil,
                    to: ["dev"])
            ]
        case .paused:
            state.say("dev", "@review changed, have another look.", after: 20)
            state.now.paused = .wakes(count: 50)
        case .done:
            state.add(
                .answered(
                    member: "dev",
                    request: "sqlx migrate run --database-url postgres://localhost/app_dev",
                    outcome: .allowed, by: .you))
            state.say(
                "dev", "@review changed, have a look.",
                changed: GroupChanged(files: 2, added: 42, deleted: 6), after: 4)
            state.add(.silent(member: "test"))
            state.say("review", "Nothing to add.", reply: "dev", after: 2)
            state.say(
                "lead", "Fixed: after signing in you go on to the page you came from.", after: 2)
            state.add(
                .mine(
                    sender: nil, parts: named([.text(text: "@dev commit it, please")]),
                    reply: .other(sender: sender("dev")), undelivered: ["dev"]))
        case .failed:
            state.add(
                .failed(
                    by: state.speaker("dev"), detail: "API Error: 529 Overloaded", retries: true))
            state.set("dev", .error)
        case .empty, .ended: break
        }
        return state
    }
}
