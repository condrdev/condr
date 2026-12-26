import CondrKit
import SwiftUI

/// A Pane's page: its terminal, or its Chat (ADR 0115). A Pane becomes the other in place.
struct PanePage: View {
    let ref: PaneRef
    @Environment(Session.self) private var session

    var body: some View {
        if let pane = session.pane(ref), pane.chat, let agent = pane.agent,
            let device = session.device(ref.address), let workspace = session.workspace(of: ref)
        {
            ChatPage(ref: ref, pane: pane, agent: agent, device: device, workspace: workspace)
        } else {
            TerminalPage(ref: ref)
        }
    }
}

/// A Chat: only messages, answers and changed files scroll; what a hand does is below them.
struct ChatPage: View {
    let ref: PaneRef
    let pane: PaneView
    let agent: AgentView
    let device: DeviceView
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Alerts.self) private var alerts
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var writer: ChatWriter?
    @State private var sheet: ChatPageSheet?
    @State private var folded: Set<String> = []
    @State private var closing = false
    @FocusState private var writing: Bool

    var body: some View {
        Group {
            // Another Chat's room is no room of this page.
            if let room = session.chat, room.ref == ref, let writer {
                GeometryReader { page in content(room, writer, page.size) }
            } else {
                Color.clear
            }
        }
        .background(Color(.systemGroupedBackground))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .toolbarVisibility(.hidden, for: .tabBar)
        .overlay { SwitchVeil(ref: ref, step: pane.switching) }
        .onAppear {
            guard let room = session.enter(ref) else { return }
            if writer == nil { writer = ChatWriter(room, drafts: session.drafts, alerts: alerts) }
        }
        .onDisappear { session.leave(ref) }
    }

    @ViewBuilder
    private func content(_ room: ChatRoom, _ writer: ChatWriter, _ size: CGSize) -> some View {
        let problem = ChatTrouble(
            room, agent: agent, folder: pane.directory ?? workspace.root, device: device.label)
        Group {
            if let problem, problem.fills {
                TroublePage(
                    trouble: problem, room: room, ref: ref, workspace: workspace, agent: agent)
            } else {
                // The list is there from the start: when it came with the first message, the
                // keyboard went.
                Conversation(room: room, agent: agent.label) { sheet = $0 }
                    .overlay {
                        if room.now == nil {
                            ProgressView()
                        } else if room.now?.empty == true, room.isEmpty {
                            empty
                        }
                    }
            }
        }
        .safeAreaBar(edge: .bottom) {
            VStack(spacing: 8) {
                NoticeToast()
                ErrorToast()
                    .padding(.horizontal, -12)
                if problem?.fills != true {
                    dock(room, writer, problem, most: size.height * 0.42)
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 6)
            .animation(.snappy(duration: 0.25), value: folded)
        }
        .onChange(of: size.width, initial: true) { lay(room, size) }
        .onChange(of: typeSize) { lay(room, size) }
        .onChange(of: room.requests.map(\.id)) { was, now in
            // One that comes while a message is being written waits on a bar.
            if writing, !writer.isEmpty { folded.formUnion(Set(now).subtracting(was)) }
            folded.formIntersection(now)
        }
        .sheet(item: $sheet) { sheet in
            if sheet == .agent {
                AgentSheet(ref: ref, room: room, agent: agent)
            } else {
                ChatSheetView(sheet: sheet, room: room, agent: agent.label)
            }
        }
    }

    private func lay(_ room: ChatRoom, _ size: CGSize) {
        guard size.width > 0 else { return }
        room.lay(ChatStyle(width: size.width, category: UIContentSizeCategory(typeSize)))
    }

    private var empty: some View {
        VStack(spacing: 8) {
            Text("Start a chat with \(agent.label)")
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
        .onTapGesture { writing = false }
        .accessibilityElement(children: .combine)
    }

    // MARK: The bottom

    @ViewBuilder
    private func dock(
        _ room: ChatRoom, _ writer: ChatWriter, _ problem: ChatTrouble?, most: CGFloat
    ) -> some View {
        if case .failed(let reason) = device.status {
            Notice(
                title: localized("Can't reach \(device.label)"), detail: reason, tint: .red,
                action: "Try Again"
            ) { session.resume() }
        } else if let problem {
            TroubleCard(trouble: problem, room: room, ref: ref, workspace: workspace, agent: agent)
        }
        if let now = room.now, let turn = now.turn, room.requests.isEmpty {
            PresentStep(turn: turn, todo: now.todo, subagents: now.subagents.count) {
                sheet = .steps(turn.id)
            }
        }
        if let request = room.requests.first {
            if folded.contains(request.id) {
                if !room.queue.messages.isEmpty {
                    QueueCard(room: room, writer: writer, agent: agent.label)
                }
                RequestBar(request: request, agent: agent.label) {
                    writing = false
                    folded.remove(request.id)
                }
                composer(room, writer)
            } else {
                RequestCard(
                    request: request, behind: room.requests.count - 1, room: room,
                    agent: agent.label, most: most
                ) { folded.insert(request.id) }
                // The next one begins anew, and takes no tap meant for this.
                .id(request.id)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        } else {
            if !room.queue.messages.isEmpty {
                QueueCard(room: room, writer: writer, agent: agent.label)
            }
            composer(room, writer)
        }
    }

    private func composer(_ room: ChatRoom, _ writer: ChatWriter) -> some View {
        ChatComposer(room: room, writer: writer, agent: agent, focused: $writing) { sheet = $0 }
    }

    // MARK: The top

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            HStack(spacing: 9) {
                AgentMark(kind: agent.kind).frame(width: 17, height: 17)
                VStack(alignment: .leading, spacing: 1) {
                    Text(pane.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                    HStack(spacing: 5) {
                        if session.chat?.ref == ref, session.chat?.now?.updating == true {
                            ProgressView().controlSize(.mini)
                            Text("Updating…")
                        } else {
                            StatusGlyph(status: agent.status, size: 6, ripple: true)
                            if agent.status.needsYou {
                                Text(agent.status.title).fontWeight(.semibold)
                                    .foregroundStyle(agent.status.tint)
                            } else {
                                Text(agent.status.title)
                            }
                            Text("·").foregroundStyle(.tertiary)
                            Text(place(workspace.name, device.label))
                        }
                    }
                    .foregroundStyle(.secondary)
                    .font(.caption2.weight(.medium))
                    .lineLimit(1)
                }
            }
            .accessibilityElement(children: .combine)
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if session.chat?.ref == ref, session.chat?.now?.switches == true {
                    Button("Switch to Terminal", systemImage: "terminal") {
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
            .asksToSwitch(ref)
        }
    }
}

/// The list alone reads what changes as text arrives, so nothing else is drawn again for it.
private struct Conversation: View {
    let room: ChatRoom
    let agent: String
    let open: (ChatPageSheet) -> Void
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
                follow: room.follow, following: { room.following = $0 },
                nearTop: { room.loadEarlier() },
                menu: menu,
                line: { [room, agent, open] id, line in
                    AnyView(
                        ChatLineView(id: id.row, line: line, agent: agent, room: room, open: open))
                }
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
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .padding(12)
                .transition(.scale.combined(with: .opacity))
                .accessibilityLabel("Go to the end")
                .accessibilityIdentifier("toEnd")
            }
        }
        .animation(.snappy, value: room.following)
    }

    /// Copy and Select Text, for what someone wrote.
    private func menu(_ item: ChatItem) -> UIMenu? {
        let row = item.id.row
        switch item.body {
        case .text, .card, .line(.row(.message)): break
        case .line: return nil
        }
        return UIMenu(children: [
            UIAction(title: localized("Copy"), image: UIImage(systemName: "doc.on.doc")) { _ in
                room.copy(row)
            },
            UIAction(title: localized("Select Text"), image: UIImage(systemName: "text.cursor")) {
                _ in open(.text(row))
            },
        ])
    }
}

// MARK: - What is wrong with the whole Chat

/// Why a Chat does not go on, and what can be done about it.
struct ChatTrouble {
    enum Kind: Equatable {
        case trust, notInstalled, notSignedIn, tooOld, held(UInt64?), gone, startFailed
        case switchFailed, notLoaded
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
            case .problem(let problem, let message, let needed, let found, let pane, _, _) =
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
        case .startFailed, .switchFailed:
            kind = problem == .switchFailed ? .switchFailed : .startFailed
            title = localized("\(name) did not start")
        }
        detail = said
        fills =
            switch kind {
            case .trust, .notInstalled, .notSignedIn, .tooOld: true
            default: empty
            }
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
                        .disabled(room.now?.updating == true)
                    if trouble.kind == .trust {
                        Button("Don’t Trust") { session.closeTerminal(ref) }
                    } else if actions.terminal {
                        Button("Open Terminal") { actions.openTerminal(alerts) }
                    } else if trouble.kind == .switchFailed {
                        Button("Switch Back to Terminal") { session.change(ref, toChat: false) }
                    }
                    // Another Agent may know the folder, or be here.
                    if room.now?.empty == true { AgentMenu(ref: ref, room: room, agent: agent) }
                }
                .padding(.top, 14)
                .frame(maxWidth: 320)
            }
            .multilineTextAlignment(.center)
            .padding(32)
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
            back: trouble.kind == .switchFailed
                ? ("Switch Back to Terminal", { session.change(ref, toChat: false) }) : nil
        ) { actions.perform() }
        .accessibilityIdentifier("trouble")
    }
}
