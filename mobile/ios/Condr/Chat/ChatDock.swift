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

/// How far the to-do list is, and how many subagents and background tasks are at work; it opens
/// a drawer of them.
struct NowTags: View {
    let todo: [ChatTodo]
    let subagents: Int
    let background: Int
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 14) {
                if !todo.isEmpty {
                    let done = "\(todo.count { $0.status == .completed })/\(todo.count)"
                    Label(done, systemImage: "checklist")
                        .accessibilityLabel("To-dos")
                        .accessibilityValue(done)
                }
                if subagents > 0 { Label("\(subagents) subagents", systemImage: "person.2") }
                if background > 0 {
                    Label("\(background) background tasks", systemImage: "terminal")
                }
            }
            .labelStyle(.titleAndIcon)
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .monospacedDigit()
            .lineLimit(1)
            .padding(.horizontal, 16)
            .frame(minHeight: 36)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .capsule)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("nowTags")
    }
}

/// The messages that wait their turn, and why they do not go where they do not; then those on
/// their way to the Device for longer than usual.
struct QueueCard: View {
    struct Waiting: Identifiable {
        let id: String
        var symbol = "clock"
        let sender: String?
        let words: String
        /// Whom it waits for, where that is not plain.
        var to: String?
        /// Puts it into the Turn under way, where it can join that.
        var now: (() -> Void)?
        let back: () -> Void
    }

    /// How many are seen before the rest are asked for.
    let most: Int
    let waiting: [Waiting]
    var paused: String?
    var goOn: (() -> Void)?
    let writer: ChatWriter
    /// Nothing can be asked of the Device now.
    let updating: Bool
    @State private var all = false

    var body: some View {
        let sending = writer.sending.filter(\.late)
        VStack(spacing: 0) {
            if let paused {
                HStack(spacing: 10) {
                    Text(verbatim: paused).foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    if let goOn {
                        Button(action: goOn) { Text("Continue").reaches() }
                            .fontWeight(.semibold)
                            .disabled(updating)
                            .accessibilityIdentifier("continue")
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .frame(minHeight: 44)
                if !waiting.isEmpty || !sending.isEmpty { Divider().padding(.leading, 16) }
            }
            let shown = all ? waiting.count : min(most, waiting.count)
            if all {
                ScrollView { rows(waiting[...]) }
                    .frame(maxHeight: 260)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                rows(waiting.prefix(shown))
            }
            if waiting.count > most {
                Divider().padding(.leading, 16)
                Button {
                    withAnimation(.snappy) { all.toggle() }
                } label: {
                    Group {
                        if all {
                            Text("Show Less")
                        } else {
                            Text("And \(waiting.count - shown) more")
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(.rect)
                }
                .foregroundStyle(.secondary)
            }
            ForEach(sending) { message in
                if !waiting.isEmpty || message.id != sending.first?.id {
                    Divider().padding(.leading, 40)
                }
                HStack(spacing: 4) {
                    ProgressView().controlSize(.mini).frame(width: 22)
                    Text(verbatim: message.parts.firstLine).lineLimit(1)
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

    private func rows(_ messages: ArraySlice<Waiting>) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(messages)) { message in
                if message.id != messages.first?.id { Divider().padding(.leading, 40) }
                row(message)
            }
        }
    }

    private func row(_ message: Waiting) -> some View {
        HStack(spacing: 4) {
            Image(systemName: message.symbol)
                .imageScale(.small).foregroundStyle(.secondary)
                .frame(width: 22)
            VStack(alignment: .leading, spacing: 1) {
                if let sender = message.sender {
                    Text(verbatim: sender).font(.caption).foregroundStyle(.secondary)
                }
                HStack(spacing: 6) {
                    Text(verbatim: message.words)
                    if let to = message.to {
                        Text(verbatim: to).foregroundStyle(.secondary).layoutPriority(1)
                    }
                }
                .lineLimit(1)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 4)
            if let now = message.now {
                Button(action: now) {
                    Image(systemName: "arrow.up").frame(width: 44, height: 44).contentShape(.rect)
                }
                .accessibilityLabel("Send now")
                .accessibilityIdentifier("sendNow")
            }
            Button(action: message.back) {
                Image(systemName: "arrow.uturn.backward").frame(width: 44, height: 44)
                    .contentShape(.rect)
            }
            .accessibilityLabel("Take back")
            .accessibilityIdentifier("takeBack")
        }
        .disabled(updating)
        .padding(.leading, 10)
        .padding(.trailing, 6)
        .frame(minHeight: 44)
    }
}

extension QueueCard {
    /// A Chat's.
    init(most: Int, room: ChatRoom, agent: String) {
        let queue = room.queue
        self.init(
            most: most,
            waiting: queue.messages.map { message in
                // Neither a command nor an edited message joins a Turn.
                let joins = room.now?.steers == true && !message.command && message.edits == nil
                return Waiting(
                    id: message.id, symbol: message.edits == nil ? "clock" : "pencil",
                    sender: message.sender?.title, words: message.parts.firstLine,
                    now: joins ? { room.act { try $0.sendNow(message: message.id) } } : nil,
                    back: { room.writer.takeBack(message.id, edits: message.edits) })
            },
            paused: queue.messages.isEmpty ? nil : queue.paused?.title(agent),
            goOn: queue.goesOn ? { room.goOn() } : nil,
            writer: room.writer, updating: room.updating)
    }
}

extension [ChatPart] {
    /// What stands for a message on one line.
    var firstLine: String {
        let text = text.split(whereSeparator: \.isNewline).first.map(String.init)
        return text ?? files.first.map(fileName) ?? images.first?.name ?? localized("Image")
    }
}

/// A Request put aside, on the one line it takes.
struct RequestBar: View {
    let symbol: String
    let title: String
    let brief: String
    /// The Member that asks, in a group chat.
    var asker: String?
    /// How many wait behind it.
    let behind: Int
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 9) {
                Image(systemName: symbol).foregroundStyle(.red)
                if let asker {
                    Text(verbatim: asker).fontWeight(.semibold).layoutPriority(1)
                }
                Text(verbatim: title).fontWeight(.medium).layoutPriority(1)
                Text(verbatim: brief)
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
