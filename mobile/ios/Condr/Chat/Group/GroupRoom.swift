import CondrKit
import Observation
import SwiftUI

/// What SwiftUI draws of a group chat's rows (ADR 0120): all but the text a Member said.
nonisolated enum GroupLine: Hashable, Sendable {
    case mine(
        sender: ChatSender?, parts: [ChatPart], reply: GroupAuthor?, undelivered: [String],
        allImages: Bool)
    /// Who said what is under it, and when.
    case head(GroupSpeaker, at: UInt64, reply: GroupAuthor?)
    /// What its Turn changed, which its Chat shows.
    case changed(GroupChanged, by: UInt64)
    case undelivered([String])
    case failed(detail: String, retries: Bool)
    /// What happened, in a line of its own.
    case event(GroupRowContent)
    /// A Member the person waits for, where its answer will stand.
    case awaited(GroupMember)
    /// The others at work.
    case others([GroupMember])
}

/// What a link to a Member begins with, its name after it; none for everyone.
nonisolated let memberScheme = "condr-member"

/// What changed in a group chat, with its text laid out.
nonisolated struct GroupReading: Sendable {
    let items: [ChatItem]
    let now: GroupNow?
}

/// Takes a group chat's changes and lays its text out, as `ChatReader` does a Chat's.
actor GroupReader {
    private let group: CondrKit.Group
    private var type: ChatType?
    private var order: [UInt64] = []
    private var rows: [UInt64: GroupRow] = [:]
    private var texts: [UInt64: LaidText] = [:]
    private var now: GroupNow?

    init(_ group: CondrKit.Group) { self.group = group }

    func read(_ style: ChatStyle, notLoaded: String?, spread: Set<String>) -> GroupReading {
        let changes = group.take()
        if type?.style != style {
            type = ChatType(style: style)
            texts = [:]
        }
        let type = type ?? ChatType(style: style)
        for row in changes.rows {
            rows[row.id] = row
            guard case .said(_, let blocks, _, _, _) = row.content else { continue }
            texts[row.id] = type.lay(
                blocks, row: String(row.id), was: texts[row.id] ?? LaidText())
        }
        if let order = changes.order {
            self.order = order
            let kept = Set(order)
            rows = rows.filter { kept.contains($0.key) }
            texts = texts.filter { kept.contains($0.key) }
        }
        for (id, row) in rows where texts[id] == nil {
            guard case .said(_, let blocks, _, _, _) = row.content else { continue }
            texts[id] = type.lay(blocks, row: String(id))
        }
        now = changes.now ?? now
        let items = conversation(
            order.compactMap { rows[$0] }, texts: texts, members: now?.members ?? [],
            earlier: now?.earlier == true, notLoaded: notLoaded, spread: spread)
        return GroupReading(items: items, now: changes.now)
    }
}

/// A group's conversation as the list shows it, first to last.
nonisolated func conversation(
    _ rows: [GroupRow], texts: [UInt64: LaidText], members: [GroupMember] = [],
    earlier: Bool = false, notLoaded: String? = nil, spread: Set<String> = []
) -> [ChatItem] {
    var items: [ChatItem] = []
    if earlier, !rows.isEmpty {
        items.append(
            ChatItem(
                ChatItem.ID(row: "earlier"), gap: 8,
                notLoaded.map(ChatLine.notLoaded) ?? .earlier(.more)))
    }
    for row in rows {
        let id = String(row.id)
        func put(_ line: GroupLine, _ part: Int = 0, gap: CGFloat) {
            items.append(
                ChatItem(ChatItem.ID(row: id, block: .max, part: part), gap: gap, .group(line)))
        }
        switch row.content {
        case .mine(let sender, let parts, let reply, let undelivered):
            put(
                .mine(
                    sender: sender, parts: parts, reply: reply, undelivered: undelivered,
                    allImages: spread.contains(id)), gap: 26)
        case .said(let by, _, let reply, let undelivered, let changed):
            put(.head(by, at: row.at, reply: reply), gap: 20)
            var text = texts[row.id]?.items ?? []
            if !text.isEmpty { text[0].gap = 4 }
            items += text
            if let changed, let member = by.member {
                put(.changed(changed, by: member), 1, gap: 10)
            }
            if !undelivered.isEmpty { put(.undelivered(undelivered), 2, gap: 6) }
        case .failed(let by, let detail, let retries):
            put(.head(by, at: row.at, reply: nil), gap: 20)
            put(.failed(detail: detail, retries: retries), 1, gap: 6)
        case .joined, .left, .answered, .silent, .stopped, .unknown:
            put(.event(row.content), gap: 14)
        }
    }
    // Work in a Member's own Chat leaves a group nobody wrote in as it is.
    if !rows.isEmpty {
        for member in members where member.awaited && member.isBusy {
            items.append(
                ChatItem(
                    ChatItem.ID(row: "member \(member.pane)"), gap: 20, .group(.awaited(member))))
        }
        let others = members.filter { !$0.awaited && $0.status == .working }
        if !others.isEmpty {
            items.append(ChatItem(ChatItem.ID(row: "others"), gap: 14, .group(.others(others))))
        }
    }
    if !items.isEmpty { items[0].gap = 8 }
    return items
}

/// Something a Member asks the person, which its Chat takes the answer to.
struct Asked: Identifiable {
    let member: GroupMember
    let room: ChatRoom
    /// None where it asks whether its folder is trusted, before it can start at all.
    let request: ChatRequest?

    var id: String { "\(member.pane)/\(request?.id ?? "trust")" }
}

/// The group chat on screen (ADR 0120): what was said, its Members, and what they ask.
@Observable
@MainActor
final class GroupRoom: Room {
    /// None until the first reading.
    private(set) var now: GroupNow?
    /// What the Members ask, who asked first before the others.
    private(set) var asks: [Asked] = []
    /// The one on show; the person turns to another.
    private(set) var turned: Asked.ID?
    /// They are put aside, on a bar.
    var aside = false

    @ObservationIgnored let group: CondrKit.Group
    @ObservationIgnored private let reader: GroupReader
    @ObservationIgnored private let drafts: ChatDrafts
    /// The Chats of the Members that wait for the person, by their Panes.
    @ObservationIgnored private var chats: [UInt64: ChatRoom] = [:]
    /// Each of them was read once, so what is on show stays there when another asks. Until then
    /// the one that answered first need not be the one that asked first.
    @ObservationIgnored private var settled = false

    init(
        _ ref: PaneRef, group: CondrKit.Group, writer: ChatWriter, drafts: ChatDrafts,
        alerts: Alerts
    ) {
        self.group = group
        self.drafts = drafts
        reader = GroupReader(group)
        super.init(ref, source: group, writer: writer, alerts: alerts)
    }

    var members: [GroupMember] { now?.members ?? [] }

    func member(_ name: String) -> GroupMember? { members.first { $0.name == name } }

    func page(of member: UInt64) -> PaneRef { PaneRef(address: ref.address, pane: member) }

    override func people(_ query: String) -> [Person] {
        let all =
            members.map { Person(name: $0.name, kind: $0.kind, says: $0.doing ?? $0.agent) }
            + [Person(name: localized(.everyone), kind: nil, says: "")]
        guard !query.isEmpty else { return all }
        return all.filter {
            $0.name.range(of: query, options: [.caseInsensitive, .anchored]) != nil
        }
    }

    /// Whom what is written goes to.
    var goes: GroupGoes {
        // The Members decide it too, which come and go.
        _ = now?.members
        return group.goes(parts: writer.draft.parts, replyTo: writer.reply?.row)
    }

    // MARK: Reading

    override var hasEarlier: Bool { now?.earlier == true }

    override func read(_ style: ChatStyle, notLoaded: String?, spread: Set<String>) async {
        let reading = await reader.read(style, notLoaded: notLoaded, spread: spread)
        show(reading.items)
        guard let now = reading.now else { return }
        self.now = now
        isUpdating(now.updating)
        follow(now.members.filter { $0.status == .blocked }, style)
    }

    /// Has the Chats of those Members here and of no others.
    private func follow(_ blocked: [GroupMember], _ style: ChatStyle) {
        let waiting = Set(blocked.map(\.pane))
        for (pane, room) in chats where !waiting.contains(pane) {
            room.leave()
            chats[pane] = nil
        }
        for pane in waiting where chats[pane] == nil {
            // Its Device is gone, and with it this page.
            guard let chat = try? group.member(pane: pane) else { continue }
            let ref = page(of: pane)
            // Nothing is written to it here.
            let writer = ChatWriter(ref, drafts: drafts, alerts: alerts)
            let room = ChatRoom(ref, chat: chat, writer: writer, alerts: alerts)
            room.asks = { [weak self] in self?.gather() }
            chats[pane] = room
        }
        for room in chats.values { room.lay(style) }
        gather()
    }

    /// The library said that a Chat changed, which may be a Member's.
    func refresh(_ member: UInt64) { chats[member]?.refresh() }

    /// Puts what they ask in order. What comes under a hand that types, in place of what was
    /// there, waits on its bar.
    private func gather() {
        var next: [(at: UInt64, asked: Asked)] = []
        for member in members {
            guard let room = chats[member.pane] else { continue }
            if room.asksForTrust {
                next.append((0, Asked(member: member, room: room, request: nil)))
            }
            next += room.requests.map {
                ($0.at ?? 0, Asked(member: member, room: room, request: $0))
            }
        }
        asks = next.sorted { ($0.at, $0.asked.member.pane) < ($1.at, $1.asked.member.pane) }
            .map(\.asked)
        let shown = settled && asks.contains { $0.id == turned } ? turned : asks.first?.id
        if shown != turned, shown != nil, typing { aside = true }
        if shown == nil { aside = false }
        turned = shown
        settled = !chats.isEmpty && (settled || chats.values.allSatisfy { $0.now != nil })
    }

    /// Shows the one before the one on show or after it, the first after the last.
    func turn(by step: Int) {
        guard let at = asks.firstIndex(where: { $0.id == turned }) else { return }
        turned = asks[(at + step + asks.count) % asks.count].id
    }

    override func leave() {
        for room in chats.values { room.leave() }
        chats = [:]
        super.leave()
    }

    // MARK: Asking

    func act(_ call: @escaping @Sendable (CondrKit.Group) throws -> Void) {
        attempt { [group] in try await self.wait(group, call) }
    }

    override func send(_ message: ChatWriter.Sending, steer: Bool) async throws {
        _ = try await wait(group) {
            try $0.send(parts: message.parts, replyTo: message.reply?.row, steer: steer)
        }
    }

    override func takeBack(
        _ message: String
    ) async throws -> (parts: [ChatPart], reply: ChatWriter.Reply?) {
        let taken = try await wait(group) { try $0.takeBack(message: message) }
        return (taken.parts, taken.reply.map(ChatWriter.Reply.init))
    }

    /// Has the next message answer `row`, which the composer comes back for.
    func reply(to row: String) {
        guard let row = UInt64(row), let replied = group.reply(row: row) else { return }
        writer.reply = ChatWriter.Reply(replied)
        if !asks.isEmpty { aside = true }
    }
}

extension ChatWriter.Reply {
    init(_ replied: GroupReplied) {
        self.init(row: replied.row, author: replied.by.title, words: replied.parts.firstLine)
    }
}

extension ChatRoom {
    /// The Agent waits until its folder is trusted.
    var asksForTrust: Bool {
        if case .problem(.folderNotTrusted, _, _, _, _, _, _) = now?.phase { true } else { false }
    }
}
