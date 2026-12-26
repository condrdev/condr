import CondrKit
import ImageIO
import Observation
import SwiftUI
import UniformTypeIdentifiers

/// The message being written in a Chat: its text, what goes with it, and what `/` and `@`
/// list.
@Observable
@MainActor
final class ChatWriter {
    /// Something on its way to the Device.
    struct Upload: Identifiable {
        let id = UUID()
        let name: String
        var image: UIImage?
    }

    var draft: ChatDraft {
        didSet {
            guard draft != oldValue else { return }
            drafts[room.ref] = draft
        }
    }
    var selection: TextSelection?
    private(set) var uploads: [Upload] = []
    /// What `@` found last, which stands until the next answer.
    private(set) var files: [ChatFile] = []
    private(set) var completion: ChatCompletion?

    @ObservationIgnored private let room: ChatRoom
    @ObservationIgnored private let drafts: ChatDrafts
    @ObservationIgnored private let alerts: Alerts
    @ObservationIgnored private var search: Task<Void, Never>?

    init(_ room: ChatRoom, drafts: ChatDrafts, alerts: Alerts) {
        self.room = room
        self.drafts = drafts
        self.alerts = alerts
        draft = drafts[room.ref]
    }

    var isEmpty: Bool { draft.isEmpty && uploads.isEmpty }

    // MARK: Sending

    /// Sends what is written, which leaves the field at once and comes back if it did not go.
    func send(steer: Bool = false) {
        let sent = draft
        let parts = sent.parts
        guard !parts.isEmpty else { return }
        draft = ChatDraft()
        completion = nil
        room.toEnd()
        Task {
            do { _ = try await room.ask { try $0.send(parts: parts, steer: steer) } } catch {
                draft = draft.after(parts)
                alerts.report(error.words)
            }
        }
    }

    /// A queued message goes back into the field, before what is there.
    func takeBack(_ message: String) {
        Task {
            do {
                draft = draft.after(try await room.ask { try $0.takeBack(message: message) })
            } catch {
                // It was delivered first, and shows in the conversation.
                if case .MessageGone? = error as? MobileError { return }
                alerts.report(error.words)
            }
        }
    }

    // MARK: Attaching

    /// A photo, as a JPEG small enough for a phone's data (ADR 0115).
    func attach(photo: Data, name: String?) {
        upload(Upload(name: name ?? localized("Image"), image: nil)) { chat, shown in
            guard let photo = smallPhoto(photo) else {
                throw MobileError.Invalid(
                    message: localized(
                        "\(name ?? localized("Image")) is not an image that can be opened"))
            }
            let image = UIImage(data: photo)
            let small = image?.preparingThumbnail(of: fitting(image?.size ?? .zero, within: 700))
            shown(small)
            return (try chat.uploadImage(image: photo, mime: "image/jpeg", name: name), small)
        }
    }

    /// A file of this phone; an image among them goes as a photo does.
    func attach(file: URL) {
        let kind = UTType(filenameExtension: file.pathExtension)
        if kind?.conforms(to: .image) == true, room.now?.takesImages == true {
            Task {
                let data = await Task.detached {
                    let opened = file.startAccessingSecurityScopedResource()
                    defer { if opened { file.stopAccessingSecurityScopedResource() } }
                    return try? Data(contentsOf: file)
                }.value
                attach(photo: data ?? Data(), name: file.lastPathComponent)
            }
            return
        }
        upload(Upload(name: file.lastPathComponent)) { chat, _ in
            let opened = file.startAccessingSecurityScopedResource()
            defer { if opened { file.stopAccessingSecurityScopedResource() } }
            return (try chat.uploadFile(path: file.path(percentEncoded: false)), nil)
        }
    }

    /// Text too long for a message goes as a file.
    private func attach(text: String) {
        upload(Upload(name: "pasted.txt")) { chat, _ in
            let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: folder) }
            let file = folder.appending(path: "pasted.txt")
            try Data(text.utf8).write(to: file)
            return (try chat.uploadFile(path: file.path(percentEncoded: false)), nil)
        }
    }

    private func upload(
        _ upload: Upload,
        _ work:
            @escaping @Sendable (Chat, @escaping @Sendable (UIImage?) -> Void) throws -> (
                ChatPart, UIImage?
            )
    ) {
        uploads.append(upload)
        let shown: @Sendable (UIImage?) -> Void = { image in
            Task { @MainActor in
                guard let at = self.uploads.firstIndex(where: { $0.id == upload.id }) else {
                    return
                }
                self.uploads[at].image = image
            }
        }
        Task {
            var tries = 0
            // Taken away, it is no longer among them.
            while uploads.contains(where: { $0.id == upload.id }) {
                do {
                    let (part, image) = try await room.ask { try work($0, shown) }
                    if case .image(let sent) = part, let image { room.keep(image, as: sent.id) }
                    guard uploads.contains(where: { $0.id == upload.id }) else { return }
                    if let attached = ChatDraft.Attached(part) { draft.attached.append(attached) }
                } catch {
                    // One the connection dropped, as in the background, goes up again.
                    tries += 1
                    if case .Connection? = error as? MobileError, tries < 3, await room.caughtUp() {
                        continue
                    }
                    alerts.report(error.words)
                }
                uploads.removeAll { $0.id == upload.id }
            }
        }
    }

    func drop(_ upload: Upload) { uploads.removeAll { $0.id == upload.id } }

    func drop(_ attached: ChatDraft.Attached) { draft.attached.removeAll { $0 == attached } }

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
                attach(text: pasted)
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
            let found = try? await room.ask { try $0.searchFiles(query: next.query) }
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
        let all = room.offer?.commands ?? []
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
        guard let range = completion?.range, range.upperBound <= draft.text.endIndex else { return }
        let before = draft.text[..<range.lowerBound] + "@" + file.path + " "
        let after = draft.text[range.upperBound...].drop { $0 == " " }
        let end = before.count
        draft = ChatDraft(
            text: before + after,
            named: draft.named.filter { $0.path != file.path }
                + [ChatDraft.Named(path: file.path, folder: file.folder)],
            attached: draft.attached)
        completion = nil
        selection = TextSelection(
            insertionPoint: draft.text.index(draft.text.startIndex, offsetBy: end))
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
