import CondrKit
import SwiftUI

/// Where a message to a group chat is written (ADR 0120): in the capsule a Chat has, with whom
/// it goes to in place of the Agent's settings.
struct GroupComposer: View {
    let room: GroupRoom
    let writer: ChatWriter
    let field: FocusState<ChatField?>.Binding
    @Binding var adding: ChatAdding?
    @Environment(Preferences.self) private var preferences
    @State private var sends = 0

    var body: some View {
        MessageBox(
            room: room, writer: writer, prompt: Text("Say something"), sends: sends,
            field: field, adding: $adding
        ) {
            if let reply = writer.reply {
                Strip(
                    symbol: "arrowshape.turn.up.left", words: "\(reply.author): \(reply.words)",
                    cancel: "Cancel reply", id: "cancelReply"
                ) { writer.reply = nil }
            }
        } side: {
            goes
        } send: {
            SendButton(
                ready: writer.isReady, steers: room.members.contains { $0.status == .working }
            ) { steer in
                sends += 1
                writer.send(steer: steer ?? preferences.steers)
            }
        }
    }

    /// Whom the message goes to, as it is written now; choosing another names it first.
    private var goes: some View {
        let goes = room.goes
        let people = room.people("")
        return Menu {
            Section("Who this goes to") {
                ForEach(people) { person in
                    Button {
                        writer.address(person, among: people)
                        field.wrappedValue = .message
                    } label: {
                        Label {
                            Text(verbatim: person.name)
                        } icon: {
                            if let mark = AgentMarks.resource(for: person.kind) {
                                Image(mark)
                            } else {
                                Image(systemName: "person.2")
                            }
                        }
                    }
                }
            }
        } label: {
            HStack(spacing: 5) {
                PersonMark(kind: kind(goes))
                Text(verbatim: name(goes)).font(.subheadline).lineLimit(1)
            }
            .frame(maxWidth: 110)
            .fixedSize(horizontal: true, vertical: false)
            .frame(height: 48)
            .padding(.leading, 6)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .menuOrder(.fixed)
        .accessibilityLabel(goes.title)
        .accessibilityHint("Who this goes to")
        .accessibilityIdentifier("goes")
    }

    private func name(_ goes: GroupGoes) -> String {
        switch goes {
        case .everyone: localized(.everyone)
        case .to(let names): list(names)
        }
    }

    /// The Agent's of the one it goes to; none for several.
    private func kind(_ goes: GroupGoes) -> String? {
        guard case .to(let names) = goes, names.count == 1 else { return nil }
        return room.member(names[0])?.kind
    }
}
