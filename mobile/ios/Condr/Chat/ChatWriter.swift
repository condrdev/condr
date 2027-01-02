import CondrKit
import ImageIO
import Observation
import SwiftUI
import UniformTypeIdentifiers

/// The message being written in a Chat or a group chat: its text, what goes with it, and what
/// `/` and `@` list. Each has one as long as the app runs, since what was sent or chosen may
/// come back after its page was left.
@Observable
@MainActor
final class ChatWriter {
    /// Something chosen to go along that is not on the Device yet.
    struct Upload {
        enum Source {
            case photo(name: String?, read: () async throws -> Data?)
            case file(URL)
            /// Text too long for a message.
            case text(String)
        }
        let name: String
        var image: UIImage?
        /// Why it did not go up. It stays, since it may be nowhere else.
        fileprivate(set) var failed: String?
        fileprivate let source: Source
        fileprivate var tries = 0
        /// The connection ended before it was there.
        fileprivate var dropped = false
    }

    /// A message the Server has not answered.
    struct Sending: Identifiable {
        let id = UUID()
        let parts: [ChatPart]
        /// In a group chat (ADR 0120), what it answers.
        var reply: Reply?
        /// It takes long enough to be said.
        fileprivate(set) var late = false
    }

    /// A message of a group chat that is answered, and what its strip says of it.
    struct Reply: Equatable {
        let row: UInt64
        let author: String
        let words: String
    }

    /// A message of the conversation that is written anew, to be sent in its own place.
    struct Edit {
        let id = UUID()
        let row: String
        /// What was being written before, which comes back.
        fileprivate(set) var aside: ChatDraft
        /// The Agent changed files after the message, and those stay as they are.
        fileprivate(set) var filesStay = false
        /// What the Agent left running, which ends if the person says so.
        var others: String?
    }

    var draft: ChatDraft { didSet { if draft != oldValue { keep() } } }
    /// While there is one, the draft is that message.
    var editing: Edit? { didSet { keep() } }
    /// An edited message is on its way.
    private var replacing = false
    /// The Agent goes back once what is edited is sent, past all that it asks.
    var goesBack: Bool { editing != nil || replacing }
    var selection: TextSelection?
    var reply: Reply?
    private(set) var sending: [Sending] = []
    /// By the place they have in the draft.
    private(set) var uploads: [UUID: Upload] = [:]
    /// What `@` found last, which stands until the next answer.
    private(set) var files: [ChatFile] = []
    private(set) var completion: ChatCompletion?

    /// The conversation as it is open now; none while its page is not there.
    @ObservationIgnored weak var room: Room?
    /// Where that is a Chat, which alone can have a message edited or suggest one.
    private var chat: ChatRoom? { room as? ChatRoom }
    @ObservationIgnored private let ref: PaneRef
    /// None once the Chat is gone, with what was written to it.
    @ObservationIgnored private var drafts: ChatDrafts?
    @ObservationIgnored private let alerts: Alerts
    @ObservationIgnored private var search: Task<Void, Never>?
    @ObservationIgnored private var sentAt: ContinuousClock.Instant?

    init(_ ref: PaneRef, drafts: ChatDrafts, alerts: Alerts) {
        self.ref = ref
        self.drafts = drafts
        self.alerts = alerts
        draft = drafts[ref]
    }

    /// Stores what the next launch begins with: a message counts as unsent until it is
    /// answered, and what is not on the Device is nothing to store. An edited message has its
    /// place in the conversation.
    private func keep() {
        var kept = sending.reversed().reduce(editing?.aside ?? draft) { $0.after($1.parts) }
        kept.attached.removeAll(where: \.isComing)
        drafts?[ref] = kept
    }

    func forget() { drafts = nil }

    // MARK: Sending

    /// An image the present model cannot see is not sent past it.
    var imagesRefused: Bool {
        room?.takesImages == false && draft.attached.contains(where: \.isImage)
    }

    var isReady: Bool {
        !draft.isEmpty && !draft.attached.contains(where: \.isComing) && !imagesRefused
            && room?.updating == false
    }

    /// `/model`, `/effort` and `/fast` alone open the Agent's sheet, where their settings stand;
    /// else they would go as text.
    func opensMenu() -> Bool {
        let text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let opens = room?.commands.contains { $0.opensMenu && "/" + $0.name == text }
        guard opens == true, draft.attached.isEmpty, chat?.offer?.models.isEmpty == false
        else { return false }
        draft.text = ""
        completion = nil
        return true
    }

    /// Sends what is written, which leaves the field at once and comes back if it did not go.
    func send(steer: Bool = false) {
        // After an edited message the field has what was put aside, not meant for a second tap.
        guard !justSent else { return }
        if editing != nil { return sendEdited() }
        let message = Sending(parts: draft.parts, reply: reply)
        guard let room, !message.parts.isEmpty else { return }
        sentAt = .now
        sending.append(message)
        draft = ChatDraft()
        reply = nil
        completion = nil
        room.toEnd()
        Task {
            do {
                try await room.send(message, steer: steer)
                sending.removeAll { $0.id == message.id }
                keep()
            } catch {
                sending.removeAll { $0.id == message.id }
                giveBack(message.parts)
                reply = reply ?? message.reply
                alerts.report(error.words)
            }
        }
        Task {
            try? await Task.sleep(for: .milliseconds(400))
            guard let at = sending.firstIndex(where: { $0.id == message.id }) else { return }
            sending[at].late = true
        }
    }

    /// Ends the Turn. Its button takes the place of Send, so the second tap of a double tap on
    /// that lands on it.
    func interrupt() {
        if justSent { return }
        chat?.act { try $0.interrupt() }
    }

    private var justSent: Bool {
        sentAt.map { $0.duration(to: .now) < .milliseconds(500) } == true
    }

    /// Puts a message before what is written, or was before one was edited.
    private func giveBack(_ parts: [ChatPart]) {
        if let aside = editing?.aside {
            editing?.aside = aside.after(parts)
        } else {
            draft = draft.after(parts)
        }
    }

    /// A queued message goes back into the field, before what is there; one that was to take
    /// another's place is edited again.
    func takeBack(_ message: String, edits: String? = nil) {
        guard let room else { return }
        Task {
            do {
                let taken = try await room.takeBack(message)
                if let edits { return edit(edits, taken.parts) }
                giveBack(taken.parts)
                reply = reply ?? taken.reply
            } catch {
                // It was delivered first, and shows in the conversation.
                if case .MessageGone? = error as? MobileError { return }
                alerts.report(error.words)
            }
        }
    }

    /// What the CLI expects next (ADR 0119), while nothing is written or on its way.
    var suggestion: [ChatPart]? {
        guard draft.text.isEmpty, draft.attached.isEmpty, sending.isEmpty, !goesBack,
            let next = chat?.now?.suggestion, !next.isEmpty
        else { return nil }
        return next
    }

    /// Writes the suggestion, for the person to change or send.
    func takeSuggestion() {
        guard let suggestion else { return }
        draft = draft.after(suggestion)
    }

    // MARK: Editing

    /// Has the message in `row` written anew, from `parts`. What was being written is put
    /// aside, unless that was another edited message.
    func edit(_ row: String, _ parts: [ChatPart]) {
        editing = Edit(row: row, aside: editing?.aside ?? draft)
        lookAgain()
        write(ChatDraft().after(parts))
    }

    /// Goes on with what was being written before, as if nothing had been edited.
    func stopEditing() {
        guard let aside = editing?.aside else { return }
        write(aside)
        editing = nil
    }

    /// What came after the edited message may have changed.
    func lookAgain() {
        guard let edit = editing, let chat else { return }
        let stay = chat.chat.filesStay(row: edit.row)
        if stay != edit.filesStay { editing?.filesStay = stay }
    }

    /// Sends what is written in the edited message's place, where the conversation has it at
    /// once. `endOthers` once the person has seen what that ends.
    func sendEdited(endOthers: Bool = false) {
        let parts = draft.parts
        guard let chat, let row = editing?.row, !parts.isEmpty else { return }
        sentAt = .now
        replacing = true
        stopEditing()
        chat.toEnd()
        Task {
            defer { replacing = false }
            do {
                _ = try await chat.ask {
                    try $0.sendEdited(row: row, parts: parts, endOthers: endOthers)
                }
            } catch {
                let gone = if case .MessageGone? = error as? MobileError { true } else { false }
                // Another that is edited by now is not written over.
                guard !gone, editing == nil else {
                    giveBack(parts)
                    return alerts.report(error.words)
                }
                edit(row, parts)
                if case .OtherProcesses(let running)? = error as? MobileError {
                    editing?.others = running
                } else {
                    alerts.report(error.words)
                }
            }
        }
    }

    /// Has `next` in the field and nothing else.
    private func write(_ next: ChatDraft) {
        draft = next
        completion = nil
        selection = nil
        let kept = Set(next.attached + (editing?.aside.attached ?? []))
        uploads = uploads.filter { kept.contains(.coming($0.key)) }
    }

    // MARK: Attaching

    /// A photo, which may have to come from iCloud first. It goes up as a JPEG small enough
    /// for a phone's data (ADR 0115).
    func attach(photo name: String?, read: @escaping () async throws -> Data?) {
        attach(Upload(name: name ?? localized("Image"), source: .photo(name: name, read: read)))
    }

    /// A file of this phone; an image among them goes as a photo does.
    func attach(file: URL) {
        let name = file.lastPathComponent
        guard UTType(filenameExtension: file.pathExtension)?.conforms(to: .image) == true else {
            return attach(Upload(name: name, source: .file(file)))
        }
        attach(photo: name) {
            try await Task.detached {
                let opened = file.startAccessingSecurityScopedResource()
                defer { if opened { file.stopAccessingSecurityScopedResource() } }
                return try Data(contentsOf: file)
            }.value
        }
    }

    private func attach(_ upload: Upload) {
        let id = UUID()
        uploads[id] = upload
        draft.attached.append(.coming(id))
        bring(id)
    }

    func attachAgain(_ id: UUID) {
        uploads[id]?.tries = 0
        bring(id)
    }

    /// The phone has the Chat as it is now, so what the connection dropped goes again.
    func caughtUp() {
        for (id, upload) in uploads where upload.dropped { attachAgain(id) }
    }

    func drop(_ attached: ChatDraft.Attached) {
        if case .coming(let id) = attached { uploads[id] = nil }
        draft.attached.removeAll { $0 == attached }
    }

    private func bring(_ id: UUID) {
        guard let upload = uploads[id] else { return }
        uploads[id]?.tries += 1
        uploads[id]?.failed = nil
        uploads[id]?.dropped = false
        Task {
            do {
                let part = try await put(id, upload.source)
                settle(id, as: ChatDraft.Attached(part))
            } catch MobileError.Invalid(let why) {
                settle(id, as: nil)
                alerts.report(why)
            } catch MobileError.Connection(let why) {
                await dropped(id, why)
            } catch {
                failed(id, error.words)
            }
        }
    }

    /// Taken away meanwhile, it has no place.
    private func settle(_ id: UUID, as attached: ChatDraft.Attached?) {
        uploads[id] = nil
        draft.settle(id, as: attached)
        editing?.aside.settle(id, as: attached)
    }

    /// It goes again once the phone has caught up; at once where it has, but not for ever.
    private func dropped(_ id: UUID, _ why: String) async {
        guard let tries = uploads[id]?.tries else { return }
        uploads[id]?.dropped = true
        // The connection that dropped may be news to the Chat yet.
        try? await Task.sleep(for: .seconds(1))
        guard let upload = uploads[id], upload.dropped, upload.tries == tries,
            room?.updating == false
        else { return }
        if tries < 3 { bring(id) } else { failed(id, why) }
    }

    private func failed(_ id: UUID, _ why: String) {
        guard uploads[id] != nil else { return }
        uploads[id]?.failed = why
        alerts.report(why)
    }

    private func put(_ id: UUID, _ source: Upload.Source) async throws -> ChatPart {
        func room() throws -> Room {
            guard let room = self.room else { throw MobileError.Connection(message: "") }
            return room
        }
        switch source {
        case .photo(let name, let read):
            guard let data = try await read(),
                let (photo, image) = await Task.detached(operation: {
                    smallPhoto(data).map { photo -> (Data, UIImage?) in
                        let image = UIImage(data: photo)
                        return (
                            photo,
                            image?.preparingThumbnail(
                                of: fitting(image?.size ?? .zero, within: 700))
                        )
                    }
                }).value
            else {
                throw MobileError.Invalid(
                    message: localized(
                        "\(name ?? localized("Image")) is not an image that can be opened"))
            }
            uploads[id]?.image = image
            let part = try await room().move {
                try $0.uploadImage(image: photo, mime: "image/jpeg", name: name)
            }
            if case .image(let sent) = part, let image { self.room?.keep(image, as: sent.id) }
            return part
        case .file(let file):
            return try await room().move { source in
                let opened = file.startAccessingSecurityScopedResource()
                defer { if opened { file.stopAccessingSecurityScopedResource() } }
                return try source.uploadFile(path: file.path(percentEncoded: false))
            }
        case .text(let text):
            return try await room().move { source in
                let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
                try FileManager.default.createDirectory(
                    at: folder, withIntermediateDirectories: true)
                defer { try? FileManager.default.removeItem(at: folder) }
                let file = folder.appending(path: "pasted.txt")
                try Data(text.utf8).write(to: file)
                return try source.uploadFile(path: file.path(percentEncoded: false))
            }
        }
    }

    // MARK: What `/` and `@` list

    /// Follows the text and the cursor in it.
    func typed(from old: String) {
        if draft.text.utf8.count > old.utf8.count + 32 * 1024 {
            let kept = zip(old, draft.text).prefix { $0 == $1 }.count
            let tail = zip(old.dropFirst(kept).reversed(), draft.text.dropFirst(kept).reversed())
                .prefix { $0 == $1 }.count
            let pasted = String(draft.text.dropFirst(kept).dropLast(tail))
            if chatTextIsFile(text: pasted) {
                draft.text = old
                attach(Upload(name: "pasted.txt", source: .text(pasted)))
                return
            }
        }
        complete()
    }

    func complete() {
        guard let cursor, let next = ChatCompletion(draft.text, cursor: cursor),
            // One already chosen lists nothing.
            next.sign == "/" || !draft.named.contains(where: { $0.path == next.query })
        else {
            completion = nil
            search?.cancel()
            return
        }
        guard next != completion else { return }
        completion = next
        guard next.sign == "@" else { return }
        search?.cancel()
        search = Task {
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled else { return }
            let found = try? await room?.reach { try $0.searchFiles(query: next.query) }
            guard !Task.isCancelled, let found else { return }
            files = found
        }
    }

    /// Where the next letter goes; the end where the field does not say.
    private var cursor: String.Index? {
        guard let selection else { return draft.text.endIndex }
        guard case .selection(let range) = selection.indices, range.isEmpty,
            range.lowerBound <= draft.text.endIndex
        else { return nil }
        return range.lowerBound
    }

    /// The commands that fit what follows the `/`, those that begin with it first.
    func commands(_ query: String) -> [ChatCommand] {
        let all = room?.commands ?? []
        guard !query.isEmpty else { return all }
        let begins = { (command: ChatCommand) in
            command.name.range(of: query, options: [.caseInsensitive, .anchored]) != nil
        }
        let fits = all.filter { $0.name.range(of: query, options: .caseInsensitive) != nil }
        return fits.filter(begins) + fits.filter { !begins($0) }
    }

    /// Puts `/name` before what is written; the two that open a menu are no text.
    func choose(_ command: ChatCommand) {
        let rest =
            completion?.sign == "/"
            ? String(draft.text[(completion?.range.upperBound ?? draft.text.startIndex)...])
                .trimmingCharacters(in: .whitespaces) : draft.text
        draft.text = "/\(command.name) \(rest)"
        completion = nil
        let at = draft.text.index(draft.text.startIndex, offsetBy: command.name.count + 2)
        selection = TextSelection(insertionPoint: at)
    }

    /// Takes the `/…` away again, for a command that opens a menu.
    func clearCommand() {
        guard completion?.sign == "/", let range = completion?.range else { return }
        draft.text.removeSubrange(range)
        completion = nil
    }

    func choose(_ file: ChatFile) {
        name(
            file.path,
            named: draft.named.filter { $0.path != file.path }
                + [ChatDraft.Named(path: file.path, folder: file.folder)])
    }

    /// A Member is named by its text alone, as where it is typed.
    func choose(_ person: Person) { name(person.name, named: draft.named) }

    /// Puts `@name` where it is being typed.
    private func name(_ name: String, named: [ChatDraft.Named]) {
        guard let range = completion?.range, range.upperBound <= draft.text.endIndex else { return }
        let before = draft.text[..<range.lowerBound] + "@" + name + " "
        let after = draft.text[range.upperBound...].drop { $0 == " " }
        write(before, after, named: named)
    }

    /// Has the message begin with `@name`, in place of those it begins with.
    func address(_ person: Person, among people: [Person]) {
        // The longest first, since one name may begin another.
        let names = (people.map(\.name) + everyone).sorted { $0.count > $1.count }
        var rest = draft.text[...].drop(while: \.isWhitespace)
        while rest.first == "@" {
            let word = rest.dropFirst()
            guard
                let name = names.first(where: { name in
                    word.range(of: name, options: [.caseInsensitive, .anchored]).map {
                        word[$0.upperBound...].first?.isInName != true
                    } == true
                })
            else { break }
            rest = word.dropFirst(name.count).drop(while: \.isWhitespace)
        }
        write("@" + person.name + " ", rest, named: draft.named)
    }

    private func write(_ before: String, _ after: Substring, named: [ChatDraft.Named]) {
        draft = ChatDraft(text: before + after, named: named, attached: draft.attached)
        completion = nil
        selection = TextSelection(
            insertionPoint: draft.text.index(draft.text.startIndex, offsetBy: before.count))
    }
}

/// What names all Members at once, in every language.
nonisolated let everyone = ["all", "所有人", "全員"]

nonisolated extension Character {
    /// Goes on with a Member's name.
    fileprivate var isInName: Bool {
        isASCII && (isLetter || isNumber || self == "-" || self == "_")
    }
}

/// A photo as a JPEG whose longer side is at most 2000 px, turned as it was taken: not every
/// Agent takes HEIC, and one makes it that small itself (ADR 0115).
nonisolated func smallPhoto(_ data: Data) -> Data? {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
        let image = CGImageSourceCreateThumbnailAtIndex(
            source, 0,
            [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: 2000,
            ] as CFDictionary)
    else { return nil }
    let jpeg = NSMutableData()
    guard
        let out = CGImageDestinationCreateWithData(jpeg, UTType.jpeg.identifier as CFString, 1, nil)
    else { return nil }
    CGImageDestinationAddImage(
        out, image, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
    return CGImageDestinationFinalize(out) ? jpeg as Data : nil
}
