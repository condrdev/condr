import CondrKit
import SwiftUI
import Synchronization
import Testing

@testable import Condr

private func member(
    _ name: String, _ pane: UInt64, _ status: AgentStatus = .idle, detail: String? = nil,
    activity: GroupActivity? = nil, awaited: Bool = false
) -> GroupMember {
    GroupMember(
        name: name, leader: name == "lead", pane: pane, kind: "codex", agent: "Codex",
        status: status, detail: detail, activity: activity, since: nil, waiting: 0,
        awaited: awaited)
}

private func group(_ members: [GroupMember], paused: GroupPause? = nil) -> GroupNow {
    GroupNow(
        updating: false, ended: nil, earlier: false, members: members, roles: [], queue: [],
        paused: paused)
}

private func speaker(_ name: String, _ pane: UInt64) -> GroupSpeaker {
    GroupSpeaker(name: name, kind: "codex", member: pane, pane: nil)
}

private func text(_ words: String) -> ChatBlock {
    ChatBlock(
        id: 0, insets: [], marker: nil,
        content: .paragraph(text: RichText(text: words, spans: [])))
}

/// A group chat's records as rows and words (ADR 0120).
struct GroupWordsTests {
    @Test func whatIsSaidStandsUnderWhoSaidIt() {
        let type = ChatType(style: ChatStyle(width: 402))
        let said = GroupRow(
            id: 2, at: 0,
            content: .said(
                by: speaker("dev", 8), blocks: [text("Done.")], reply: .you,
                undelivered: ["test"], changed: GroupChanged(files: 1, added: 2, deleted: 3)))
        let rows = [
            GroupRow(id: 1, at: 0, content: .joined(member: "dev")), said,
            GroupRow(
                id: 3, at: 0,
                content: .failed(by: speaker("dev", 8), detail: "overloaded", retries: true)),
        ]
        let items = conversation(
            rows, texts: [2: type.lay([text("Done.")], row: "2")], earlier: true)
        #expect(items.map(\.id.row) == ["earlier", "1", "2", "2", "2", "2", "3", "3"])
        #expect(Set(items.map(\.id)).count == items.count)
        guard case .line(.group(.head(let by, _, let reply))) = items[2].body,
            case .text = items[3].body,
            case .line(.group(.changed(_, by: 8))) = items[4].body,
            case .line(.group(.undelivered(["test"]))) = items[5].body
        else { return #expect(Bool(false), "\(items.map(\.body))") }
        #expect(by.title == "dev")
        #expect(reply?.title == "You")
    }

    /// Whom the person waits for stands where its answer will; the others share a line.
    @Test func whoIsAtWorkStandsAtTheEnd() {
        let members = [
            member("lead", 7), member("dev", 8, .working),
            member("review", 9, .blocked, awaited: true),
            member("test", 10, .working, awaited: true), member("docs", 11, .working),
            member("idle", 12, .error, awaited: true),
        ]
        #expect(conversation([], texts: [:], members: members).isEmpty)
        let rows = [GroupRow(id: 1, at: 0, content: .joined(member: "dev"))]
        let items = conversation(rows, texts: [:], members: members)
        #expect(items.map(\.id.row) == ["1", "member 9", "member 10", "others"])
        guard case .line(.group(.others(let others))) = items[3].body else {
            return #expect(Bool(false), "\(items[3].body)")
        }
        #expect(others.map(\.name) == ["dev", "docs"])
    }

    @Test func aGroupIsAsItsMembersAre() {
        let works = member("dev", 8, .working)
        let asks = member("test", 9, .blocked, detail: "Bash: ls")
        let failed = member("lead", 7, .error)
        func says(_ members: [GroupMember], failed: Bool = true) -> String {
            group(members).standing(failed: failed).words
        }
        #expect(says([member("lead", 7)]) == "Idle")
        #expect(says([works]) == "dev")
        #expect(says([works, asks]) == "test · Needs you")
        #expect(says([works, failed]) == "lead · Failed")
        #expect(says([works, failed], failed: false) == "dev", "it counts no more")
        #expect(
            group([works], paused: .stopped).standing(failed: false) == (.blocked, "Paused"))
        #expect(atWork([]) == nil)
        #expect(atWork(["a", "b"]) == "a, b")
        #expect(atWork(["a", "b", "c"]) == "a, b and others (3)")
    }

    @Test func aMemberSaysWhatItIsAt() {
        let edits = GroupActivity(kind: .edit, title: "src/main.rs")
        #expect(member("dev", 8, .working, activity: edits).says == "Editing src/main.rs")
        #expect(member("dev", 8, .working).says == "Thinking")
        let writes = GroupActivity(kind: nil, title: "")
        #expect(member("dev", 8, .working, activity: writes).says == "Writing")
        #expect(member("dev", 8, .blocked, detail: "Bash: ls").says == "Needs you · Bash: ls")
        var idle = member("dev", 8, activity: edits)
        #expect(idle.says == "Codex")
        idle.waiting = 2
        #expect(idle.says == "Codex · 2 messages waiting")
    }

    @Test func aGroupsDetailBeginsWithItsMember() {
        let asked = BlockedOn("dev: Bash: rm -rf build", inGroup: true)
        #expect(asked.member == "dev")
        #expect(asked.tool == "Bash")
        #expect(asked.text == "rm -rf build")
        let only = BlockedOn("dev", inGroup: true)
        #expect(only.member == "dev")
        #expect(only.tool == nil)
        #expect(only.text.isEmpty)
    }
}

/// One the tests say what of it there is, and what becomes of what is asked of it.
nonisolated private final class ScriptedGroup: CondrKit.Group, @unchecked Sendable {
    struct State {
        var rows: [GroupRow] = []
        var now: GroupNow
        var chats: [UInt64: ScriptedChat] = [:]
        var fails: MobileError?
        var sent: [(text: String, reply: UInt64?)] = []
        /// What was last asked whom it goes to.
        var written: [ChatPart] = []
        var left = 0
    }
    let state: Mutex<State>

    init(_ now: GroupNow) {
        state = Mutex(State(now: now))
        super.init(noHandle: CondrKit.Group.NoHandle())
    }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }

    override func take() -> GroupChanges {
        state.withLock { GroupChanges(order: $0.rows.map(\.id), rows: $0.rows, now: $0.now) }
    }
    override func text(row: UInt64) -> String? { "Done.\nAll of it." }
    override func goes(parts: [ChatPart], replyTo: UInt64?) -> GroupGoes {
        state.withLock { $0.written = parts }
        return .everyone
    }
    override func member(pane: UInt64) throws -> Chat {
        try state.withLock { state in
            guard let chat = state.chats[pane] else {
                throw MobileError.Refused(message: "no such Member")
            }
            return chat
        }
    }
    override func send(parts: [ChatPart], replyTo: UInt64?, steer: Bool) throws -> GroupSent {
        try state.withLock { state in
            state.sent.append((parts.text, replyTo))
            if let failure = state.fails { throw failure }
            return GroupSent(to: [], queued: false)
        }
    }
    override func takeBack(message: String) throws -> GroupTaken {
        GroupTaken(parts: [.text(text: message)], reply: reply(row: 7))
    }
    override func reply(row: UInt64) -> GroupReplied? {
        GroupReplied(row: row, by: .you, parts: [.text(text: "Done.\nAll of it.")])
    }
    override func leave() { state.withLock { $0.left += 1 } }
}

/// The group chat on screen, and the pages of its Members over it.
struct GroupSessionTests {
    private let lead = PaneRef(address: Fixture.address, pane: 8)

    /// A Workspace whose only Pane is a group chat of `members`.
    private func world(_ status: AgentStatus, _ group: ScriptedGroup) -> FakeClient.State {
        var world = Fixture.world(status)
        world.group = group
        world.chat = ScriptedChat()
        world.workspaces[Fixture.address]?[0].panes[0].group = true
        world.workspaces[Fixture.address]?[0].members = [8, 9].map { id in
            PaneView(
                id: id, title: id == 8 ? "lead" : "dev", agent: nil, attention: false,
                exited: false, chat: true, memberOf: 7)
        }
        return world
    }

    private func request(_ id: String, at: UInt64) -> ChatRequest {
        ChatRequest(
            id: id, at: at, content: .unknown(summary: ""), blocking: true, whole: true)
    }

    private func asking(_ requests: [ChatRequest]) -> ScriptedChat {
        let chat = ScriptedChat()
        chat.state.withLock { $0.requests = requests }
        return chat
    }

    private func until(_ met: () -> Bool) async throws {
        for _ in 0..<400 where !met() { try await Task.sleep(for: .milliseconds(5)) }
        #expect(met())
    }

    private func open(_ session: Session) async throws -> GroupRoom {
        let room = try #require(session.enterGroup(Fixture.ref))
        room.lay(ChatStyle(width: 402))
        try await until { room.now != nil }
        return room
    }

    @Test func whoAskedFirstIsAnsweredFirst() async throws {
        let scripted = ScriptedGroup(
            group([member("lead", 8, .blocked), member("dev", 9, .blocked)]))
        let (later, first) = (asking([request("b", at: 20)]), asking([request("a", at: 10)]))
        scripted.state.withLock { $0.chats = [8: later, 9: first] }
        let (session, _, _, _) = Fixture.session(FakeClient(world(.blocked, scripted)))
        let room = try await open(session)
        try await until { room.asks.count == 2 }
        #expect(room.asks.map(\.member.name) == ["dev", "lead"])
        #expect(room.turned == "9/a")
        room.turn(by: 1)
        #expect(room.turned == "8/b")

        // The one on show stays there when another comes before it.
        later.state.withLock { $0.requests.append(self.request("c", at: 15)) }
        session.group?.refresh(8)
        try await until { room.asks.count == 3 }
        #expect(room.turned == "8/b")
        #expect(room.asks.map(\.id) == ["9/a", "8/c", "8/b"])
        room.turn(by: 1)
        #expect(room.turned == "9/a", "the first after the last")

        // Answered elsewhere, it goes, and its Chat is let go with its last.
        scripted.state.withLock { $0.now.members[1].status = .working }
        room.refresh()
        try await until { room.asks.count == 2 }
        #expect(room.turned == "8/c")
        #expect(first.state.withLock { $0.left } == 1)
    }

    /// As in a Chat: what a hand types next is not meant for it.
    @Test func whatIsAskedUnderAHandThatTypesWaitsOnItsBar() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        scripted.state.withLock { $0.chats = [9: self.asking([self.request("a", at: 10)])] }
        let (session, _, _, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        let room = try await open(session)
        room.typing = true
        scripted.state.withLock { $0.now.members[1].status = .blocked }
        room.refresh()
        try await until { !room.asks.isEmpty }
        #expect(room.aside)
        scripted.state.withLock { $0.now.members[1].status = .idle }
        room.refresh()
        try await until { room.asks.isEmpty }
        #expect(!room.aside)
    }

    @Test func aReplySaysWhatItAnswersAndComesBackWithItsMessage() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        scripted.state.withLock {
            $0.rows = [
                GroupRow(
                    id: 4, at: 0,
                    content: .said(
                        by: speaker("dev", 9), blocks: [text("Done.")], reply: nil,
                        undelivered: [], changed: nil))
            ]
            $0.fails = .Refused(message: "no")
        }
        let (session, _, alerts, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        let room = try await open(session)
        let writer = room.writer
        room.reply(to: "4")
        #expect(writer.reply == .init(row: 4, author: "You", words: "Done."))
        writer.draft.text = "thanks"
        writer.send()
        #expect(writer.reply == nil)
        try await until { alerts.error == "no" }
        #expect(writer.draft.text == "thanks")
        #expect(writer.reply?.row == 4)
        #expect(scripted.state.withLock { $0.sent.map(\.reply) } == [4])

        writer.reply = nil
        writer.takeBack("later")
        try await until { writer.reply?.row == 7 }
        #expect(writer.draft.text == "later\nthanks")
    }

    @Test func whomItGoesToIsNamedFirst() async throws {
        let scripted = ScriptedGroup(
            group([member("lead", 8), member("dev", 9), member("dev-2", 10)]))
        let (session, _, _, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        let room = try await open(session)
        let people = room.people("")
        #expect(people.map(\.name) == ["lead", "dev", "dev-2", "all"])
        #expect(room.people("DEV").map(\.name) == ["dev", "dev-2"])

        let writer = room.writer
        writer.draft.text = "look at it"
        writer.address(people[2], among: people)
        #expect(writer.draft.text == "@dev-2 look at it")
        // In place of those it begins with, not of one within it.
        writer.draft.text = "@dev-2 @LEAD  ask @dev"
        writer.address(people[3], among: people)
        #expect(writer.draft.text == "@all ask @dev")
        writer.draft.text = "@device is a word"
        writer.address(people[1], among: people)
        #expect(writer.draft.text == "@dev @device is a word")

        // A folder called as a Member is one still, as it is sent.
        writer.draft = ChatDraft(
            text: "@dev/ is old", named: [ChatDraft.Named(path: "dev/", folder: true)])
        #expect(room.goes == .everyone)
        #expect(
            scripted.state.withLock { $0.written }
                == [.reference(path: "dev/", folder: true), .text(text: " is old")])
    }

    /// As they are written in a message of one's own, and as an Agent's text has them.
    @Test func aNameLeadsToItsMember() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        let (session, _, _, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        let room = try await open(session)
        let parts: [ChatPart] = [
            .mention(text: "@dev"), .text(text: " and "), .mention(text: "@所有人"),
        ]
        let links = parts.bubble.text.runs.compactMap(\.link)
        #expect(String(parts.bubble.text.characters) == "@dev and @所有人")
        var led: [UInt64?] = []
        for link in links
            + [URL(string: "condr-member:lead"), URL(string: "condr-member:")]
            .compactMap(\.self)
        {
            #expect(room.follow(link) { led.append($0) })
        }
        #expect(led == [9, nil, 8, nil])
        #expect(room.follow(try #require(URL(string: "https://condr.dev"))) { _ in } == false)
    }

    @Test func aMembersPageIsOverItsGroup() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        let client = FakeClient(world(.working, scripted))
        let (session, router, alerts, _) = Fixture.session(client)
        #expect(session.agents.map(\.agent.label) == ["Fix the thing"], "its Team's name")
        #expect(session.agents.map(\.agent.kind) == [AgentMarks.group])
        router.agentsPath = [.pane(Fixture.ref)]
        let room = try await open(session)

        router.push(lead)
        #expect(router.over(Fixture.ref) == lead)
        session.leave(Fixture.ref)
        #expect(session.enter(lead) != nil)
        #expect(session.group === room, "it is still there below")
        #expect(scripted.state.withLock { $0.left } == 0)
        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].agent?.status = .done
            state.changes = [.device(address: Fixture.address)]
        }
        session.refresh()
        #expect(alerts.banner == nil, "the person is in it")
        func asks(_ detail: String) {
            client.update { state in
                state.workspaces[Fixture.address]?[0].panes[0].agent?.status = .error
                state.workspaces[Fixture.address]?[0].panes[0].agent?.detail = detail
                state.changes = [.device(address: Fixture.address)]
            }
            session.refresh()
        }
        asks("lead: overloaded")
        #expect(alerts.banner == nil, "it is on the page")
        asks("dev: overloaded")
        #expect(alerts.banner?.title == "Fix the thing failed", "another one, in the same state")

        router.agentsPath.removeLast()
        #expect(session.enterGroup(Fixture.ref) === room)
        session.leave(lead)
        #expect(session.chat == nil)
        #expect(session.shown == Fixture.ref)

        router.agentsPath = []
        session.leave(Fixture.ref)
        #expect(session.group == nil)
        #expect(session.shown == nil)
        #expect(scripted.state.withLock { $0.left } == 1)
    }

    /// Both pages go at once where the stack is emptied from the Member's.
    @Test func theGroupGoesWithThePageOverIt() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        let (session, router, _, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        router.agentsPath = [.pane(Fixture.ref), .pane(lead)]
        _ = try await open(session)
        session.enter(lead)
        router.agentsPath = []
        session.leave(lead)
        #expect(session.group == nil)
        #expect(scripted.state.withLock { $0.left } == 1)
    }

    /// The same group is open in the other tab, which is not on screen.
    @Test func aGroupIsLeftWhereverElseItIsOpen() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        let (session, router, _, _) = Fixture.session(FakeClient(world(.idle, scripted)))
        router.devicesPath = [.pane(Fixture.ref), .pane(lead)]
        router.agentsPath = [.pane(Fixture.ref)]
        _ = try await open(session)
        router.agentsPath = []
        session.leave(Fixture.ref)
        #expect(session.group == nil)
    }

    @Test func whatIsWrittenToAMemberIsKept() async throws {
        let scripted = ScriptedGroup(group([member("lead", 8), member("dev", 9)]))
        let client = FakeClient(world(.idle, scripted))
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let (session, _, _, _) = Fixture.session(client, drafts: drafts)
        for pane: UInt64 in [8, 9] {
            drafts[PaneRef(address: Fixture.address, pane: pane)] = ChatDraft(text: "half")
        }
        client.update { state in
            state.workspaces[Fixture.address]?[0].members.removeLast()
            state.changes = [.device(address: Fixture.address)]
        }
        session.refresh()
        #expect(drafts[lead].text == "half")
        #expect(drafts[PaneRef(address: Fixture.address, pane: 9)].text.isEmpty)
    }

    /// Paused, it needs the person, but nobody in it asks anything.
    @Test func aPausedGroupSaysSo() {
        let client = FakeClient(world(.working, ScriptedGroup(group([]))))
        let (session, _, alerts, _) = Fixture.session(client)
        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].agent?.status = .blocked
            state.changes = [.device(address: Fixture.address)]
        }
        session.refresh()
        #expect(alerts.banner?.title == "Fix the thing needs you")
        #expect(alerts.banner?.detail == "Paused · condr · desk")
    }

    @Test func aGroupIsStartedWithATeam() async throws {
        let client = FakeClient(Fixture.world(.idle))
        let (session, _, _, _) = Fixture.session(client)
        #expect(try await session.teams(Fixture.address).map(\.name) == ["web"])
        let ref = try await session.startGroup(Fixture.address, 1, team: "web")
        #expect(ref.pane == 9)
        #expect(client.state.withLock { $0.asked } == ["group 1 web"])
    }
}
