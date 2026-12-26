import CondrKit
import SwiftUI

/// How long a Turn has run by now, each second.
struct RunningTime: View {
    let from: UInt64
    var text: (String) -> Text = { Text(verbatim: $0) }

    var body: some View {
        let start = Date(timeIntervalSince1970: Double(from) / 1000)
        TimelineView(.periodic(from: start, by: 1)) { time in
            // The Device's clock may be ahead of this one.
            let seconds = max(0, time.date.timeIntervalSince(start).rounded())
            text(duration(UInt64(seconds) * 1000))
        }
    }
}

/// The step under way on one line, with how far the to-do list is; it opens the drawer of
/// all of them.
struct PresentStep: View {
    /// None where only subagents go on, whose steps are with those of the Turn that began them.
    let turn: ChatTurn?
    let todo: [ChatTodo]
    let subagents: Int
    let open: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                ProgressView().controlSize(.mini).tint(.orange)
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    switch turn?.doing {
                    case nil: Text("\(subagents) subagents")
                    case .working:
                        Text(LocalizedStringResource("chat.working", defaultValue: "Working"))
                    case .thinking: Text("Thinking")
                    case .answering: Text("Answering")
                    case .step(let step):
                        Text(verbatim: step.verb)
                        Text(verbatim: step.target)
                            .font(
                                step.targetsCode
                                    ? .system(.footnote, design: .monospaced) : .subheadline
                            )
                            .foregroundStyle(.secondary)
                    }
                }
                .lineLimit(1)
                Spacer(minLength: 4)
                // The drawer has it where the largest type leaves no room.
                if let from = turn?.startedAt, !typeSize.isAccessibilitySize {
                    RunningTime(from: from).lineLimit(1)
                }
                if subagents > 0, turn != nil {
                    Label("\(subagents)", systemImage: "person.2")
                        .labelStyle(.titleAndIcon)
                        .accessibilityLabel("\(subagents) subagents")
                }
                if !todo.isEmpty {
                    Text(verbatim: "\(todo.count { $0.status == .completed })/\(todo.count)")
                        .accessibilityLabel("To-dos")
                        .accessibilityValue(
                            "\(todo.count { $0.status == .completed })/\(todo.count)")
                }
                if turn != nil { Image(systemName: "chevron.up").imageScale(.small) }
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .monospacedDigit()
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22, style: .continuous))
        .allowsHitTesting(turn != nil)
        .accessibilityElement(children: .combine)
        .accessibilityRemoveTraits(turn == nil ? .isButton : [])
        .accessibilityIdentifier("presentStep")
    }
}

/// The messages that wait their turn, and why they do not go where they do not; then those on
/// their way to the Device for longer than usual.
struct QueueCard: View {
    /// How many are seen before the rest are asked for.
    let most: Int
    let room: ChatRoom
    let writer: ChatWriter
    let agent: String
    @State private var all = false

    var body: some View {
        let queue = room.queue
        VStack(spacing: 0) {
            if let paused = queue.paused, !queue.messages.isEmpty {
                HStack(spacing: 10) {
                    Text(verbatim: paused.title(agent)).foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    if queue.goesOn {
                        Button {
                            room.goOn()
                        } label: {
                            Text("Continue").reaches()
                        }
                        .fontWeight(.semibold)
                        .disabled(room.updating)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                Divider().padding(.leading, 16)
            }
            let shown = all ? queue.messages.count : min(most, queue.messages.count)
            if all {
                ScrollView { rows(queue.messages[...]) }
                    .frame(maxHeight: 260)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                rows(queue.messages.prefix(shown))
            }
            if queue.messages.count > most {
                Divider().padding(.leading, 16)
                Button {
                    withAnimation(.snappy) { all.toggle() }
                } label: {
                    Group {
                        if all {
                            Text("Show Less")
                        } else {
                            Text("And \(queue.messages.count - shown) more")
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(.rect)
                }
                .foregroundStyle(.secondary)
            }
            let sending = writer.sending.filter(\.late)
            ForEach(sending) { message in
                if !queue.messages.isEmpty || message.id != sending.first?.id {
                    Divider().padding(.leading, 40)
                }
                HStack(spacing: 4) {
                    ProgressView().controlSize(.mini).frame(width: 22)
                    Text(verbatim: title(message.parts)).lineLimit(1)
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 10)
                .frame(minHeight: 44)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("sending")
            }
        }
        .buttonStyle(.plain)
        .font(.subheadline)
        .glassEffect(.regular, in: .rect(cornerRadius: 22, style: .continuous))
    }

    private func rows(_ messages: ArraySlice<ChatQueued>) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(messages), id: \.id) { message in
                if message.id != messages.first?.id { Divider().padding(.leading, 40) }
                row(message)
            }
        }
    }

    private func row(_ message: ChatQueued) -> some View {
        HStack(spacing: 4) {
            Image(systemName: message.edits == nil ? "clock" : "pencil")
                .imageScale(.small).foregroundStyle(.secondary)
                .frame(width: 22)
            VStack(alignment: .leading, spacing: 1) {
                if let sender = message.sender {
                    Text(verbatim: sender.title).font(.caption).foregroundStyle(.secondary)
                }
                Text(verbatim: title(message.parts)).lineLimit(1)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 4)
            // Neither a command nor an edited message joins a Turn.
            if room.now?.steers == true, !message.command, message.edits == nil {
                Button {
                    room.act { try $0.sendNow(message: message.id) }
                } label: {
                    Image(systemName: "arrow.up").frame(width: 44, height: 44).contentShape(.rect)
                }
                .accessibilityLabel("Send now")
                .accessibilityIdentifier("sendNow")
            }
            Button {
                writer.takeBack(message)
            } label: {
                Image(systemName: "arrow.uturn.backward").frame(width: 44, height: 44)
                    .contentShape(.rect)
            }
            .accessibilityLabel("Take back")
            .accessibilityIdentifier("takeBack")
        }
        .disabled(room.updating)
        .padding(.leading, 10)
        .padding(.trailing, 6)
        .frame(minHeight: 44)
    }

    private func title(_ parts: [ChatPart]) -> String {
        let text = parts.text.split(whereSeparator: \.isNewline).first.map(String.init)
        return text ?? parts.files.first.map(fileName) ?? parts.images.first?.name
            ?? localized("Image")
    }
}

/// A Request put aside, on the one line it takes.
struct RequestBar: View {
    let request: ChatRequest
    /// How many wait behind it.
    let behind: Int
    let agent: String
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 9) {
                Image(systemName: request.symbol).foregroundStyle(.red)
                Text(verbatim: request.title(agent)).fontWeight(.medium).layoutPriority(1)
                Text(verbatim: request.brief)
                    .font(.system(.footnote, design: .monospaced))
                    .foregroundStyle(.secondary)
                Spacer(minLength: 0)
                if behind > 0 {
                    Text("And \(behind) more").font(.footnote).foregroundStyle(.secondary)
                        .layoutPriority(2)
                }
                Image(systemName: "chevron.up").imageScale(.small).foregroundStyle(.secondary)
            }
            .lineLimit(1)
            .font(.subheadline)
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(.red, lineWidth: 1)
        }
        .accessibilityIdentifier("requestBar")
    }
}
