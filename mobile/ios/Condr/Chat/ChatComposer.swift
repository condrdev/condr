import CondrKit
import PhotosUI
import SwiftUI

/// Where a message is written: one capsule with what adds to it, the text, the Agent's mark
/// for its settings, and send (ADR 0115).
struct ChatComposer: View {
    let room: ChatRoom
    @Bindable var writer: ChatWriter
    let agent: AgentView
    @FocusState.Binding var focused: Bool
    let open: (ChatPageSheet) -> Void
    @State private var picking = false
    @State private var picked: [PhotosPickerItem] = []
    @State private var importing = false
    @State private var shooting = false
    @State private var sends = 0

    var body: some View {
        VStack(spacing: 8) {
            if let completion = writer.completion { listed(completion) }
            VStack(spacing: 0) {
                if !writer.draft.attached.isEmpty || !writer.uploads.isEmpty { attachments }
                ComposerLayout {
                    add
                    field
                    settings
                    send
                }
            }
            // Interactive glass would take the taps on the `+` menu that opens over it.
            .glassEffect(.regular, in: .rect(cornerRadius: 24, style: .continuous))
        }
        .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: sends)
        .photosPicker(
            isPresented: $picking, selection: $picked, maxSelectionCount: 10, matching: .images
        )
        .onChange(of: picked) {
            let items = picked
            picked = []
            for item in items {
                Task {
                    let data = try? await item.loadTransferable(type: Data.self)
                    writer.attach(photo: data ?? Data(), name: nil)
                }
            }
        }
        .fileImporter(
            isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true
        ) { chosen in
            for file in (try? chosen.get()) ?? [] { writer.attach(file: file) }
        }
        .fullScreenCover(isPresented: $shooting) {
            Camera { photo in
                shooting = false
                if let photo { writer.attach(photo: photo, name: nil) }
            }
            .ignoresSafeArea()
        }
    }

    private var working: Bool { room.now?.turn != nil }
    private var updating: Bool { room.now?.updating != false }

    /// An image the present model cannot see is not sent past it.
    private var ready: Bool {
        let images = writer.draft.attached.contains {
            if case .image = $0 { true } else { false }
        }
        return !writer.draft.isEmpty && writer.uploads.isEmpty && !updating
            && !(images && room.now?.takesImages == false)
    }

    // MARK: Its parts

    private var add: some View {
        Menu {
            let images = room.now?.takesImages != false
            Section {
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    Button("Take Photo", systemImage: "camera") { shooting = true }
                        .disabled(!images)
                }
                Button("Photos", systemImage: "photo.on.rectangle") { picking = true }
                    .disabled(!images)
            } header: {
                if !images { Text("This model takes no images") }
            }
            Button("Files", systemImage: "folder") { importing = true }
            Button("Commands and Skills", systemImage: "command") {
                writer.draft.text = "/" + writer.draft.text
                let at = writer.draft.text.index(after: writer.draft.text.startIndex)
                writer.selection = TextSelection(insertionPoint: at)
                focused = true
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
        .disabled(updating)
        .accessibilityLabel("Add")
        .accessibilityIdentifier("add")
    }

    private var field: some View {
        TextField(prompt, text: $writer.draft.text, selection: $writer.selection, axis: .vertical)
            .lineLimit(1...8)
            .font(.body)
            .focused($focused)
            .padding(.vertical, 13)
            .onChange(of: writer.draft.text) { old, _ in writer.typed(from: old) }
            .onChange(of: writer.selection) { writer.complete() }
            .accessibilityIdentifier("message")
    }

    private var prompt: LocalizedStringKey {
        working || !room.requests.isEmpty ? "Queue a message" : "Message \(agent.label)"
    }

    private var settings: some View {
        Button {
            focused = false
            open(.agent)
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

    @ViewBuilder
    private var send: some View {
        if working, writer.isEmpty {
            Button {
                sends += 1
                room.act { try $0.interrupt() }
            } label: {
                SendMark(symbol: "stop.fill", ready: !updating)
            }
            .buttonStyle(.plain)
            .disabled(updating)
            .accessibilityLabel("Interrupt")
            .accessibilityIdentifier("interrupt")
        } else if working, room.now?.steers == true, ready {
            Menu {
                Button("Queue", systemImage: "clock") { submit() }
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
                SendMark(symbol: "arrow.up", ready: ready)
            }
            .buttonStyle(.plain)
            .disabled(!ready)
            .accessibilityLabel("Send")
            .accessibilityIdentifier("send")
        }
    }

    private func submit(steer: Bool = false) {
        sends += 1
        writer.send(steer: steer)
    }

    // MARK: What goes with the text

    private var attachments: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(writer.draft.attached, id: \.self) { attached in
                    Removable {
                        writer.drop(attached)
                    } content: {
                        switch attached.part {
                        case .image(let image): Picture(image: image, room: room, side: 60)
                        case .file(let path): FileChip(name: fileName(path))
                        default: EmptyView()
                        }
                    }
                }
                ForEach(writer.uploads) { upload in
                    Removable {
                        writer.drop(upload)
                    } content: {
                        if let image = upload.image {
                            Image(uiImage: image).resizable().scaledToFill()
                                .frame(width: 60, height: 60)
                                .overlay { Color.black.opacity(0.35) }
                                .overlay { ProgressView().tint(.white) }
                                .clipShape(.rect(cornerRadius: 14, style: .continuous))
                        } else {
                            FileChip(name: upload.name, uploading: true)
                        }
                    }
                }
            }
            .padding([.horizontal, .top], 12)
        }
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    }

    // MARK: What `/` and `@` list

    @ViewBuilder
    private func listed(_ completion: ChatCompletion) -> some View {
        let commands = completion.sign == "/" ? writer.commands(completion.query) : []
        let files = completion.sign == "@" ? writer.files : []
        if !commands.isEmpty || !files.isEmpty {
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(commands, id: \.name) { command in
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
        focused = false
        open(.agent)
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
    @Environment(\.isEnabled) private var enabled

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

private struct FileChip: View {
    let name: String
    var uploading = false

    var body: some View {
        HStack(spacing: 8) {
            if uploading {
                ProgressView().controlSize(.small)
            } else {
                Image(systemName: "doc").foregroundStyle(.secondary)
            }
            Text(verbatim: name).font(.footnote).lineLimit(2).truncationMode(.middle)
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: 170, minHeight: 60)
        .background(.fill.tertiary, in: .rect(cornerRadius: 14, style: .continuous))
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
                .frame(width: 36, height: 36, alignment: .topTrailing)
                .contentShape(.rect)
                .offset(x: 6, y: -6)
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

/// The system's camera, for one photo.
private struct Camera: UIViewControllerRepresentable {
    let done: (Data?) -> Void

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
        private let done: (Data?) -> Void
        init(_ done: @escaping (Data?) -> Void) { self.done = done }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            done((info[.originalImage] as? UIImage)?.jpegData(compressionQuality: 0.95))
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { done(nil) }
    }
}
