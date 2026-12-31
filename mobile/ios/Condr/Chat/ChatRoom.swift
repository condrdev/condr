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
final class ChatRoom {
    let ref: PaneRef
    private(set) var items: [ChatItem] = []
    /// Nothing is there to read. Apart from the items, which change as text arrives: a view
    /// that asked them would be drawn again each time.
    private(set) var isEmpty = true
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
    /// The phone does not have all there is, so nothing can be sent; as until the first
    /// reading. Apart from `now`, which changes with each step.
    private(set) var updating = true
    private(set) var queue = ChatQueue(messages: [], paused: nil, goesOn: false)
    /// Those that hold the Agent first, then the oldest; the one being written in stays.
    private(set) var requests: [ChatRequest] = []
    /// The Requests put aside on a bar.
    var folded: Set<String> = []
    var forms: [String: ChatForm] = [:]
    /// A field has the keyboard: what is typed next is meant for that.
    @ObservationIgnored var typing = false
    private(set) var offer: ChatOffer?
    /// Counts the changes to steps, for a page that shows some.
    private(set) var steps = 0
    /// The Requests the Server was asked to take an answer to, until it did.
    private(set) var answering: Set<String> = []
    /// Why the whole of a Request did not come.
    private(set) var unread: [String: String] = [:]
    /// Bumped to bring the conversation to its end.
    private(set) var follow = 0
    var following = true

    @ObservationIgnored let chat: Chat
    @ObservationIgnored let writer: ChatWriter
    @ObservationIgnored private let reader: ChatReader
    @ObservationIgnored private let alerts: Alerts
    @ObservationIgnored private(set) var style: ChatStyle?
    @ObservationIgnored private var reading = false
    @ObservationIgnored private var stale = false
    @ObservationIgnored private var fetching: Set<String> = []
    @ObservationIgnored private var loadsEarlier = false
    /// Why the page before the first row did not come, which is not asked for again by itself.
    @ObservationIgnored private var notLoaded: String?
    /// The rows that show all their images, not only a line of them.
    @ObservationIgnored private var spread: Set<String> = []
    /// Images as they were decoded, by id. Those longest out of sight go first.
    @ObservationIgnored private let images = {
        let images = NSCache<NSString, UIImage>()
        images.totalCostLimit = 64 << 20
        return images
    }()

    init(_ ref: PaneRef, chat: Chat, writer: ChatWriter, alerts: Alerts) {
        self.ref = ref
        self.chat = chat
        self.writer = writer
        self.alerts = alerts
        reader = ChatReader(chat)
        writer.room = self
    }

    /// A message can go somewhere.
    var takesMessages: Bool {
        guard case .problem(_, _, _, _, _, _, let canWrite) = now?.phase else { return true }
        return canWrite
    }

    /// A message waits its turn: past a question the Agent does not stand still for, it goes at
    /// once.
    var queuesMessages: Bool { now?.working == true || requests.contains(where: \.blocking) }

    // MARK: Reading

    /// The page is this wide and its text this large.
    func lay(_ style: ChatStyle) {
        guard style != self.style else { return }
        self.style = style
        refresh()
    }

    /// The library said something changed. What changes while text is being laid out is read
    /// together afterwards, so nothing piles up.
    func refresh() {
        guard !reading else {
            stale = true
            return
        }
        guard style != nil else { return }
        reading = true
        Task {
            repeat {
                stale = false
                guard let style else { break }
                take(await reader.read(style, notLoaded: notLoaded, spread: spread))
            } while stale
            reading = false
        }
    }

    private func take(_ reading: ChatReading) {
        items = reading.items
        if isEmpty != items.isEmpty { isEmpty = items.isEmpty }
        if forks != reading.forks { forks = reading.forks }
        let changes = reading.changes
        if let now = changes.now {
            self.now = now
            // Connected again, it may come.
            if now.updating { notLoaded = nil }
            if updating != now.updating {
                updating = now.updating
                if !updating { writer.caughtUp() }
            }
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

    /// Brings the conversation to its end, and keeps it there.
    func toEnd() { follow += 1 }

    func loadEarlier(again: Bool = false) {
        guard now?.earlier == .more, !updating, !loadsEarlier,
            again || notLoaded == nil
        else { return }
        loadsEarlier = true
        Task {
            if again { say(nil) }
            do {
                try await ask { try $0.loadEarlier() }
            } catch {
                say(error.words)
            }
            loadsEarlier = false
        }
        func say(_ why: String?) {
            notLoaded = why
            refresh()
        }
    }

    // MARK: Asking

    // What waits on the Device holds its thread, and Swift has one for each core alone: ten
    // photos on their way would keep Interrupt waiting.
    private static let calls = OperationQueue()
    /// What carries much goes a few at a time.
    private static let moves: OperationQueue = {
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 3
        return queue
    }()

    func leave() { chat.leave() }

    /// A Call the library waits on, off the main thread.
    func ask<Answer: Sendable>(_ call: @escaping @Sendable (Chat) throws -> Answer) async throws
        -> Answer
    { try await wait(on: Self.calls, call) }

    /// An upload, or an image to fetch.
    func move<Answer: Sendable>(_ call: @escaping @Sendable (Chat) throws -> Answer) async throws
        -> Answer
    { try await wait(on: Self.moves, call) }

    private func wait<Answer: Sendable>(
        on queue: OperationQueue, _ call: @escaping @Sendable (Chat) throws -> Answer
    ) async throws -> Answer {
        let chat = chat
        return try await withCheckedThrowingContinuation { waiting in
            queue.addOperation { waiting.resume(with: Result { try call(chat) }) }
        }
    }

    /// One whose failure is said and nothing more.
    func act(_ call: @escaping @Sendable (Chat) throws -> Void) {
        Task {
            do { try await ask(call) } catch { alerts.report(error.words) }
        }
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

    // MARK: Images

    /// Shows all of a row's images, or one line of them again.
    func spreadImages(of row: String) {
        if spread.remove(row) == nil { spread.insert(row) }
        refresh()
    }

    func known(_ image: ChatImage) -> UIImage? { images.object(forKey: image.id as NSString) }

    /// An image of the conversation, fetched as it comes into sight.
    func image(_ image: ChatImage) async -> UIImage? {
        if let known = known(image) { return known }
        // As large as a row shows it, not as it came: a conversation may have many.
        let small = try? await move { chat -> UIImage? in
            let whole = UIImage(data: try chat.image(id: image.id))
            return whole?.preparingThumbnail(of: fitting(whole?.size ?? .zero, within: 700))
        }
        guard let small else { return nil }
        keep(small, as: image.id)
        return small
    }

    /// Where they are while one is shown large.
    nonisolated private static let opened = URL.temporaryDirectory.appending(path: "chat-images")

    /// Removes those an app that ended meanwhile left there.
    nonisolated static func sweep() { try? FileManager.default.removeItem(at: opened) }

    /// An image as it came, in a file of its own, which can be shared.
    func file(of image: ChatImage) async throws -> URL {
        try await move { chat in
            let folder = Self.opened.appending(path: UUID().uuidString)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let kind = image.mime.split(separator: "/").last.map(String.init) ?? "png"
            let file = folder.appending(path: "\(localized("Image")).\(kind)")
            try chat.image(id: image.id).write(to: file)
            return file
        }
    }

    func keep(_ image: UIImage, as id: String) {
        let pixels = image.size.width * image.size.height * image.scale * image.scale
        images.setObject(image, forKey: id as NSString, cost: Int(pixels) * 4)
    }
}

/// `size` made to fit in a square of `side`, its shape kept; one that fits stays as it is.
nonisolated func fitting(_ size: CGSize, within side: CGFloat) -> CGSize {
    let scale = min(1, side / max(size.width, size.height, 1))
    return CGSize(width: size.width * scale, height: size.height * scale)
}
