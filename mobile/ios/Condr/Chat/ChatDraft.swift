import CondrKit
import Foundation

/// A message being written, as the phone keeps it until it is sent (ADR 0115).
nonisolated struct ChatDraft: Codable, Equatable, Sendable {
    /// A file or folder of the Workspace that an `@` in the text names.
    struct Named: Codable, Hashable, Sendable {
        let path: String
        let folder: Bool
    }

    /// What goes with the text.
    enum Attached: Codable, Hashable, Sendable {
        case image(id: String, mime: String, name: String?, bytes: UInt64)
        case file(path: String)
        /// The place of one that is not on the Device yet, by its upload.
        case coming(UUID)

        init?(_ part: ChatPart) {
            switch part {
            case .image(let image):
                self = .image(id: image.id, mime: image.mime, name: image.name, bytes: image.bytes)
            case .file(let path): self = .file(path: path)
            case .text, .reference, .mention: return nil
            }
        }

        /// None until it is on the Device.
        var part: ChatPart? {
            switch self {
            case .image(let id, let mime, let name, let bytes):
                .image(image: ChatImage(id: id, mime: mime, name: name, bytes: bytes))
            case .file(let path): .file(path: path)
            case .coming: nil
            }
        }

        var isComing: Bool { part == nil }
        var isImage: Bool { if case .image = self { true } else { false } }
    }

    var text = ""
    var named: [Named] = []
    var attached: [Attached] = []

    var isEmpty: Bool {
        attached.isEmpty && text.allSatisfy(\.isWhitespace)
    }

    /// The message: images and files, then the text, cut where a name `@` gave stands in it.
    var parts: [ChatPart] {
        attached.compactMap(\.part) + textParts
    }

    private var textParts: [ChatPart] {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        // The longest first, since one path may begin another.
        let names = named.sorted { $0.path.count > $1.path.count }
        var parts: [ChatPart] = []
        var from = text.startIndex
        var at = from
        while let sign = text[at...].firstIndex(of: "@") {
            at = text.index(after: sign)
            guard
                let name = names.first(where: {
                    text[at...].hasPrefix($0.path) && ends(text[at...].dropFirst($0.path.count))
                })
            else { continue }
            if from < sign { parts.append(.text(text: String(text[from..<sign]))) }
            parts.append(.reference(path: name.path, folder: name.folder))
            at = text.index(at, offsetBy: name.path.count)
            from = at
        }
        if from < text.endIndex { parts.append(.text(text: String(text[from...]))) }
        return parts
    }

    /// Whether a path stops before `rest`: `@src/app` is not in `@src/apple`, nor in
    /// `@src/app.rs`, but is in `@src/app.` at the end of a sentence.
    private func ends(_ rest: Substring) -> Bool {
        guard let next = rest.first else { return true }
        if next == "." { return rest.dropFirst().first.map(\.isInPath) != true }
        return !next.isInPath
    }

    /// Puts what came of an upload in its place, or takes that away.
    mutating func settle(_ upload: UUID, as part: Attached?) {
        guard let at = attached.firstIndex(of: .coming(upload)) else { return }
        attached.replaceSubrange(at...at, with: [part].compactMap(\.self))
    }

    /// `parts` given back, before what was written meanwhile.
    func after(_ parts: [ChatPart]) -> ChatDraft {
        var draft = ChatDraft()
        for part in parts {
            switch part {
            case .text(let text), .mention(let text): draft.text += text
            case .reference(let path, let folder):
                draft.text += "@" + path
                draft.named.append(Named(path: path, folder: folder))
            case .file, .image: draft.attached += [Attached(part)].compactMap(\.self)
            }
        }
        draft.text = [draft.text, text].filter { !$0.isEmpty }.joined(separator: "\n")
        draft.named += named
        draft.attached += attached
        return draft
    }
}

nonisolated extension Character {
    fileprivate var isInPath: Bool {
        isASCII && (isLetter || isNumber || self == "_" || self == "-" || self == "/")
    }
}

/// The `/` or `@` before the cursor, with what follows it, as what is to be listed.
nonisolated struct ChatCompletion: Equatable {
    let sign: Character
    let range: Range<String.Index>
    let query: String

    /// A `/` that begins the text, or an `@` that begins a word. Chinese and Japanese put no
    /// space before it; an address has a Latin name there.
    init?(_ text: String, cursor: String.Index) {
        let before = text[..<cursor]
        if before.first == "/", !before.contains(where: \.isWhitespace) {
            (sign, range, query) = ("/", before.startIndex..<cursor, String(before.dropFirst()))
            return
        }
        guard let at = before.lastIndex(of: "@") else { return nil }
        if let last = before[..<at].last, last != "/", last.isInPath || ".+@".contains(last) {
            return nil
        }
        let query = before[before.index(after: at)...]
        guard !query.contains(where: \.isWhitespace) else { return nil }
        (self.sign, range, self.query) = ("@", at..<cursor, String(query))
    }
}

/// The drafts this phone keeps, one for each Chat.
nonisolated struct ChatDrafts {
    private static let key = "chat.drafts"
    let defaults: UserDefaults

    private var all: [String: ChatDraft] {
        defaults.data(forKey: Self.key)
            .flatMap { try? JSONDecoder().decode([String: ChatDraft].self, from: $0) } ?? [:]
    }

    private func name(_ ref: PaneRef) -> String { "\(ref.address)#\(ref.pane)" }

    subscript(ref: PaneRef) -> ChatDraft {
        get { all[name(ref)] ?? ChatDraft() }
        nonmutating set {
            var all = all
            all[name(ref)] = newValue.isEmpty ? nil : newValue
            store(all)
        }
    }

    /// Forgets all of the Device's but these.
    func keep(_ panes: some Sequence<UInt64>, of address: String) {
        let kept = Set(panes.map { name(PaneRef(address: address, pane: $0)) })
        let all = all
        let left = all.filter { kept.contains($0.key) || !$0.key.hasPrefix(address + "#") }
        if left.count < all.count { store(left) }
    }

    private func store(_ all: [String: ChatDraft]) {
        defaults.set(try? JSONEncoder().encode(all), forKey: Self.key)
    }
}
