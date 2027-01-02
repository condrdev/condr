import CondrKit
import Observation
import SwiftUI
import UIKit

/// `Group` is SwiftUI's in the app: the library's own, a group chat, is `CondrKit.Group`.
typealias Group = SwiftUI.Group

/// What a Chat and a group chat (ADR 0120) both do for the page that shows one.
nonisolated protocol Conversing: AnyObject, Sendable {
    func loadEarlier() throws
    func goOn() throws
    func searchFiles(query: String) throws -> [ChatFile]
    func uploadImage(image: Data, mime: String, name: String?) throws -> ChatPart
    func uploadFile(path: String) throws -> ChatPart
    func image(id: String) throws -> Data
    func leave()
}

nonisolated extension Chat: Conversing {}
nonisolated extension CondrKit.Group: Conversing {}

/// One whom a message in a group chat can go to.
struct Person: Identifiable {
    var id: String { name }
    let name: String
    /// Its Agent's id; none for everyone at once.
    let kind: String?
    let says: String
}

/// A conversation on screen, a Chat's or a group chat's: its rows as they were laid out, what
/// is written to it, and its images.
@Observable
@MainActor
class Room {
    let ref: PaneRef
    private(set) var items: [ChatItem] = []
    /// Nothing is there to read. Apart from the items, which change as text arrives: a view
    /// that asked them would be drawn again each time.
    private(set) var isEmpty = true
    /// The phone does not have all there is, so nothing can be sent; as until the first
    /// reading.
    private(set) var updating = true
    /// Bumped to bring the conversation to its end.
    private(set) var follow = 0
    var following = true
    /// A field has the keyboard: what is typed next is meant for that.
    @ObservationIgnored var typing = false

    @ObservationIgnored let writer: ChatWriter
    @ObservationIgnored let alerts: Alerts
    @ObservationIgnored private let source: any Conversing
    @ObservationIgnored private(set) var style: ChatStyle?
    @ObservationIgnored private var reading = false
    @ObservationIgnored private var stale = false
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

    init(_ ref: PaneRef, source: any Conversing, writer: ChatWriter, alerts: Alerts) {
        self.ref = ref
        self.source = source
        self.writer = writer
        self.alerts = alerts
        writer.room = self
    }

    // MARK: What each does in its own way

    /// Takes what changed.
    func read(_ style: ChatStyle, notLoaded: String?, spread: Set<String>) async {}

    /// There is a page before the first row, which can be asked for.
    var hasEarlier: Bool { false }

    /// What `/` lists.
    var commands: [ChatCommand] { [] }

    /// Whom `@` names, as far as it goes; nobody in a Chat.
    func people(_ query: String) -> [Person] { [] }

    /// Nothing says that images are refused.
    var takesImages: Bool { true }

    func send(_ message: ChatWriter.Sending, steer: Bool) async throws {}

    /// Takes a message out of the queue, with what it answers in a group chat.
    func takeBack(_ message: String) async throws -> (parts: [ChatPart], reply: ChatWriter.Reply?) {
        ([], nil)
    }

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
                await read(style, notLoaded: notLoaded, spread: spread)
            } while stale
            reading = false
        }
    }

    func show(_ items: [ChatItem]) {
        self.items = items
        if isEmpty != items.isEmpty { isEmpty = items.isEmpty }
    }

    func isUpdating(_ now: Bool) {
        // Connected again, it may come.
        if now { notLoaded = nil }
        guard updating != now else { return }
        updating = now
        if !now { writer.caughtUp() }
    }

    /// Brings the conversation to its end, and keeps it there.
    func toEnd() { follow += 1 }

    func loadEarlier(again: Bool = false) {
        guard hasEarlier, !updating, !loadsEarlier, again || notLoaded == nil else { return }
        loadsEarlier = true
        Task {
            if again { say(nil) }
            do {
                try await reach { try $0.loadEarlier() }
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

    func leave() { source.leave() }

    /// A Call the library waits on, off the main thread.
    func wait<Source: Sendable, Answer: Sendable>(
        _ source: Source, moves: Bool = false,
        _ call: @escaping @Sendable (Source) throws -> Answer
    ) async throws -> Answer {
        try await withCheckedThrowingContinuation { waiting in
            (moves ? Self.moves : Self.calls).addOperation {
                waiting.resume(with: Result { try call(source) })
            }
        }
    }

    /// One that a Chat and a group chat have in common.
    func reach<Answer: Sendable>(
        _ call: @escaping @Sendable (any Conversing) throws -> Answer
    ) async throws -> Answer { try await wait(source, call) }

    /// An upload, or an image to fetch.
    func move<Answer: Sendable>(
        _ call: @escaping @Sendable (any Conversing) throws -> Answer
    ) async throws -> Answer { try await wait(source, moves: true, call) }

    /// One whose failure is said and nothing more.
    func attempt(_ call: @escaping () async throws -> Void) {
        Task {
            do { try await call() } catch { alerts.report(error.words) }
        }
    }

    func goOn() { attempt { try await self.reach { try $0.goOn() } } }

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
        let small = try? await move { source -> UIImage? in
            let whole = UIImage(data: try source.image(id: image.id))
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
        try await move { source in
            let folder = Self.opened.appending(path: UUID().uuidString)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let kind = image.mime.split(separator: "/").last.map(String.init) ?? "png"
            let file = folder.appending(path: "\(localized("Image")).\(kind)")
            try source.image(id: image.id).write(to: file)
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
