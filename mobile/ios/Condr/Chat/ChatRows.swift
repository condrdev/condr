import CondrKit
import QuickLook
import SwiftUI

/// A row of a Chat's pages that SwiftUI draws: none of them grows by the second (ADR 0115).
struct ChatLineView: View {
    let id: String
    let line: ChatLine
    let agent: String
    let room: ChatRoom?
    var open: (ChatPageSheet) -> Void = { _ in }
    var fork: (String) -> Void = { _ in }

    var body: some View {
        Group {
            switch line {
            case .row(let content): row(content)
            case .foot(let answer, let at): foot(answer, at)
            case .earlier(let earlier): self.earlier(earlier)
            case .notLoaded(let reason):
                Notice(
                    title: localized("Earlier content could not be loaded"), detail: reason,
                    tint: .orange, action: "Retry"
                ) { room?.loadEarlier(again: true) }
            case .note(let text): Aside(text: text)
            case .step(let step): StepRow(step: step)
            case .todo(let todo): TodoRow(todo: todo)
            case .images(let images):
                if let room { Pictures(images: images, room: room, side: 160) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, ChatStyle.margin)
        .inAppLanguage()
    }

    @ViewBuilder
    private func row(_ content: ChatRowContent) -> some View {
        switch content {
        case .message(let message, let parts, let sender, _, _, let unconfirmed, let sending, _):
            MessageRow(
                parts: parts, sender: sender, unconfirmed: unconfirmed, sending: sending,
                room: room,
                again: message.map { id in { room?.sendAgain(id) } }, all: { open(.text(id)) })
        case .answer: EmptyView()
        case .steps(let turn, let count, let startedAt, let endedAt):
            Button {
                open(.steps(turn))
            } label: {
                HStack(spacing: 5) {
                    stepsTitle(count: count, took: duration(startedAt, endedAt))
                    Image(systemName: "chevron.right").imageScale(.small)
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .frame(minHeight: 44)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("steps")
        case .files(let turn, let files, let added, let deleted):
            FilesCard(files: files, added: added, deleted: deleted) {
                open(.files(turn, files))
            } each: {
                open(.file(turn, $0))
            }
        case .outcome(let outcome, let detail, let cutByRestart, let goesOn):
            self.outcome(outcome, detail, cutByRestart, goesOn)
        case .marker(let kind, let text, let by):
            Divided(text: marker(kind, text, by?.title))
        case .unsupported(let summary):
            Notice(
                title: localized(
                    "\(agent) asked for something that needs a newer Condr. It was answered “not supported”"
                ), detail: summary, tint: .orange)
        case .unknown(let summary):
            Notice(
                title: localized("Content this version does not know"), detail: summary,
                tint: .orange)
        }
    }

    // MARK: Its parts

    private func foot(_ answer: String, _ at: UInt64?) -> some View {
        HStack(spacing: 0) {
            CopyButton { room?.chat.text(row: answer) }
                .buttonStyle(FootStyle())
            Menu {
                Button("Copy", systemImage: "doc.on.doc") { room?.copy(answer) }
                Button("Select Text", systemImage: "text.cursor") { open(.text(answer)) }
                if room?.forks.contains(answer) == true {
                    Button("Fork from Here", systemImage: "arrow.triangle.branch") { fork(answer) }
                }
            } label: {
                Image(systemName: "ellipsis").modifier(FootMark())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("More")
            if let at { Text(moment(at)).font(.caption) }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
    }

    @ViewBuilder
    private func earlier(_ earlier: ChatEarlier) -> some View {
        switch earlier {
        case .nothing: EmptyView()
        case .more, .loading:
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: 28)
                .accessibilityLabel("Loading earlier content")
        case .dropped: Divided(text: localized("Older content is not loaded"))
        case .unreadable(let reason):
            Notice(
                title: localized("Earlier content could not be read"), detail: reason, tint: .orange
            )
        }
    }

    /// `name` is who did it, where that was not the user in an app.
    private func marker(_ kind: ChatMarker, _ text: String, _ name: String?) -> String {
        switch kind {
        case .compacted: return localized("Conversation compacted")
        case .interrupted:
            return name.map { localized("Interrupted by \($0)") } ?? localized("Interrupted")
        case .failed: return text.nonEmpty ?? localized(.chatFailed)
        case .modelChanged:
            return name.map { localized("Model changed to \(text) by \($0)") }
                ?? localized("Model changed to \(text)")
        case .modeChanged:
            let mode = room?.offer?.modes.label(text) ?? text
            return name.map { localized("Mode changed to \(mode) by \($0)") }
                ?? localized("Mode changed to \(mode)")
        case .effortChanged:
            let effort = room?.offer?.models.flatMap(\.efforts).label(text) ?? text
            return name.map { localized("Effort changed to \(effort) by \($0)") }
                ?? localized("Effort changed to \(effort)")
        case .folderTrusted:
            return name.map { localized("Folder trusted by \($0)") } ?? localized("Folder trusted")
        case .processLost: return localized("\(agent) exited")
        case .notice: return text
        }
    }

    @ViewBuilder
    private func outcome(
        _ outcome: TurnOutcome, _ detail: String?, _ cutByRestart: Bool, _ goesOn: Bool
    ) -> some View {
        switch outcome {
        case .interrupted: Divided(text: localized("Interrupted"))
        case .failed:
            Notice(
                title: localized("This turn failed"), detail: detail, tint: .red,
                action: goesOn ? "Retry" : nil
            ) { room?.goOn() }
        case .lost:
            Notice(
                title: localized("This turn was cut off"),
                detail: cutByRestart ? localized("The Condr Server restarted") : detail, tint: .red,
                action: goesOn ? "Continue" : nil
            ) { room?.goOn() }
        case .unknown:
            Notice(
                title: localized("This turn ended without a known result"), detail: detail,
                tint: .red)
        }
    }
}

/// A button under an answer: its mark where the text begins, and room for a finger.
private struct FootMark: ViewModifier {
    func body(content: Content) -> some View {
        content.frame(width: 44, height: 44, alignment: .leading).contentShape(.rect)
    }
}

private struct FootStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.modifier(FootMark()).opacity(configuration.isPressed ? 0.5 : 1)
    }
}

extension View {
    /// Takes taps as far around it as a finger needs, in no more room than it shows in.
    func reaches(_ far: CGFloat = 12) -> some View {
        contentShape(Rectangle().inset(by: -far))
    }
}

/// "3m 12s · 7 steps", or as much of it as there is.
func stepsTitle(count: UInt32, took: String?) -> Text {
    switch (took, count) {
    case (let took?, 0): Text(verbatim: took)
    case (let took?, _): Text("\(took) · ^[\(Int(count)) step](inflect: true)")
    case (nil, 0): Text("To-dos")
    case (nil, _): Text("^[\(Int(count)) step](inflect: true)")
    }
}

extension [ChatChoice] {
    fileprivate func label(_ id: String) -> String? { first { $0.id == id }?.label }
}

extension ChatRoom {
    func goOn() { act { try $0.goOn() } }

    func sendAgain(_ message: String) { act { _ = try $0.sendAgain(message: message) } }

    func copy(_ row: String) {
        guard let text = chat.text(row: row) else { return }
        UIPasteboard.general.string = text
    }
}

// MARK: - Messages

/// What someone sent: at the right, on a tint.
private struct MessageRow: View {
    let parts: [ChatPart]
    let sender: ChatSender?
    let unconfirmed: Bool
    /// It is on its way.
    let sending: Bool
    let room: ChatRoom?
    let again: (() -> Void)?
    let all: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 6) {
            if let sender {
                Text(sender.title).font(.caption.weight(.medium)).foregroundStyle(.secondary)
                    .padding(.trailing, 4)
            }
            if !parts.images.isEmpty, let room {
                Pictures(images: parts.images, room: room, side: 84, trailing: true)
            }
            ForEach(parts.files, id: \.self) { path in
                Label(fileName(path), systemImage: "doc")
                    .font(.subheadline)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(Color.bubble, in: .rect(cornerRadius: 14, style: .continuous))
            }
            let text = parts.text.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    let shown = beginning(of: text)
                    Text(verbatim: shown ?? text)
                    if shown != nil {
                        Button(action: all) { Text("Show All").reaches() }
                            .font(.subheadline.weight(.medium))
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 9)
                .background(Color.bubble, in: .rect(cornerRadius: 20, style: .continuous))
            }
            if unconfirmed {
                HStack(spacing: 6) {
                    Text("Unconfirmed").foregroundStyle(.secondary)
                    if let again {
                        Button(action: again) { Text("Send again").reaches() }
                            .fontWeight(.semibold)
                    }
                }
                .font(.footnote)
                .padding(.trailing, 4)
            }
        }
        .foregroundStyle(sending ? .secondary : .primary)
        .overlay(alignment: .bottomLeading) {
            if sending {
                // Beside it, in the room every message leaves there.
                ProgressView().controlSize(.mini).frame(width: 22, height: 38).offset(x: -26)
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, 48)
    }
}

extension Color {
    /// Behind what the person wrote.
    static let bubble = Color(.systemGray5)
    /// Behind a card on a Chat's page.
    static let card = Color(.secondarySystemGroupedBackground)
}

/// Images of a message or a step, each of which opens.
struct Pictures: View {
    let images: [ChatImage]
    let room: ChatRoom
    let side: CGFloat
    var trailing = false
    @State private var shown: URL?

    var body: some View {
        // As many beside one another as the narrowest phone has room for.
        let most = side > 100 ? 2 : 3
        VStack(alignment: trailing ? .trailing : .leading, spacing: 6) {
            ForEach(Array(stride(from: 0, to: images.count, by: most)), id: \.self) { start in
                HStack(spacing: 6) {
                    ForEach(images[start..<min(start + most, images.count)], id: \.id) { image in
                        Button {
                            Task { shown = await room.file(of: image) }
                        } label: {
                            Picture(image: image, room: room, side: side)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(image.name ?? localized("Image"))
                    }
                }
            }
        }
        .quickLookPreview($shown)
        .onChange(of: shown) { was, _ in
            if let was { try? FileManager.default.removeItem(at: was.deletingLastPathComponent()) }
        }
    }
}

/// One of them, its place kept while it comes.
struct Picture: View {
    let image: ChatImage
    let room: ChatRoom
    let side: CGFloat
    @State private var failed = false

    var body: some View {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
            .fill(Color.bubble)
            .frame(width: side, height: side)
            .overlay {
                if let shown = room.images[image.id] {
                    Image(uiImage: shown).resizable().scaledToFill()
                } else if failed {
                    Image(systemName: "photo.badge.exclamationmark").foregroundStyle(.secondary)
                } else {
                    ProgressView()
                }
            }
            .clipShape(.rect(cornerRadius: 14, style: .continuous))
            // Again once the phone has caught up: it may have been offline.
            .task(id: room.updating) {
                failed = false
                failed = await room.image(image) == nil
            }
    }
}

// MARK: - Cards and lines

/// The files a Turn changed.
struct FilesCard: View {
    static let most = 4
    let files: [ChangedFile]
    let added: UInt32
    let deleted: UInt32
    let all: () -> Void
    let each: (ChangedFile) -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "plus.forwardslash.minus").foregroundStyle(.secondary)
                    .imageScale(.small)
                Text("^[\(files.count) file](inflect: true) changed")
                Spacer(minLength: 8)
                Stat(added: added, deleted: deleted)
            }
            .font(.subheadline.weight(.medium))
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            // One left over takes no more room than saying so.
            let shown = files.count > Self.most + 1 ? Self.most : files.count
            ForEach(files.prefix(shown), id: \.path) { file in
                Divider().padding(.leading, 14)
                Button {
                    each(file)
                } label: {
                    FileRow(file: file)
                }
                .accessibilityIdentifier("changedFile")
            }
            if files.count > shown {
                Divider().padding(.leading, 14)
                Button(action: all) {
                    HStack {
                        Text("And \(files.count - shown) more")
                        Spacer()
                        Image(systemName: "chevron.right").imageScale(.small)
                    }
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .contentShape(.rect)
                }
            }
        }
        .buttonStyle(.plain)
        .background(Color.card, in: .rect(cornerRadius: 16, style: .continuous))
    }
}

struct FileRow: View {
    let file: ChangedFile

    var body: some View {
        HStack(spacing: 8) {
            Text(fileName(file.path))
                .font(.system(.footnote, design: .monospaced))
                .strikethrough(file.change == .deleted)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Stat(added: file.added, deleted: file.deleted).font(.footnote)
            Image(systemName: "chevron.right").imageScale(.small).font(.footnote)
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(file.path), \(Int(file.added)) added, \(Int(file.deleted)) deleted")
    }
}

/// "+5 −3".
struct Stat: View {
    let added: UInt32
    let deleted: UInt32

    var body: some View {
        HStack(spacing: 5) {
            if added > 0 { Text(verbatim: "+\(added)").foregroundStyle(.green) }
            if deleted > 0 { Text(verbatim: "−\(deleted)").foregroundStyle(.red) }
        }
        .monospacedDigit()
    }
}

/// Something that went wrong or is not known, with what can be done about it.
struct Notice: View {
    let title: String
    var detail: String?
    let tint: Color
    var action: LocalizedStringKey?
    /// Leads back where the Pane came from.
    var back: (LocalizedStringKey, () -> Void)?
    var perform: () -> Void = {}

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: "exclamationmark.circle").foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: title).font(.subheadline.weight(.medium))
                if let detail = detail?.nonEmpty {
                    Text(verbatim: detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(6)
                }
                if let (title, go) = back {
                    Button(action: go) { Text(title).reaches() }
                        .font(.subheadline.weight(.semibold))
                        .padding(.top, 6)
                }
            }
            Spacer(minLength: 0)
            if let action {
                Button(action: perform) { Text(action).reaches() }
                    .font(.subheadline.weight(.semibold))
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(Color.card, in: .rect(cornerRadius: 16, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(tint.opacity(0.5), lineWidth: 1)
        }
    }
}

/// A line of its own between two rules.
private struct Divided: View {
    let text: String

    var body: some View {
        HStack(spacing: 10) {
            VStack { Divider() }
            Text(verbatim: text).font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .layoutPriority(1)
            VStack { Divider() }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct Aside: View {
    let text: String

    var body: some View {
        Text(verbatim: text).font(.footnote).foregroundStyle(.secondary)
    }
}

/// Copies, and says so in place.
struct CopyButton: View {
    let text: () -> String?
    @State private var copied = false

    init(text: @escaping () -> String?) { self.text = text }

    var body: some View {
        Button {
            UIPasteboard.general.string = text()
            copied = true
        } label: {
            Image(systemName: copied ? "checkmark" : "doc.on.doc")
                .contentTransition(.symbolEffect(.replace))
        }
        .accessibilityLabel("Copy")
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

// MARK: - Steps

/// One thing the Agent did, on one line.
struct StepRow: View {
    let step: ChatStep

    var body: some View {
        HStack(spacing: 10) {
            Group {
                if step.status == .running, step.answer == nil {
                    ProgressView().controlSize(.mini)
                } else {
                    Image(systemName: step.symbol)
                        .foregroundStyle(step.status == .failed ? .red : .secondary)
                }
            }
            .frame(width: 20)
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(verbatim: step.verb).foregroundStyle(.secondary).layoutPriority(1)
                Text(verbatim: target)
                    .font(step.targetsCode ? .system(.footnote, design: .monospaced) : .subheadline)
                    .truncationMode(step.kind == .read || step.kind == .edit ? .middle : .tail)
            }
            .lineLimit(1)
            Spacer(minLength: 6)
            HStack(spacing: 7) {
                Stat(added: step.added, deleted: step.deleted)
                if let code = step.exitCode, code != 0 {
                    Text("exit \(Int(code))").foregroundStyle(.red)
                } else if step.status == .failed {
                    Text(.chatFailed).foregroundStyle(.red)
                }
                if let took = step.took { Text(verbatim: took).foregroundStyle(.secondary) }
            }
            .font(.footnote)
            .monospacedDigit()
        }
        .font(.subheadline)
        .frame(minHeight: 30)
        .accessibilityElement(children: .combine)
    }

    private var target: String {
        step.kind == .read || step.kind == .edit ? fileName(step.target) : step.target
    }
}

struct TodoRow: View {
    let todo: ChatTodo

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(
                    todo.status == .running ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary)
                )
                .frame(width: 20)
            Text(verbatim: todo.text)
                .strikethrough(todo.status == .completed)
                .foregroundStyle(todo.status == .completed ? .secondary : .primary)
        }
        .font(.subheadline)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(todo.text)
        .accessibilityValue(status)
    }

    private var status: LocalizedStringKey {
        switch todo.status {
        case .pending: "Pending"
        case .running: "In progress"
        case .completed: "Done"
        }
    }

    private var symbol: String {
        switch todo.status {
        case .pending: "circle"
        case .running: "circle.dotted.circle"
        case .completed: "checkmark.circle.fill"
        }
    }
}
