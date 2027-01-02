import CondrKit
import SwiftUI

/// What opens over a group chat.
private enum GroupPageSheet: Hashable, Identifiable {
    case members
    /// A row's whole text, to select in.
    case text(String)

    var id: Self { self }
}

/// A group chat (ADR 0120): a page like a Chat's, with its Members in the title and what each
/// of them asks at the foot.
struct GroupPage: View {
    let ref: PaneRef
    let pane: PaneView
    let device: DeviceView
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var sheet: GroupPageSheet?
    @State private var adding: ChatAdding?
    @State private var closing = false
    @FocusState private var field: ChatField?

    /// Another group's room is no room of this page.
    private var room: GroupRoom? { session.group.flatMap { $0.ref == ref ? $0 : nil } }

    var body: some View {
        Group {
            if let room {
                GeometryReader { page in content(room, page.size) }
            } else {
                Color.clear
            }
        }
        .background(Color(.systemGroupedBackground))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .toolbarVisibility(.hidden, for: .tabBar)
        .modifier(RoomHold(ref: ref) { session.enterGroup(ref) })
    }

    @ViewBuilder
    private func content(_ room: GroupRoom, _ size: CGSize) -> some View {
        Conversation(
            room: room, menu: { [room] in menu($0, room) },
            open: { [room] url in
                if !room.follow(url, show) { UIApplication.shared.open(url) }
            },
            line: { [room] id, line in
                AnyView(
                    ChatLineView(
                        id: id.row, line: line, room: room,
                        open: { if case .text(let row) = $0 { sheet = .text(row) } },
                        member: show))
            }
        )
        .overlay {
            if room.now == nil {
                ProgressView()
            } else if room.isEmpty {
                if room.now?.ended == nil { crew(room) } else { ended(room, fills: true) }
            }
        }
        .safeAreaBar(edge: .bottom) {
            VStack(spacing: 8) {
                NoticeToast()
                ErrorToast()
                    .padding(.horizontal, -12)
                if case .failed(let reason) = device.status {
                    Notice(
                        title: localized("Can't reach \(device.label)"), detail: reason,
                        tint: .red, action: "Try Again"
                    ) { session.resume() }
                } else if room.now?.ended != nil, !room.isEmpty {
                    ended(room, fills: false)
                }
                if room.now?.ended == nil || !room.isEmpty {
                    GroupFoot(
                        room: room, writer: room.writer,
                        folder: { session.pane(room.page(of: $0))?.directory ?? workspace.root },
                        most: size.height * 0.42, field: $field, adding: $adding, show: show)
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 6)
            .animation(.snappy(duration: 0.25), value: room.aside)
        }
        .onChange(of: size.width, initial: true) { lay(room, size) }
        .onChange(of: typeSize) { lay(room, size) }
        .onChange(of: field) { room.typing = field != nil }
        .modifier(AddsToMessage(writer: room.writer, adding: $adding))
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .members: MembersSheet(room: room) { show($0) }
            case .text(let row):
                OpensOver {
                    SelectPage {
                        (try? await room.wait(room.group) { [row] in
                            UInt64(row).flatMap($0.text) ?? ""
                        }) ?? ""
                    }
                }
            }
        }
    }

    private func lay(_ room: GroupRoom, _ size: CGSize) {
        guard size.width > 0 else { return }
        room.lay(ChatStyle(width: size.width, category: UIContentSizeCategory(typeSize)))
    }

    /// Opens a Member's page; all of them for none.
    private func show(_ member: UInt64?) {
        field = nil
        guard let member else { return sheet = .members }
        router.push(PaneRef(address: ref.address, pane: member))
    }

    private func menu(_ item: ChatItem, _ room: GroupRoom) -> UIMenu? {
        let row = item.id.row
        switch item.body {
        case .text, .card, .line(.group(.mine)), .line(.group(.head)), .line(.group(.changed)),
            .line(.group(.undelivered)):
            break
        case .line: return nil
        }
        guard let id = UInt64(row), let text = room.group.text(row: id) else { return nil }
        let reply = UIAction(
            title: localized("Reply"), image: UIImage(systemName: "arrowshape.turn.up.left")
        ) { _ in
            room.reply(to: row)
            field = .message
        }
        // One of images alone has nothing to copy.
        return UIMenu(
            children: [reply]
                + (text.allSatisfy(\.isWhitespace)
                    ? []
                    : [
                        .copies { UIPasteboard.general.string = text },
                        .selects { sheet = .text(row) },
                    ]))
    }

    /// Nobody has written here yet: the Members, large.
    private func crew(_ room: GroupRoom) -> some View {
        VStack(spacing: 22) {
            Text(verbatim: pane.name).font(.title2.bold()).multilineTextAlignment(.center)
            let members = room.members
            VStack(spacing: 18) {
                ForEach(Array(stride(from: 0, to: members.count, by: 4)), id: \.self) { first in
                    HStack(alignment: .top, spacing: 14) {
                        ForEach(members[first..<min(first + 4, members.count)], id: \.pane) {
                            face($0)
                        }
                    }
                }
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(.rect)
        .onTapGesture { field = nil }
    }

    private func face(_ member: GroupMember) -> some View {
        Button {
            show(member.pane)
        } label: {
            VStack(spacing: 7) {
                AgentAvatar(
                    kind: member.kind, status: member.shown, side: 46,
                    surface: Color(.systemGroupedBackground))
                Text(verbatim: member.name).font(.footnote).lineLimit(1)
            }
            .frame(width: 64)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("crew-\(member.name)")
    }

    /// The Server shows it no more, or never did.
    @ViewBuilder
    private func ended(_ room: GroupRoom, fills: Bool) -> some View {
        let title = localized("This group chat can no longer be shown")
        let why =
            switch room.now?.ended {
            case .failed(let reason)?: reason
            default: localized("Update Condr on \(device.label) first")
            }
        if fills {
            ContentUnavailableView {
                Label(title, systemImage: "person.2")
            } description: {
                Text(verbatim: why)
            } actions: {
                PrimaryButton("Retry") { session.enterAgain(ref) }
            }
            .accessibilityIdentifier("trouble")
        } else {
            Notice(title: title, detail: why, tint: .red, action: "Retry") {
                session.enterAgain(ref)
            }
            .accessibilityIdentifier("trouble")
        }
    }

    // MARK: The top

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            Button {
                show(nil)
            } label: {
                GroupTitle(
                    name: pane.name, now: room?.now, failed: pane.agent?.status == .error)
            }
            .buttonStyle(.plain)
            .disabled(room?.now == nil)
            .accessibilityIdentifier("groupTitle")
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button("Close Group Chat", systemImage: "xmark", role: .destructive) {
                    closing = true
                }
            } label: {
                Image(systemName: "ellipsis")
            }
            .asksToClose(ref, pane, asking: $closing, members: room?.members)
        }
    }
}

/// The Members' marks, the Team's name, and below it how the group is.
private struct GroupTitle: View {
    let name: String
    let now: GroupNow?
    let failed: Bool

    var body: some View {
        HStack(spacing: 9) {
            if let now { Faces(kinds: now.members.map(\.kind)) }
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: name).font(.subheadline.weight(.semibold)).lineLimit(1)
                HStack(spacing: 5) {
                    if now?.updating == true {
                        ProgressView().controlSize(.mini)
                        Text("Updating…")
                    } else if let (status, words) = now?.standing(failed: failed) {
                        StatusGlyph(status: status, size: 6, ripple: true)
                            // The names of who works do not say that they do.
                            .accessibilityHidden(status != .working)
                        Text(verbatim: words)
                            .fontWeight(status.needsYou ? .semibold : nil)
                            .foregroundStyle(
                                status.needsYou
                                    ? AnyShapeStyle(status.tint) : AnyShapeStyle(.secondary))
                    }
                }
                .foregroundStyle(.secondary)
                .font(.caption2.weight(.medium))
                .lineLimit(1)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The marks of a Team's Agents, side by side.
struct Faces: View {
    static let most = 3
    let kinds: [String]
    var side: CGFloat = 22

    var body: some View {
        HStack(spacing: -side * 0.16) {
            ForEach(Array(kinds.prefix(Self.most).enumerated()), id: \.offset) { _, kind in
                AgentMark(kind: kind)
                    .padding(side * 0.18)
                    .frame(width: side, height: side)
                    .background(.fill.tertiary, in: .rect(cornerRadius: side * 0.3))
            }
        }
        .accessibilityHidden(true)
    }
}
