import CondrKit
import Observation
import UIKit

/// A row SwiftUI draws: one of the conversation's, or one the app adds to it.
nonisolated enum ChatLine: Hashable, Sendable {
    case row(ChatRowContent, allImages: Bool)
    /// Copy, how long its Turn took and when it ended, under the answer that ended it.
    case foot(answer: String, ChatFoot)
    /// What there is before the first row.
    case earlier(ChatEarlier)
    /// Why that did not come.
    case notLoaded(String)
    /// A line of the app's own.
    case note(String)
    case step(ChatStep)
    case todo(ChatTodo)
    case images([ChatImage])
    case group(GroupLine)

    /// What its height hangs on: rows of one line are all as tall.
    var sizing: AnyHashable {
        switch self {
        case .foot: "foot"
        case .row(.steps(_, _, _, _, nil, _, let images), _) where images.isEmpty: "steps"
        case .row(.running, _): "running"
        case .step: "step"
        default: self
        }
    }
}

/// What changed in a Chat, with its text laid out.
nonisolated struct ChatReading: Sendable {
    var items: [ChatItem]
    /// The answers another Chat can begin with.
    var forks: Set<String>
    var changes: ChatChanges
}

/// Takes a Chat's changes and lays its text out, one change after the other and never on the
/// main thread (ADR 0115).
actor ChatReader {
    private let chat: Chat
    private var type: ChatType?
    private var order: [String] = []
    private var rows: [String: ChatRowContent] = [:]
    private var texts: [String: LaidText] = [:]
    private var now: ChatNow?

    init(_ chat: Chat) { self.chat = chat }

    func read(_ style: ChatStyle, notLoaded: String?, spread: Set<String>) -> ChatReading {
        let changes = chat.take()
        take(changes, style)
        return ChatReading(
            items: conversation(
                order, rows, texts: texts, now: now, notLoaded: notLoaded, spread: spread),
            forks: Set(
                rows.compactMap { id, content in
                    if case .answer(_, _, _, let foot?) = content, foot.forks { id } else { nil }
                }), changes: changes)
    }

    private func take(_ changes: ChatChanges, _ style: ChatStyle) {
        if type?.style != style {
            type = ChatType(style: style)
            texts = [:]
        }
        let type = type ?? ChatType(style: style)
        for row in changes.rows { rows[row.id] = row.content }
        for growth in changes.grown {
            guard case .answer(let blocks, _, _, _) = rows[growth.id] else { continue }
            let grown = Array(blocks.prefix(Int(growth.keep))) + growth.blocks
            rows[growth.id] = .answer(
                blocks: grown, running: growth.running, cut: growth.cut, foot: growth.foot)
            if let was = texts[growth.id] {
                texts[growth.id] = type.lay(
                    grown, keep: Int(growth.keep), row: growth.id, was: was)
            }
        }
        for row in changes.rows {
            guard case .answer(let blocks, _, _, _) = row.content else { continue }
            texts[row.id] = type.lay(blocks, row: row.id, was: texts[row.id] ?? LaidText())
        }
        if let order = changes.order {
            self.order = order
            let kept = Set(order)
            rows = rows.filter { kept.contains($0.key) }
            texts = texts.filter { kept.contains($0.key) }
        }
        for case (let id, .answer(let blocks, _, _, _)) in rows where texts[id] == nil {
            texts[id] = type.lay(blocks, row: id)
        }
        now = changes.now ?? now
    }
}

/// The conversation as the list shows it, first to last.
nonisolated func conversation(
    _ order: [String], _ rows: [String: ChatRowContent], texts: [String: LaidText], now: ChatNow?,
    notLoaded: String? = nil, spread: Set<String> = []
) -> [ChatItem] {
    var items: [ChatItem] = []
    if let earlier = now?.earlier, earlier != .nothing, !order.isEmpty {
        let line = notLoaded.map(ChatLine.notLoaded) ?? .earlier(earlier)
        items.append(ChatItem(ChatItem.ID(row: "earlier"), gap: 8, line))
    }
    // An answer's foot stands below the files its Turn changed.
    var foot: (row: String, line: ChatLine)?
    func close() {
        guard let ended = foot else { return }
        // Its marks have room of their own around them.
        items.append(ChatItem(ChatItem.ID(row: ended.row, block: .max), gap: 0, ended.line))
        foot = nil
    }
    /// What the row above leaves free below it, being as tall as a finger needs.
    func spare() -> CGFloat {
        switch items.last?.body {
        case .line(.foot), .line(.row(.steps, _)): 8
        default: 0
        }
    }
    for id in order {
        guard let content = rows[id] else { continue }
        if case .files = content {} else { close() }
        if case .answer(_, _, let cut, let end) = content {
            let first = items.count
            let gap = 14 - spare()
            items += texts[id]?.items ?? []
            if first < items.count { items[first].gap = gap }
            if let cut {
                items.append(
                    ChatItem(
                        ChatItem.ID(row: id, block: .max, part: 1), gap: 10,
                        .note(restNotShown(cut))))
            }
            foot = end.map { (id, .foot(answer: id, $0)) }
            continue
        }
        let gap: CGFloat =
            switch content {
            case .message: 26
            case .steps, .running: 8
            default: 16
            }
        items.append(
            ChatItem(
                ChatItem.ID(row: id), gap: gap - spare(),
                .row(content, allImages: spread.contains(id))))
    }
    close()
    if !items.isEmpty { items[0].gap = 8 }
    return items
}

/// Why a text ends where it does.
nonisolated func restNotShown(_ bytes: UInt64) -> String {
    let size = Int64(clamping: bytes).formatted(.byteCount(style: .file))
    return localized("The rest is not shown (\(size) in all)")
}

/// The same of what a command printed.
nonisolated func onlyTheEnd(_ bytes: UInt64) -> String {
    let size = Int64(clamping: bytes).formatted(.byteCount(style: .file))
    return localized("Only the end is shown (\(size) in all)")
}

/// What was put into a Request's form so far.
struct ChatForm {
    var denying = false
    var reason = ""
    /// The question on show, and what was given to each by its id.
    var at = 0
    var replies: [String: ChatReply] = [:]
    /// It was asked to go on without a right answer, so what is wrong is said.
    var tried = false
}

/// The Chat on screen: what the library says of it, and what the person does there.
@Observable
@MainActor
final class ChatRoom: Room {
    /// The conversation, let go of while its Agent was idle or never read, is on its way.
    var isRestoring: Bool {
        guard let now, now.earlier == .loading else { return false }
        if case .problem = now.phase { return false }
        return true
    }
    /// The answers another Chat can begin with.
    private(set) var forks: Set<String> = []
    /// None until the first reading.
    private(set) var now: ChatNow?
    private(set) var queue = ChatQueue(messages: [], paused: nil, goesOn: false)
    /// Those that hold the Agent first, then the oldest; the one being written in stays.
    private(set) var requests: [ChatRequest] = []
    /// The Requests put aside on a bar.
    var folded: Set<String> = []
    var forms: [String: ChatForm] = [:]
    private(set) var offer: ChatOffer?
    /// Counts the changes to steps, for a page that shows some.
    private(set) var steps = 0
    /// The Requests the Server was asked to take an answer to, until it did.
    private(set) var answering: Set<String> = []
    /// Why the whole of a Request did not come.
    private(set) var unread: [String: String] = [:]

    @ObservationIgnored let chat: Chat
    /// What it asks, or whether it can go on at all, is another: a group chat shows that of its
    /// Members.
    @ObservationIgnored var asks: () -> Void = {}
    @ObservationIgnored private let reader: ChatReader
    @ObservationIgnored private var fetching: Set<String> = []

    init(_ ref: PaneRef, chat: Chat, writer: ChatWriter, alerts: Alerts) {
        self.chat = chat
        reader = ChatReader(chat)
        super.init(ref, source: chat, writer: writer, alerts: alerts)
    }

    /// A message can go somewhere.
    var takesMessages: Bool {
        guard case .problem(_, _, _, _, _, _, let canWrite) = now?.phase else { return true }
        return canWrite
    }

    /// A message waits its turn: past a question the Agent does not stand still for, it goes at
    /// once.
    var queuesMessages: Bool { now?.working == true || requests.contains(where: \.blocking) }

    /// The one it runs with, as it is offered.
    var model: ChatModelChoice? { offer?.models.first { $0.id == now?.model } }

    /// What `/` lists: `/fast` only with a model that has it.
    override var commands: [ChatCommand] {
        (offer?.commands ?? []).filter {
            !($0.fromCondr && $0.name == "fast" && model?.fast == nil)
        }
    }

    override var takesImages: Bool { now?.takesImages != false }

    // MARK: Reading

    override var hasEarlier: Bool { now?.earlier == .more }

    override func read(_ style: ChatStyle, notLoaded: String?, spread: Set<String>) async {
        let reading = await reader.read(style, notLoaded: notLoaded, spread: spread)
        show(reading.items)
        if forks != reading.forks { forks = reading.forks }
        let changes = reading.changes
        if let now = changes.now {
            self.now = now
            isUpdating(now.updating)
        }
        if let queue = changes.queue { self.queue = queue }
        if let offer = changes.offer { self.offer = offer }
        if let requests = changes.requests {
            show(requests)
            let waiting = Set(requests.map(\.id))
            answering.formIntersection(waiting)
            folded.formIntersection(waiting)
            unread = unread.filter { waiting.contains($0.key) }
            forms = forms.filter { waiting.contains($0.key) }
            for request in requests where !request.whole { fetchWhole(request.id) }
        }
        if changes.requests != nil || changes.now != nil { asks() }
        if changes.steps { steps += 1 }
        // Not for text that grows.
        if changes.order != nil || !changes.rows.isEmpty || changes.steps {
            writer.lookAgain()
        }
    }

    /// The first is on show. One that comes there under a hand that types waits on its bar,
    /// where the next letter or tap, meant for what was there, answers nothing.
    private func show(_ requests: [ChatRequest]) {
        var next = requests.filter(\.blocking) + requests.filter { !$0.blocking }
        let shown = self.requests.first?.id
        if typing, let shown, !folded.contains(shown),
            let at = next.firstIndex(where: { $0.id == shown })
        {
            next.insert(next.remove(at: at), at: 0)
        } else if typing, let first = next.first?.id, first != shown {
            folded.insert(first)
        }
        self.requests = next
    }

    // MARK: Asking

    /// A Call the library waits on, off the main thread.
    func ask<Answer: Sendable>(_ call: @escaping @Sendable (Chat) throws -> Answer) async throws
        -> Answer
    { try await wait(chat, call) }

    /// One whose failure is said and nothing more.
    func act(_ call: @escaping @Sendable (Chat) throws -> Void) {
        attempt { try await self.ask(call) }
    }

    override func send(_ message: ChatWriter.Sending, steer: Bool) async throws {
        _ = try await ask { try $0.send(parts: message.parts, steer: steer) }
    }

    override func takeBack(
        _ message: String
    ) async throws -> (parts: [ChatPart], reply: ChatWriter.Reply?) {
        (try await ask { try $0.takeBack(message: message) }, nil)
    }

    // MARK: Requests

    /// Nothing of a Request can be allowed before all of it is here.
    func fetchWhole(_ request: String) {
        guard fetching.insert(request).inserted else { return }
        unread[request] = nil
        Task {
            do { try await ask { try $0.wholeRequest(request: request) } } catch {
                unread[request] = error.words
            }
            fetching.remove(request)
        }
    }

    func answer(_ request: String, _ answer: ChatAnswer) {
        guard answering.insert(request).inserted else { return }
        Task {
            do { try await ask { try $0.answer(request: request, answer: answer) } } catch {
                answering.remove(request)
                // It is gone from here in a moment.
                if case .RequestClosed? = error as? MobileError {
                    alerts.notify(localized("This request was already answered or withdrawn"))
                } else {
                    alerts.report(error.words)
                }
            }
        }
    }
}
