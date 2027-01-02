import CondrKit
import SwiftUI

/// What a hand does in a group chat (ADR 0120): what waits, what a Member asks in the
/// composer's place, and the composer.
struct GroupFoot: View {
    let room: GroupRoom
    let writer: ChatWriter
    /// Where a Member works, by its Pane.
    let folder: (UInt64) -> String
    /// How tall what is asked about may get.
    let most: CGFloat
    let field: FocusState<ChatField?>.Binding
    @Binding var adding: ChatAdding?
    /// Opens a Member's page.
    let show: (UInt64) -> Void

    var body: some View {
        let at = room.asks.firstIndex { $0.id == room.turned }
        let asked = at.map { room.asks[$0] }
        let open = asked != nil && !room.aside
        let queue = room.now?.queue ?? []
        let paused = room.now?.paused
        let queued = !queue.isEmpty || paused != nil || writer.sending.contains(where: \.late)
        if queued {
            QueueCard(
                // A Request needs the room more.
                most: open ? 1 : 3, waiting: queue.map(waiting), paused: paused?.title,
                goOn: paused == nil ? nil : { room.goOn() }, writer: writer,
                updating: room.updating)
        }
        if let at, let asked {
            if room.aside {
                RequestBar(
                    symbol: asked.request?.symbol ?? TrustCard.symbol,
                    title: asked.request?.title(asked.member.agent) ?? TrustCard.title,
                    brief: asked.request?.brief ?? "", asker: asked.member.name,
                    behind: room.asks.count - 1
                ) {
                    field.wrappedValue = nil
                    room.aside = false
                }
            } else {
                let asker = Asker(
                    name: asked.member.name, kind: asked.member.kind, at: at + 1,
                    total: room.asks.count, turn: { room.turn(by: $0) },
                    open: { show(asked.member.pane) })
                Group {
                    if let request = asked.request {
                        RequestCard(
                            request: request, asker: asker, room: asked.room,
                            agent: asked.member.agent, most: queued ? most - 70 : most,
                            field: field
                        ) { room.aside = true }
                    } else {
                        TrustCard(
                            folder: folder(asked.member.pane), asker: asker, room: asked.room
                        ) { room.aside = true }
                    }
                }
                // The next one begins anew, and takes no tap meant for this.
                .id(asked.id)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        // One place for it whatever stands above, so that what is typed goes on.
        if !open {
            GroupComposer(room: room, writer: writer, field: field, adding: $adding)
        }
    }

    private func waiting(_ message: GroupQueued) -> QueueCard.Waiting {
        QueueCard.Waiting(
            id: message.id, sender: message.sender?.title, words: message.parts.firstLine,
            to: localized("for \(list(message.to))"), back: { writer.takeBack(message.id) })
    }
}

/// A Member that asks whether its folder is trusted, before it starts there.
private struct TrustCard: View {
    static let symbol = "folder"
    static var title: String { localized("Trust this folder?") }
    let folder: String
    let asker: Asker
    let room: ChatRoom
    let fold: () -> Void

    var body: some View {
        AskCard(symbol: Self.symbol, title: Self.title, asker: asker, fold: fold) {
            VStack(alignment: .leading, spacing: 8) {
                Text(verbatim: folder).font(.system(.subheadline, design: .monospaced))
                Text("Its hooks and MCP servers will run without asking.")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            .padding(.horizontal, 18)
            Button("Trust") { room.act { try $0.trustFolder() } }
                .buttonStyle(ChoiceStyle(main: true))
                .disabled(room.updating)
                .accessibilityIdentifier("trust")
                .padding(.horizontal, 16)
        }
    }
}
