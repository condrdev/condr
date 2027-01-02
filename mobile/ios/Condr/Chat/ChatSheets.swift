import CondrKit
import SwiftUI

/// What opens over a Chat, which stays where it is.
enum ChatPageSheet: Hashable, Identifiable {
    /// The steps of a row.
    case steps(String)
    case step(String)
    /// The to-dos, and the subagents and background tasks at work.
    case now
    case files(String, [ChangedFile])
    case file(String, ChangedFile)
    /// A row's whole text, to select in.
    case text(String)
    case agent

    var id: Self { self }
}

/// A step or a file, opened from a list of them.
private enum ChatRoute: Hashable {
    case step(String)
    case file(String, ChangedFile)
}

/// A sheet over a conversation: about half the screen or all of it, with the way back.
struct OpensOver<Content: View>: View {
    var half = PresentationDetent.medium
    @ViewBuilder let content: Content
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            content
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Close", systemImage: "xmark") { dismiss() }
                    }
                }
        }
        .saysErrors()
        .presentationDetents([half, .large])
        .presentationDragIndicator(.visible)
        .inAppLanguage()
    }
}

struct ChatSheetView: View {
    let sheet: ChatPageSheet
    let room: ChatRoom
    let agent: String

    var body: some View {
        OpensOver {
            root
                .navigationDestination(for: ChatRoute.self) { route in
                    switch route {
                    case .step(let id): StepPage(id: id, room: room, agent: agent)
                    case .file(let turn, let file): FilePage(turn: turn, file: file, room: room)
                    }
                }
        }
    }

    @ViewBuilder
    private var root: some View {
        switch sheet {
        case .steps(let row): StepsPage(row: row, room: room)
        case .step(let id): StepPage(id: id, room: room, agent: agent)
        case .now: NowPage(room: room)
        case .files(let turn, let files):
            List(files, id: \.path) { file in
                NavigationLink(value: ChatRoute.file(turn, file)) {
                    HStack {
                        Text(verbatim: file.path)
                            .font(.system(.footnote, design: .monospaced))
                            .strikethrough(file.change == .deleted)
                        Spacer(minLength: 8)
                        Stat(added: file.added, deleted: file.deleted).font(.footnote)
                    }
                }
            }
            .navigationTitle(Text("^[\(files.count) file](inflect: true) changed"))
            .navigationBarTitleDisplayMode(.inline)
        case .file(let turn, let file): FilePage(turn: turn, file: file, room: room)
        case .text(let row):
            SelectPage { (try? await room.ask { $0.text(row: row) ?? "" }) ?? "" }
        case .agent: EmptyView()
        }
    }
}

// MARK: - Steps

/// The steps of a row, the one under way among them.
private struct StepsPage: View {
    let row: String
    let room: ChatRoom
    @State private var steps: [ChatStep] = []

    var body: some View {
        List(steps, id: \.id) { step in
            NavigationLink(value: ChatRoute.step(step.id)) { StepRow(step: step) }
                .accessibilityIdentifier("step")
        }
        .environment(\.defaultMinListRowHeight, 40)
        .navigationTitle("Steps")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: room.steps) {
            steps = (try? await room.ask { [row] in $0.steps(row: row) }) ?? steps
        }
    }
}

/// How far the to-do list is, and the subagents and background tasks at work (ADR 0121).
private struct NowPage: View {
    let room: ChatRoom

    var body: some View {
        List {
            if let todo = room.now?.todo, !todo.isEmpty {
                Section("To-dos") {
                    ForEach(Array(todo.enumerated()), id: \.offset) { TodoRow(todo: $1) }
                }
            }
            if let subagents = room.now?.subagents, !subagents.isEmpty {
                Section("Subagents") { running(subagents) }
            }
            if let background = room.now?.background, !background.isEmpty {
                Section("Background tasks") { running(background) }
            }
        }
        .environment(\.defaultMinListRowHeight, 40)
        .navigationBarTitleDisplayMode(.inline)
    }

    /// Each opens its step, and has a button of its own that stops that one.
    private func running(_ steps: [ChatRunningStep]) -> some View {
        ForEach(steps, id: \.step) { running in
            NavigationLink(value: ChatRoute.step(running.step)) {
                HStack {
                    Text(verbatim: running.title).font(.subheadline).lineLimit(1)
                    Spacer(minLength: 8)
                    if room.now?.stopsSteps == true {
                        Button {
                            room.act { try $0.stopStep(step: running.step) }
                        } label: {
                            Image(systemName: "stop.fill").frame(width: 44, height: 44)
                                .contentShape(.rect)
                        }
                        .buttonStyle(.borderless)
                        .tint(.primary)
                        .disabled(running.stopping)
                        .accessibilityLabel("Stop")
                        .accessibilityIdentifier("stopStep")
                    }
                }
            }
            .listRowInsets(.vertical, 0)
        }
    }
}

/// What a step was given and what came of it.
private struct StepPage: View {
    let id: String
    let room: ChatRoom
    let agent: String
    @State private var content: ChatStepContent?
    @AppStorage("chat.wrap") private var wraps = true

    var body: some View {
        LaidOut(parts: content.map(parts) ?? [], wraps: wraps, agent: agent, room: room)
            .background(Color(.systemGroupedBackground))
            .overlay { if content == nil { ProgressView() } }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if content?.diffs.isEmpty == false { WrapToggle(wraps: $wraps) }
                if let copies = content.flatMap(copies) {
                    ToolbarItem(placement: .topBarTrailing) { CopyButton { copies } }
                }
            }
            // Every change to a step may be one to this.
            .task(id: room.steps) {
                content = try? await room.ask { [id] in $0.step(id: id) }
            }
    }

    private var title: String {
        guard let step = content?.step else { return "" }
        return [step.verb, step.took].compactMap(\.self).joined(separator: " · ")
    }

    private func copies(_ content: ChatStepContent) -> String? {
        content.output.nonEmpty ?? content.input.nonEmpty
    }

    private func parts(_ content: ChatStepContent) -> [ChatPiece] {
        var parts: [ChatPiece] = []
        let step = content.step
        switch step.kind {
        case .thought, .answer, .plan, .todo: break
        case .edit where !content.diffs.isEmpty: break
        default:
            if let given = content.input.nonEmpty ?? step.title.nonEmpty {
                parts.append(.code(given, wraps: false))
            }
        }
        if let answer = step.answer {
            parts.append(.line(.note(answer.title(of: step.kind))))
            if let said = answer.text.nonEmpty { parts.append(.text(said)) }
        }
        if let request = content.request { parts += request.parts }
        if !content.blocks.isEmpty { parts.append(.blocks(content.blocks)) }
        parts += content.diffs.map { .diff($0, titled: true) }
        parts += content.todo.map { .line(.todo($0)) }
        if let output = content.output.nonEmpty {
            parts.append(.output(output))
        }
        if !content.images.isEmpty { parts.append(.line(.images(content.images))) }
        parts += content.steps.map { .line(.step($0)) }
        if let cut = content.cut {
            parts.append(.line(.note(step.kind == .run ? onlyTheEnd(cut) : restNotShown(cut))))
        }
        return parts
    }
}

extension ChatRequest {
    /// What it asks about, as a page or a card shows it.
    var parts: [ChatPiece] {
        switch content {
        case .permission(_, _, let title, let reason, let input, let diffs, _):
            var parts: [ChatPiece] = diffs.map { .diff($0, titled: true) }
            let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
            let what =
                input.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty ?? title
            // Whoever allows it has seen all of it.
            if diffs.isEmpty, !what.isEmpty { parts.append(.code(what, wraps: true)) }
            // A command's own description; an edit's path is over its diff.
            if diffs.isEmpty, title != what, !title.isEmpty { parts.append(.line(.note(title))) }
            if let reason, reason != title, !reason.isEmpty { parts.append(.line(.note(reason))) }
            return parts
        case .plan(let blocks, _): return [.blocks(blocks)]
        case .question(_, let questions): return questions.map { .text($0.text) }
        case .unknown(let summary): return [.text(summary)]
        }
    }
}

// MARK: - Files

/// Each change a Turn made to a file.
private struct FilePage: View {
    let turn: String
    let file: ChangedFile
    let room: ChatRoom
    @State private var diffs: [ChatDiff]?
    @AppStorage("chat.wrap") private var wraps = true

    var body: some View {
        LaidOut(
            parts: (diffs ?? []).map { .diff($0, titled: false) }, wraps: wraps, agent: "",
            room: room
        )
        .background(Color(.systemGroupedBackground))
        .overlay { if diffs == nil { ProgressView() } }
        .navigationTitle(fileName(file.path))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { WrapToggle(wraps: $wraps) }
        .task {
            diffs =
                (try? await room.ask { [turn, file] in
                    $0.changedFile(turn: turn, path: file.path)
                }) ?? []
        }
    }
}

private struct WrapToggle: ToolbarContent {
    @Binding var wraps: Bool

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Toggle("Wrap Lines", systemImage: "text.word.spacing", isOn: $wraps)
        }
    }
}

// MARK: - Text to select in

struct SelectPage: View {
    let read: () async -> String
    @State private var text = ""

    var body: some View {
        SelectableText(text: text)
            .ignoresSafeArea(edges: .bottom)
            .navigationTitle("Select Text")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { CopyButton { text } }
            }
            .task { text = await read() }
    }
}

private struct SelectableText: UIViewRepresentable {
    let text: String

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: 12, left: 12, bottom: 32, right: 12)
        view.accessibilityIdentifier = "selectText"
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        if view.text != text { view.text = text }
    }
}

// MARK: - Pages of parts

/// A part of a page beside the conversation, laid out as the conversation is.
nonisolated enum ChatPiece: Hashable, Sendable {
    case blocks([ChatBlock])
    case text(String)
    /// A command or its arguments; its long lines wrap or scroll sideways.
    case code(String, wraps: Bool)
    /// What a program wrote, which may colour it.
    case output(String)
    case diff(ChatDiff, titled: Bool)
    case line(ChatLine)
}

/// Lays such parts out, keeping what stays the same from one time to the next.
actor PieceSetter {
    private var style: ChatStyle?
    private var laid: [(part: ChatPiece, items: [ChatItem], text: LaidText)] = []

    func lay(_ parts: [ChatPiece], _ style: ChatStyle, wraps: Bool) -> [ChatItem] {
        let type = ChatType(style: style)
        if self.style != style { laid = [] }
        self.style = style
        let was = laid
        laid = parts.enumerated().map { index, part in
            let row = "part\(index)"
            let gap: CGFloat = index == 0 ? 4 : 12
            let old = index < was.count ? was[index] : nil
            if let old, old.part == part, wraps == self.wraps { return old }
            switch part {
            case .blocks(let blocks):
                let text = type.lay(blocks, row: row, was: old?.text ?? LaidText())
                var items = text.items
                if !items.isEmpty { items[0].gap = gap }
                return (part, items, text)
            case .text(let text): return (part, type.text(text, row: row, gap: gap), LaidText())
            case .code(let text, let wrap):
                let items = type.code(text, wrap: wrap, row: row, gap: gap, was: old?.items ?? [])
                return (part, items, LaidText())
            case .output(let text):
                let items = type.code(
                    withoutEscapes(text), wrap: false, row: row, gap: gap, was: old?.items ?? [])
                return (part, items, LaidText())
            case .diff(let diff, let titled):
                return (
                    part, type.diff(diff, wrap: wraps, titled: titled, row: row, gap: gap),
                    LaidText()
                )
            case .line(let line):
                let close = { if case .step = line { true } else { false } }()
                return (
                    part, [ChatItem(ChatItem.ID(row: row), gap: close ? 4 : gap, line)], LaidText()
                )
            }
        }
        self.wraps = wraps
        return laid.flatMap(\.items)
    }

    private var wraps = true
}

/// A page of parts that scrolls on its own.
struct LaidOut: View {
    let parts: [ChatPiece]
    var wraps = true
    let agent: String
    let room: ChatRoom?
    /// How tall all of it is, for a card that is no taller than it must be.
    var tall: (CGFloat) -> Void = { _ in }
    @State private var items: [ChatItem] = []
    @State private var setter = PieceSetter()
    @State private var opened: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    private struct Asked: Hashable {
        let parts: [ChatPiece]
        let wraps: Bool
        let style: ChatStyle
    }

    var body: some View {
        GeometryReader { place in
            let style = ChatStyle(
                width: place.size.width, category: UIContentSizeCategory(typeSize))
            ChatList(
                items: items, style: style,
                insets: EdgeInsets(
                    top: place.safeAreaInsets.top, leading: 0,
                    bottom: place.safeAreaInsets.bottom + 8, trailing: 0),
                tall: tall,
                line: { [agent, room] id, line in
                    if case .step(let step) = line {
                        return AnyView(
                            Button {
                                opened = step.id
                            } label: {
                                ChatLineView(id: id.row, line: line, agent: agent, room: room)
                            }
                            .buttonStyle(.plain))
                    }
                    return AnyView(ChatLineView(id: id.row, line: line, agent: agent, room: room))
                }
            )
            .ignoresSafeArea()
            .task(id: Asked(parts: parts, wraps: wraps, style: style)) {
                items = await setter.lay(parts, style, wraps: wraps)
            }
        }
        .navigationDestination(item: $opened) { id in
            if let room { StepPage(id: id, room: room, agent: agent) }
        }
    }
}
