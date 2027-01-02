import CondrKit
import SwiftUI

/// A Pane's page: its terminal, or its Chat (ADR 0115). A Pane becomes the other in place.
struct PanePage: View {
    let ref: PaneRef
    @Environment(Session.self) private var session

    var body: some View {
        if let pane = session.pane(ref), pane.chat || pane.group, let agent = pane.agent,
            let device = session.device(ref.address), let workspace = session.workspace(of: ref)
        {
            if pane.group {
                GroupPage(ref: ref, pane: pane, device: device, workspace: workspace)
            } else {
                ChatPage(ref: ref, pane: pane, agent: agent, device: device, workspace: workspace)
            }
        } else {
            TerminalPage(ref: ref)
        }
    }
}

/// A Chat: what was said and done scrolls; what a hand does is below it. A Member's of a group
/// chat (ADR 0120) neither becomes a terminal nor closes by itself.
struct ChatPage: View {
    let ref: PaneRef
    let pane: PaneView
    let agent: AgentView
    let device: DeviceView
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var sheet: ChatPageSheet?
    @State private var adding: ChatAdding?
    @State private var closing = false
    @FocusState private var field: ChatField?
    private var isMember: Bool { pane.memberOf != nil }

    var body: some View {
        Group {
            // Another Chat's room is no room of this page.
            if let room = session.chat, room.ref == ref {
                GeometryReader { page in content(room, page.size) }
            } else {
                Color.clear
            }
        }
        .background(Color(.systemGroupedBackground))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .toolbarVisibility(.hidden, for: .tabBar)
        .overlay { HandoverVeil(ref: ref, step: pane.handover) }
        .modifier(RoomHold(ref: ref) { session.enter(ref) })
    }

    @ViewBuilder
    private func content(_ room: ChatRoom, _ size: CGSize) -> some View {
        let problem = ChatTrouble(
            room, agent: agent, folder: pane.directory ?? workspace.root, device: device.label)
        Group {
            if let problem, problem.fills {
                TroublePage(
                    trouble: problem, room: room, ref: ref, workspace: workspace, agent: agent,
                    isMember: isMember)
            } else {
                // The list is there from the start: when it came with the first message, the
                // keyboard went.
                Conversation(
                    room: room, dimmed: room.writer.editing?.row,
                    menu: { [room] in menu($0, room) },
                    line: { [room, session, name = agent.label] id, line in
                        AnyView(
                            ChatLineView(
                                id: id.row, line: line, agent: name, room: room,
                                open: { sheet = $0 }, fork: { session.fork($0) }))
                    }
                )
                .overlay {
                    if room.now == nil {
                        ProgressView()
                    } else if room.now?.empty == true, room.isEmpty {
                        empty
                    } else if room.isRestoring {
                        Restoring()
                    }
                }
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
                } else if let problem, !problem.fills {
                    TroubleCard(
                        trouble: problem, room: room, ref: ref, workspace: workspace, agent: agent)
                }
                if problem?.fills != true { dock(room, most: size.height * 0.42) }
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 6)
            .animation(.snappy(duration: 0.25), value: room.folded)
        }
        .onChange(of: size.width, initial: true) { lay(room, size) }
        .onChange(of: typeSize) { lay(room, size) }
        .onChange(of: field) { room.typing = field != nil }
        .modifier(AddsToMessage(writer: room.writer, adding: $adding))
        .sheet(item: $sheet) { sheet in
            if sheet == .agent {
                AgentSheet(ref: ref, room: room, agent: agent, fixed: isMember)
            } else {
                ChatSheetView(sheet: sheet, room: room, agent: agent.label)
            }
        }
    }

    private func lay(_ room: ChatRoom, _ size: CGSize) {
        guard size.width > 0 else { return }
        room.lay(ChatStyle(width: size.width, category: UIContentSizeCategory(typeSize)))
    }

    /// For what someone wrote, unless it is on its way.
    private func menu(_ item: ChatItem, _ room: ChatRoom) -> UIMenu? {
        let row = item.id.row
        let more: UIAction?
        switch item.body {
        case .text, .card: more = room.forks.contains(row) ? fork(row) : nil
        case .line(.row(.message(_, let parts, _, _, _, _, false, let editing), _)):
            more = editing != .no && room.takesMessages ? edit(room, row, parts, editing) : nil
        case .line: return nil
        }
        let always: [UIAction] = [
            .copies { room.copy(row) }, .selects { sheet = .text(row) },
        ]
        return UIMenu(children: always + [more].compactMap(\.self))
    }

    private func edit(
        _ room: ChatRoom, _ row: String, _ parts: [ChatPart], _ editing: ChatEditing
    ) -> UIAction {
        let compacted = editing == .compacted
        return UIAction(
            title: localized("Edit"),
            subtitle: compacted
                ? localized("The conversation was compacted after this message. Fork it instead.")
                : nil,
            image: UIImage(systemName: "pencil"), attributes: compacted ? .disabled : []
        ) { _ in room.writer.edit(row, parts) }
    }

    private func fork(_ row: String) -> UIAction {
        UIAction(
            title: localized("Fork from Here"),
            image: UIImage(systemName: "arrow.triangle.branch")
        ) { _ in session.fork(row) }
    }

    private var empty: some View {
        VStack(spacing: 8) {
            Text("Start a chat with \(isMember ? pane.name : agent.label)")
                .font(.title2.bold())
                .multilineTextAlignment(.center)
            Label(pane.directory ?? workspace.root, systemImage: "folder")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.head)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(.rect)
        .onTapGesture { field = nil }
        .accessibilityElement(children: .combine)
    }

    // MARK: The bottom

    @ViewBuilder
    private func dock(_ room: ChatRoom, most: CGFloat) -> some View {
        // A message that is edited goes before what the Agent asks, which it takes along.
        let request = room.writer.goesBack ? nil : room.requests.first
        let folded = request.map { room.folded.contains($0.id) } == true
        let asked = request != nil && !folded
        let queued =
            !room.queue.messages.isEmpty || room.writer.sending.contains(where: \.late)
        if let now = room.now,
            !(now.todo.isEmpty && now.subagents.isEmpty && now.background.isEmpty)
        {
            NowTags(
                todo: now.todo, subagents: now.subagents.count, background: now.background.count
            ) { sheet = .now }
        }
        if queued {
            QueueCard(
                // A Request needs the room more.
                most: asked ? 1 : 3, room: room, agent: agent.label)
        }
        if let request {
            if folded {
                RequestBar(
                    symbol: request.symbol, title: request.title(agent.label),
                    brief: request.brief, behind: room.requests.count - 1
                ) {
                    field = nil
                    room.folded.remove(request.id)
                }
            } else {
                RequestCard(
                    request: request, behind: room.requests.count - 1, room: room,
                    agent: agent.label, most: queued ? most - 70 : most, field: $field
                ) {
                    room.folded.insert(request.id)
                }
                // The next one begins anew, and takes no tap meant for this.
                .id(request.id)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        // One place for it whatever stands above, so that what is typed goes on.
        if !asked, room.takesMessages {
            ChatComposer(
                room: room, writer: room.writer, agent: agent, field: $field, adding: $adding,
                member: isMember ? pane.name : nil
            ) { sheet = $0 }
        }
    }

    // MARK: The top

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            PaneTitle(
                pane: pane, agent: agent, workspace: workspace, device: device,
                updating: session.chat?.ref == ref && session.chat?.now?.updating == true,
                group: pane.memberOf.map { group in
                    session.pane(PaneRef(address: ref.address, pane: group))?.name ?? ""
                })
        }
        if !isMember { ToolbarItem(placement: .topBarTrailing) { more } }
    }

    private var more: some View {
        Menu {
            if session.chat?.ref == ref, session.chat?.now?.handsOver == true {
                Button("Continue in Terminal", systemImage: "terminal") {
                    session.change(ref, toChat: false)
                }
            }
            Button("Close Chat", systemImage: "xmark", role: .destructive) {
                if pane.runsAgent { closing = true } else { session.closeTerminal(ref) }
            }
        } label: {
            Image(systemName: "ellipsis")
        }
        .asksToClose(ref, pane, asking: $closing)
        .asksToHandOver(ref)
    }
}

extension UIAction {
    /// What can be done with every message.
    static func copies(_ copy: @escaping () -> Void) -> UIAction {
        UIAction(title: localized("Copy"), image: UIImage(systemName: "doc.on.doc")) { _ in copy() }
    }

    static func selects(_ open: @escaping () -> Void) -> UIAction {
        UIAction(title: localized("Select Text"), image: UIImage(systemName: "text.cursor")) {
            _ in open()
        }
    }
}

/// The list alone reads what changes as text arrives, so nothing else is drawn again for it.
struct Conversation: View {
    let room: Room
    /// The row from which on everything is dimmed.
    var dimmed: String?
    let menu: (ChatItem) -> UIMenu?
    var open: (URL) -> Void = { UIApplication.shared.open($0) }
    let line: (ChatItem.ID, ChatLine) -> AnyView
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        GeometryReader { place in
            ChatList(
                items: room.items,
                style: ChatStyle(
                    width: place.size.width, category: UIContentSizeCategory(typeSize)),
                insets: EdgeInsets(
                    top: place.safeAreaInsets.top, leading: place.safeAreaInsets.leading,
                    bottom: place.safeAreaInsets.bottom + 12,
                    trailing: place.safeAreaInsets.trailing),
                dimmed: dimmed, follow: room.follow,
                following: { room.following = $0 },
                nearTop: { room.loadEarlier() },
                menu: menu, open: open, line: line
            )
            .ignoresSafeArea()
            .accessibilityIdentifier("conversation")
        }
        .overlay(alignment: .bottomTrailing) {
            if !room.following {
                Button {
                    withAnimation { room.toEnd() }
                } label: {
                    Image(systemName: "arrow.down")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .glassEffect(.regular.interactive(), in: .circle)
                        // A tap that just misses it is not meant for the row behind. Room of
                        // its own, since iOS 26 takes none outside a glass button.
                        .padding(12)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .transition(.scale.combined(with: .opacity))
                .accessibilityLabel("Go to the end")
                .accessibilityIdentifier("toEnd")
            }
        }
        .animation(.snappy, value: room.following)
    }
}

/// The conversation is on its way: said only once it takes a while, or it would flash.
private struct Restoring: View {
    @State private var late = false

    var body: some View {
        HStack(spacing: 8) {
            ProgressView()
            Text("Restoring conversation")
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
        .opacity(late ? 1 : 0)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("restoring")
        .allowsHitTesting(false)
        .task {
            try? await Task.sleep(for: .milliseconds(200))
            late = true
        }
    }
}

// MARK: - What is wrong with the whole Chat

/// Why a Chat does not go on, and what can be done about it.
struct ChatTrouble {
    enum Kind: Equatable {
        case trust, notInstalled, notSignedIn, tooOld, held(UInt64?), gone, startFailed
        case handoverFailed, notLoaded
    }

    let kind: Kind
    let title: String
    let detail: String?
    /// It takes the page, there being nothing to read or nothing that could be written.
    let fills: Bool

    init?(_ room: ChatRoom, agent: AgentView, folder: String, device: String) {
        let empty = room.isEmpty
        if let ended = room.now?.ended {
            (kind, title) = (.notLoaded, localized("This chat could not be loaded"))
            detail =
                switch ended {
                case .unsupported: localized("Update Condr on \(device) first")
                case .failed(let reason): reason
                }
            fills = empty
            return
        }
        guard
            case .problem(let problem, let message, let needed, let found, let pane, let page, _) =
                room.now?.phase
        else { return nil }
        let name = agent.label
        var said = message.nonEmpty
        switch problem {
        case .folderNotTrusted:
            (kind, title) = (.trust, localized("Trust this folder?"))
            said = folder
        case .notInstalled: (kind, title) = (.notInstalled, localized("\(name) is not installed"))
        case .notSignedIn: (kind, title) = (.notSignedIn, localized("\(name) is not signed in"))
        case .tooOld:
            kind = .tooOld
            title =
                needed.map { localized("\(name) \($0) or later is needed") }
                ?? localized("\(name) is too old")
            said = found.map { localized("Installed: \($0)") } ?? said
        case .heldElsewhere:
            kind = .held(pane)
            title =
                pane == nil
                ? localized("This conversation is open in another terminal")
                : localized("This conversation is open in another Pane")
        case .conversationGone:
            (kind, title) = (.gone, localized("This conversation no longer exists"))
        case .startFailed, .handoverFailed:
            kind = problem == .handoverFailed ? .handoverFailed : .startFailed
            title = localized("\(name) did not start")
        }
        detail = said
        fills = page || empty
    }
}

/// What can be done about it, on a page or on a card.
private struct TroubleActions {
    let trouble: ChatTrouble
    let room: ChatRoom
    let ref: PaneRef
    let workspace: WorkspaceView
    let agent: AgentView
    let session: Session
    let router: Router

    var title: LocalizedStringKey {
        switch trouble.kind {
        case .trust: "Trust"
        case .held(let pane?) where pane != ref.pane: "Go to That Pane"
        case .gone: "Start New Conversation"
        default: "Retry"
        }
    }

    func perform() {
        switch trouble.kind {
        case .trust: room.act { try $0.trustFolder() }
        case .held(let pane?) where pane != ref.pane:
            router.open(PaneRef(address: ref.address, pane: pane))
        // What `/clear` does, which Condr carries out for every Agent.
        case .gone: room.act { _ = try $0.send(parts: [.text(text: "/clear")], steer: false) }
        case .notLoaded: session.enterAgain(ref)
        default: room.goOn()
        }
    }

    /// The way past what only a terminal can mend; the Agent asks to sign in in its own.
    var terminal: Bool {
        switch trouble.kind {
        case .notInstalled, .notSignedIn, .tooOld: true
        default: false
        }
    }

    func openTerminal(_ alerts: Alerts) {
        Task {
            do {
                router.push(
                    try await session.createTerminal(
                        ref.address, workspace.id,
                        agent: trouble.kind == .notSignedIn ? agent.kind : nil))
            } catch { alerts.report(error.words) }
        }
    }
}

struct TroublePage: View {
    let trouble: ChatTrouble
    let room: ChatRoom
    let ref: PaneRef
    let workspace: WorkspaceView
    let agent: AgentView
    /// It neither closes by itself nor goes to another Agent.
    var isMember = false
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Alerts.self) private var alerts

    var body: some View {
        let actions = TroubleActions(
            trouble: trouble, room: room, ref: ref, workspace: workspace, agent: agent,
            session: session, router: router)
        ScrollView {
            VStack(spacing: 14) {
                AgentMark(kind: agent.kind).frame(width: 40, height: 40)
                Text(verbatim: trouble.title).font(.title2.bold())
                if let detail = trouble.detail {
                    Text(verbatim: detail)
                        .font(.system(.subheadline, design: .monospaced))
                        .foregroundStyle(trouble.kind == .trust ? .primary : .secondary)
                        .textSelection(.enabled)
                }
                if trouble.kind == .trust {
                    Text("Its hooks and MCP servers will run without asking.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                VStack(spacing: 10) {
                    PrimaryButton(actions.title) { actions.perform() }
                        .disabled(room.updating)
                    if trouble.kind == .trust {
                        if !isMember { Button("Don’t Trust") { session.closeTerminal(ref) } }
                    } else if actions.terminal {
                        Button("Open Terminal") { actions.openTerminal(alerts) }
                    } else if trouble.kind == .handoverFailed {
                        Button("Go Back to Terminal") { session.change(ref, toChat: false) }
                    }
                    // Another Agent may know the folder, or be here.
                    if room.now?.empty == true, !isMember {
                        AgentMenu(ref: ref, room: room, agent: agent)
                    }
                }
                .padding(.top, 14)
                .frame(maxWidth: 320)
            }
            .multilineTextAlignment(.center)
            .padding(32)
            .frame(maxWidth: .infinity)
            .containerRelativeFrame(.vertical) { tall, _ in tall }
        }
        .scrollBounceBehavior(.basedOnSize)
        .accessibilityIdentifier("trouble")
    }
}

private struct TroubleCard: View {
    let trouble: ChatTrouble
    let room: ChatRoom
    let ref: PaneRef
    let workspace: WorkspaceView
    let agent: AgentView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router

    var body: some View {
        let actions = TroubleActions(
            trouble: trouble, room: room, ref: ref, workspace: workspace, agent: agent,
            session: session, router: router)
        Notice(
            title: trouble.title, detail: trouble.detail, tint: .red, action: actions.title,
            back: trouble.kind == .handoverFailed
                ? ("Go Back to Terminal", { session.change(ref, toChat: false) }) : nil
        ) { actions.perform() }
        .accessibilityIdentifier("trouble")
    }
}

/// Has what is open in `ref` for as long as its page is on screen. One that is swiped off it
/// uncovers it before it is gone, and may stay.
struct RoomHold: ViewModifier {
    let ref: PaneRef
    let enter: () -> Void
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router

    func body(content: Content) -> some View {
        content
            .onAppear { if router.shows(ref) { enter() } }
            .onChange(of: router.shows(ref)) { _, shows in if shows { enter() } }
            .onDisappear { session.leave(ref) }
    }
}
