import CondrKit
import PhotosUI
import SwiftUI

/// Where a message is written: one capsule with what adds to it, the text, the Agent's mark
/// for its settings, and send (ADR 0115).
struct ChatComposer: View {
    let room: ChatRoom
    @Bindable var writer: ChatWriter
    let agent: AgentView
    let field: FocusState<ChatField?>.Binding
    @Binding var adding: ChatAdding?
    let open: (ChatPageSheet) -> Void
    @Environment(Preferences.self) private var preferences
    @State private var sends = 0

    var body: some View {
        VStack(spacing: 8) {
            if let completion = writer.completion { listed(completion) }
            if let suggestion = writer.suggestion { suggested(suggestion) }
            VStack(spacing: 0) {
                if let edit = writer.editing { editing(edit) }
                if !writer.draft.attached.isEmpty { attachments }
                ComposerLayout {
                    add
                    text
                    settings
                    send
                }
            }
            // Interactive glass would take the taps on the `+` menu that opens over it.
            .glassEffect(.regular, in: .rect(cornerRadius: 24, style: .continuous))
        }
        .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: sends)
        .onChange(of: writer.editing?.id, initial: true) { _, edit in
            guard edit != nil else { return }
            Task {
                // SwiftUI puts the cursor of a field that comes with its text after one letter.
                writer.selection = TextSelection(insertionPoint: writer.draft.text.endIndex)
                field.wrappedValue = .message
            }
        }
    }

    // MARK: Its parts

    /// What the CLI expects next. Taking it brings no keyboard: it may go as it is.
    private func suggested(_ message: [ChatPart]) -> some View {
        Button {
            writer.takeSuggestion()
            guard field.wrappedValue == .message else { return }
            // As with an edited message, the cursor would stand after one letter.
            Task { writer.selection = TextSelection(insertionPoint: writer.draft.text.endIndex) }
        } label: {
            HStack(spacing: 10) {
                Text(verbatim: message.words).lineLimit(2).multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                Image(systemName: "arrow.down.left").imageScale(.small).foregroundStyle(.secondary)
            }
            .font(.subheadline)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22, style: .continuous))
        .accessibilityHint("Use the suggestion")
        .accessibilityIdentifier("suggestion")
    }

    /// Says that a message is being edited, and the way out.
    private func editing(_ edit: ChatWriter.Edit) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "pencil").imageScale(.small)
            Text(
                verbatim: edit.filesStay
                    ? "\(localized("Edit message")) · \(localized("File changes stay"))"
                    : localized("Edit message")
            )
            .padding(.vertical, 8)
            Spacer(minLength: 0)
            Button {
                writer.stopEditing()
            } label: {
                Image(systemName: "xmark").fontWeight(.semibold)
                    .frame(width: 48, height: 44).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Cancel")
            .accessibilityIdentifier("cancelEdit")
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
        .padding(.leading, 16)
    }

    private var add: some View {
        Menu {
            let images = room.now?.takesImages != false
            Section {
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    Button("Take Photo", systemImage: "camera") { adding = .camera }
                        .disabled(!images)
                }
                Button("Photos", systemImage: "photo.on.rectangle") { adding = .photos }
                    .disabled(!images)
            } header: {
                if !images { Text("This model takes no images") }
            }
            Button("Files", systemImage: "folder") { adding = .files }
            Button("Commands and Skills", systemImage: "command") {
                writer.draft.text = "/" + writer.draft.text
                let at = writer.draft.text.index(after: writer.draft.text.startIndex)
                writer.selection = TextSelection(insertionPoint: at)
                field.wrappedValue = .message
                writer.complete()
            }
        } label: {
            Image(systemName: "plus")
                .font(.body.weight(.semibold))
                .frame(width: 44, height: 48)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .menuOrder(.fixed)
        .disabled(room.updating)
        .accessibilityLabel("Add")
        .accessibilityIdentifier("add")
    }

    private var text: some View {
        TextField(
            "Message", text: $writer.draft.text, selection: $writer.selection, prompt: prompt,
            axis: .vertical
        )
        .lineLimit(1...8)
        .font(.body)
        .focused(field, equals: .message)
        .padding(.vertical, 13)
        .onChange(of: writer.draft.text) { old, _ in writer.typed(from: old) }
        .onChange(of: writer.selection) { writer.complete() }
        .accessibilityLabel("Message")
        .accessibilityIdentifier("message")
    }

    /// What a message does now; in a conversation that waits for none there is nothing to say.
    private var prompt: Text {
        guard room.queuesMessages, writer.editing == nil else {
            return room.now?.empty == true ? Text("How can I help you?") : Text(verbatim: "")
        }
        return preferences.steers && room.now?.steers == true
            ? Text("Steer the agent") : Text("Queue a message")
    }

    private var settings: some View {
        Button {
            openAgent()
        } label: {
            HStack(spacing: 4) {
                AgentMark(kind: agent.kind).frame(width: 19, height: 19)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
            }
            .frame(width: 48, height: 48)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(agent.label)
        .accessibilityIdentifier("agentSettings")
    }

    private var send: some View {
        sendButton
            .confirmationDialog(
                "Send the edited message?",
                isPresented: Binding(
                    get: { writer.editing?.others != nil },
                    set: { if !$0 { writer.editing?.others = nil } }),
                titleVisibility: .visible, presenting: writer.editing?.others
            ) { _ in
                Button("Send", role: .destructive) { writer.sendEdited(endOthers: true) }
            } message: { running in
                Text("What the agent left running will end: \(running).")
            }
    }

    @ViewBuilder
    private var sendButton: some View {
        // What the Agent is at goes on until an edited message is sent.
        let editing = writer.editing != nil
        if room.now?.working == true, writer.draft.isEmpty, !editing {
            Button {
                sends += 1
                writer.interrupt()
            } label: {
                SendMark(symbol: "stop.fill", ready: !room.updating)
            }
            .buttonStyle(.plain)
            .disabled(room.updating)
            .accessibilityLabel("Interrupt")
            .accessibilityIdentifier("interrupt")
        } else if room.now?.steers == true, writer.isReady, !editing {
            Menu {
                Button("Queue", systemImage: "clock") { submit(steer: false) }
                Button("Steer", systemImage: "bolt") { submit(steer: true) }
            } label: {
                SendMark(symbol: "arrow.up", ready: true)
            } primaryAction: {
                submit()
            }
            .buttonStyle(.plain)
            .menuOrder(.fixed)
            .accessibilityLabel("Send")
            .accessibilityIdentifier("send")
        } else {
            Button {
                submit()
            } label: {
                SendMark(symbol: "arrow.up", ready: writer.isReady)
            }
            .buttonStyle(.plain)
            .disabled(!writer.isReady)
            .accessibilityLabel("Send")
            .accessibilityIdentifier("send")
        }
    }

    /// Sends what is written, into the Turn under way or not; as Settings has it without a word.
    private func submit(steer: Bool? = nil) {
        if writer.opensMenu() { return openAgent() }
        // The first message fixes the Agent, which a new Chat gets from now on.
        if room.now?.empty == true { preferences.lastAgent = agent.kind }
        sends += 1
        writer.send(steer: steer ?? preferences.steers)
    }

    private func openAgent() {
        field.wrappedValue = nil
        open(.agent)
    }

    // MARK: What goes with the text

    private var attachments: some View {
        VStack(alignment: .leading, spacing: 8) {
            ScrollView(.horizontal) {
                HStack(spacing: 10) {
                    ForEach(writer.draft.attached, id: \.self) { attached in
                        Removable {
                            writer.drop(attached)
                        } content: {
                            tile(attached)
                        }
                    }
                }
                .padding([.horizontal, .top], 12)
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
            if writer.imagesRefused {
                Text("This model takes no images").font(.footnote).foregroundStyle(.red)
                    .padding(.horizontal, 16)
            }
        }
    }

    @ViewBuilder
    private func tile(_ attached: ChatDraft.Attached) -> some View {
        switch (attached, attached.part) {
        case (.coming(let id), _):
            if let upload = writer.uploads[id] {
                UploadTile(upload: upload) { writer.attachAgain(id) }
            }
        case (_, .image(let image)):
            Picture(image: image, room: room, height: Tile.side, widest: Tile.side)
                .overlay {
                    if writer.imagesRefused {
                        RoundedRectangle(cornerRadius: Tile.corner, style: .continuous)
                            .strokeBorder(.red, lineWidth: 2)
                    }
                }
        case (_, .file(let path)): FileChip(name: fileName(path)) { Image(systemName: "doc") }
        default: EmptyView()
        }
    }

    // MARK: What `/` and `@` list

    @ViewBuilder
    private func listed(_ completion: ChatCompletion) -> some View {
        let commands = completion.sign == "/" ? writer.commands(completion.query) : []
        let files = completion.sign == "@" ? writer.files : []
        if !commands.isEmpty || !files.isEmpty {
            ScrollView {
                LazyVStack(spacing: 0) {
                    // An Agent may have two of one name.
                    ForEach(Array(commands.enumerated()), id: \.offset) { _, command in
                        Button {
                            choose(command)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Text(verbatim: "/" + command.name).fontWeight(.medium)
                                    if let hint = command.hint {
                                        Text(verbatim: hint).foregroundStyle(.tertiary)
                                    }
                                }
                                if let words = command.words?.nonEmpty {
                                    Text(verbatim: words).font(.footnote).foregroundStyle(
                                        .secondary)
                                }
                            }
                            .lineLimit(1)
                            .modifier(Listed())
                        }
                        .accessibilityIdentifier("command")
                    }
                    ForEach(files, id: \.path) { file in
                        Button {
                            writer.choose(file)
                        } label: {
                            HStack(spacing: 10) {
                                Image(systemName: file.folder ? "folder" : "doc")
                                    .foregroundStyle(.secondary).frame(width: 20)
                                Text(verbatim: fileName(file.path)).layoutPriority(1)
                                Text(verbatim: file.path).font(.footnote)
                                    .foregroundStyle(.secondary).truncationMode(.head)
                            }
                            .lineLimit(1)
                            .modifier(Listed())
                        }
                        .accessibilityIdentifier("file")
                    }
                }
                .padding(.vertical, 6)
            }
            .buttonStyle(.plain)
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: 236)
            .fixedSize(horizontal: false, vertical: true)
            .glassEffect(.regular, in: .rect(cornerRadius: 22, style: .continuous))
        }
    }

    private func choose(_ command: ChatCommand) {
        guard command.fromCondr, command.name != "clear" else { return writer.choose(command) }
        writer.clearCommand()
        openAgent()
    }
}

private struct Listed: ViewModifier {
    func body(content: Content) -> some View {
        content
            .font(.subheadline)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.horizontal, 16)
            .contentShape(.rect)
    }
}

/// The round mark of the send button.
private struct SendMark: View {
    let symbol: String
    let ready: Bool

    var body: some View {
        Image(systemName: symbol)
            // The circle does not grow with the text, so what is in it may not.
            .font(.system(size: 15, weight: .bold))
            .foregroundStyle(ready ? Color(.systemBackground) : .secondary)
            .frame(width: 36, height: 36)
            .background(
                ready ? AnyShapeStyle(Color(.label)) : AnyShapeStyle(.fill.tertiary), in: .circle
            )
            .frame(width: 48, height: 48)
            .contentShape(.rect)
    }
}

private enum Tile {
    static let side: CGFloat = 72
    static let corner: CGFloat = 14
}

private struct FileChip<Mark: View>: View {
    let name: String
    @ViewBuilder let mark: Mark

    var body: some View {
        HStack(spacing: 8) {
            mark.foregroundStyle(.secondary)
            Text(verbatim: name).font(.footnote).lineLimit(2).truncationMode(.middle)
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: 170, minHeight: Tile.side)
        .background(.fill.tertiary, in: .rect(cornerRadius: Tile.corner, style: .continuous))
    }
}

/// Something on its way to the Device, or that did not get there and goes again with a tap.
private struct UploadTile: View {
    let upload: ChatWriter.Upload
    let again: () -> Void

    var body: some View {
        if let failed = upload.failed {
            Button(action: again) { tile }
                .buttonStyle(.plain)
                .accessibilityLabel(upload.name)
                .accessibilityValue(failed)
                .accessibilityHint("Retry")
                .accessibilityIdentifier("attachAgain")
        } else {
            tile
        }
    }

    @ViewBuilder
    private var tile: some View {
        if let image = upload.image {
            Image(uiImage: image).resizable().scaledToFill()
                .frame(width: Tile.side, height: Tile.side)
                .overlay { Color.black.opacity(0.35) }
                .overlay {
                    if upload.failed == nil {
                        ProgressView().tint(.white)
                    } else {
                        Image(systemName: "arrow.clockwise").fontWeight(.semibold)
                            .foregroundStyle(.white)
                    }
                }
                .clipShape(.rect(cornerRadius: Tile.corner, style: .continuous))
                .contentShape(.rect)
        } else {
            FileChip(name: upload.name) {
                if upload.failed == nil {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: "arrow.clockwise").foregroundStyle(.red)
                }
            }
        }
    }
}

/// Something that can be taken away again, by its corner.
private struct Removable<Content: View>: View {
    let remove: () -> Void
    @ViewBuilder let content: Content

    var body: some View {
        content.overlay(alignment: .topTrailing) {
            Button("Remove", systemImage: "xmark.circle.fill", action: remove)
                .labelStyle(.iconOnly)
                .font(.body)
                .symbolRenderingMode(.palette)
                .foregroundStyle(Color(.systemBackground), Color(.label))
                // Most of it beside the tile, which may take taps itself.
                .padding([.top, .trailing], 4)
                .frame(width: 44, height: 44, alignment: .topTrailing)
                .contentShape(.rect)
                .offset(x: 10, y: -10)
        }
    }
}

/// `+`, text, the Agent's mark and send on one line, and once the text takes a second line, the
/// text above the other three.
private struct ComposerLayout: Layout {
    private struct Plan {
        var tall = false
        var field = CGSize.zero
        var row: CGFloat = 0
        var size: CGSize { CGSize(width: 0, height: tall ? field.height + row - 6 : row) }
    }

    private static let edge: CGFloat = 16

    private func plan(_ width: CGFloat, _ views: Subviews) -> Plan {
        let sides = [0, 2, 3].map { views[$0].sizeThatFits(.unspecified) }
        let narrow = max(40, width - sides.reduce(0) { $0 + $1.width })
        var plan = Plan()
        plan.row = sides.reduce(0) { max($0, $1.height) }
        plan.field = views[1].sizeThatFits(ProposedViewSize(width: narrow, height: nil))
        // One line is no taller than the buttons beside it, whatever the text's size.
        let line = views[1].sizeThatFits(ProposedViewSize(width: 100_000, height: nil)).height
        plan.tall = plan.field.height > max(line, plan.row) + 1 || line > plan.row * 1.4
        if plan.tall {
            plan.field = views[1].sizeThatFits(
                ProposedViewSize(width: width - Self.edge * 2, height: nil))
        } else {
            plan.row = max(plan.row, plan.field.height)
        }
        return plan
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 320
        return CGSize(width: width, height: plan(width, subviews).size.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let plan = plan(bounds.width, subviews)
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let row = bounds.maxY - plan.row / 2
        subviews[0].place(
            at: CGPoint(x: bounds.minX, y: row), anchor: .leading, proposal: .unspecified)
        subviews[3].place(
            at: CGPoint(x: bounds.maxX, y: row), anchor: .trailing, proposal: .unspecified)
        subviews[2].place(
            at: CGPoint(x: bounds.maxX - sizes[3].width, y: row), anchor: .trailing,
            proposal: .unspecified)
        if plan.tall {
            subviews[1].place(
                at: CGPoint(x: bounds.minX + Self.edge, y: bounds.minY), anchor: .topLeading,
                proposal: ProposedViewSize(
                    width: bounds.width - Self.edge * 2, height: plan.field.height))
        } else {
            subviews[1].place(
                at: CGPoint(x: bounds.minX + sizes[0].width, y: row), anchor: .leading,
                proposal: ProposedViewSize(
                    width: bounds.width - sizes[0].width - sizes[2].width - sizes[3].width,
                    height: plan.field.height))
        }
    }
}

/// What opens to add something to a message.
enum ChatAdding { case photos, files, camera }

/// Presents it over the page, since a Request may take the composer's place meanwhile.
struct AddsToMessage: ViewModifier {
    let writer: ChatWriter
    @Binding var adding: ChatAdding?
    @State private var picked: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(
                isPresented: shows(.photos), selection: $picked, maxSelectionCount: 10,
                matching: .images
            )
            .onChange(of: picked) {
                for item in picked {
                    writer.attach(photo: nil) { try await item.loadTransferable(type: Data.self) }
                }
                picked = []
            }
            .fileImporter(
                isPresented: shows(.files), allowedContentTypes: [.item],
                allowsMultipleSelection: true
            ) { chosen in
                for file in (try? chosen.get()) ?? [] { writer.attach(file: file) }
            }
            .fullScreenCover(isPresented: shows(.camera)) {
                Camera { photo in
                    adding = nil
                    guard let photo else { return }
                    writer.attach(photo: nil) {
                        await Task.detached { photo.jpegData(compressionQuality: 0.95) }.value
                    }
                }
                .ignoresSafeArea()
            }
    }

    private func shows(_ what: ChatAdding) -> Binding<Bool> {
        Binding {
            adding == what
        } set: { shown in
            if !shown, adding == what { adding = nil }
        }
    }
}

/// The system's camera, for one photo.
private struct Camera: UIViewControllerRepresentable {
    let done: (UIImage?) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(done) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let camera = UIImagePickerController()
        camera.sourceType = .camera
        camera.delegate = context.coordinator
        return camera
    }

    func updateUIViewController(_ camera: UIImagePickerController, context: Context) {}

    final class Coordinator: NSObject, UIImagePickerControllerDelegate,
        UINavigationControllerDelegate
    {
        private let done: (UIImage?) -> Void
        init(_ done: @escaping (UIImage?) -> Void) { self.done = done }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            done(info[.originalImage] as? UIImage)
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { done(nil) }
    }
}
