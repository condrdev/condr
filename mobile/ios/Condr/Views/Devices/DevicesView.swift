import CondrKit
import SwiftUI

/// Every paired Device and, inside one, its Workspaces and Panes (ADR 0041), which are made,
/// put in order and closed there (ADR 0112).
struct DevicesView: View {
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router

    var body: some View {
        @Bindable var router = router
        NavigationStack(path: $router.devicesPath) {
            List {
                Section {
                    ForEach(session.devices) { device in
                        NavigationLink(value: DeviceRoute.device(device.address)) {
                            DeviceRow(device: device)
                        }
                    }
                }
                Section {
                    Button {
                        router.pairingAnother = true
                    } label: {
                        Label("Pair a Computer", systemImage: "qrcode.viewfinder")
                    }
                }
            }
            .navigationTitle("Devices")
            .navigationDestination(for: DeviceRoute.self) { route in
                switch route {
                case .device(let address): DeviceScreen(address: address)
                case .pane(let ref): PanePage(ref: ref)
                }
            }
        }
    }
}

/// A computer drawn as its own score: its Agents' bars on a tile, so the Devices list
/// speaks the first screen's language and green or red never stand for a connection. A
/// computer it can't reach is the score's dashed placeholder.
struct DeviceTile: View {
    let device: DeviceView
    var side: CGFloat = 44
    @Environment(Session.self) private var session

    var body: some View {
        let statuses = session.agents(of: device).map(\.agent.status).byUrgency()
        RoundedRectangle(cornerRadius: side * 0.28, style: .continuous)
            .fill(.fill.tertiary)
            .overlay {
                switch device.status {
                case .connected where !statuses.isEmpty:
                    let fit = Bars.fit(
                        count: statuses.count, width: side * 0.66, widest: side * 0.13,
                        spacing: side * 0.06)
                    Bars(
                        statuses: statuses, tall: side * 0.5, widest: fit.width,
                        spacing: fit.spacing, animated: false)
                case .connected:
                    Image(systemName: "desktopcomputer")
                        .font(.system(size: side * 0.4, weight: .medium))
                        .foregroundStyle(.secondary)
                case .connecting, .suspended:
                    ProgressView().controlSize(.small)
                case .failed, .revoked:
                    Fallen(width: side * 0.6)
                        .frame(height: side * 0.5, alignment: .bottom)
                }
            }
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}

/// A computer: its score as the tile, its name, and its Agents in words.
struct DeviceRow: View {
    let device: DeviceView
    @Environment(Session.self) private var session

    var body: some View {
        HStack(spacing: 14) {
            DeviceTile(device: device)
            VStack(alignment: .leading, spacing: 2) {
                Text(device.label)
                    .font(.headline)
                    .lineLimit(1)
                status
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var status: some View {
        switch device.status {
        case .connected: agentSummary(session.agents(of: device).map(\.agent.status))
        case .connecting, .suspended: Text("Connecting…")
        case .failed: Text("Can't connect")
        case .revoked: Text("Needs pairing again")
        }
    }
}

struct DeviceScreen: View {
    let address: String
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @State private var forgetting = false
    @State private var renaming = false
    @State private var newLabel = ""
    @State private var sheet: WorkspaceSheet?
    @State private var reordering = false

    var body: some View {
        if let device = session.device(address) {
            Group {
                switch device.status {
                case .connected:
                    if reordering { WorkspaceOrder(address: address) } else { workspaces(device) }
                case .connecting, .suspended: ProgressView("Connecting to \(device.label)…")
                case .failed, .revoked: Lost(device: device)
                }
            }
            .navigationTitle(device.label)
            .sheet(item: $sheet) { sheet in
                switch sheet {
                case .newWorkspace: NewWorkspaceSheet(address: address)
                case .newWorktree(let repository):
                    NewWorkspaceSheet(address: address, only: repository)
                case .newTerminal(let workspace):
                    NewTerminalSheet(address: address, workspace: workspace)
                case .pastConversations(let workspace):
                    PastConversationsSheet(address: address, workspace: workspace)
                case .newGroup(let workspace):
                    TeamsSheet(address: address, workspace: workspace)
                case .removeWorktree(let workspace):
                    RemoveWorktreeSheet(address: address, workspace: workspace)
                }
            }
            .toolbar {
                if device.connected, reordering {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { withAnimation { reordering = false } }
                    }
                } else {
                    actions(device)
                }
            }
        } else {
            // Forgotten while this screen was up: the stack is about to drop it.
            Color.clear
        }
    }

    @ToolbarContentBuilder
    private func actions(_ device: DeviceView) -> some ToolbarContent {
        if device.connected {
            ToolbarItem(placement: .topBarTrailing) {
                Button("New Workspace", systemImage: "plus") { sheet = .newWorkspace }
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if device.connected, (session.workspaces[address] ?? []).count > 1 {
                    Button("Reorder", systemImage: "arrow.up.arrow.down") {
                        withAnimation { reordering = true }
                    }
                }
                Button("Rename…", systemImage: "pencil") {
                    newLabel = device.label
                    renaming = true
                }
                Button("Forget \(device.label)", systemImage: "trash", role: .destructive) {
                    forgetting = true
                }
            } label: {
                Image(systemName: "ellipsis")
            }
            .alert("Rename \(device.label)", isPresented: $renaming) {
                TextField("Name", text: $newLabel)
                    .textInputAutocapitalization(.words)
                Button("Rename") { session.rename(address, to: newLabel) }
                    .disabled(
                        newLabel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button("Cancel", role: .cancel) {}
            }
            // iOS 26 grows the dialog out of the view it hangs on: the button that asked.
            .confirmationDialog(
                "Forget \(device.label)?", isPresented: $forgetting,
                titleVisibility: .visible
            ) {
                Button("Forget \(device.label)", role: .destructive) {
                    session.forget(address)
                }
            } message: {
                Text(
                    "This iPhone stops connecting to it. To revoke this iPhone as well, remove it under Pair device in Condr's Settings on \(device.label)."
                )
            }
        }
    }

    private func workspaces(_ device: DeviceView) -> some View {
        let statuses = session.agents(of: device).map(\.agent.status)
        return List {
            if !statuses.isEmpty {
                // The home row's small score, grown: this computer at a glance.
                Section {
                    VStack(alignment: .leading, spacing: 12) {
                        GeometryReader { proxy in
                            let fit = Bars.fit(
                                count: statuses.count, width: proxy.size.width, widest: 16,
                                spacing: 7)
                            Bars(
                                statuses: statuses.byUrgency(), tall: proxy.size.height,
                                widest: fit.width,
                                spacing: fit.spacing)
                        }
                        .frame(height: 64)
                        agentSummary(statuses)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(.secondary)
                    }
                    .listRowBackground(Color.clear)
                    // The card a row is on, though clear, rounds what is nearer its corner off.
                    .listRowInsets(EdgeInsets(top: 14, leading: 4, bottom: 4, trailing: 4))
                    .accessibilityElement(children: .combine)
                }
            }
            ForEach(session.workspaces[device.address] ?? []) { workspace in
                Section {
                    ForEach(workspace.panes) { pane in
                        PaneRow(ref: PaneRef(address: device.address, pane: pane.id), pane: pane)
                    }
                } header: {
                    WorkspaceHeading(address: device.address, workspace: workspace) { sheet = $0 }
                }
            }
        }
        .contentMargins(.top, statuses.isEmpty ? 8 : 0, for: .scrollContent)
    }

}

/// A computer the phone gave up on, or that no longer knows it: why, and what to do.
struct Lost: View {
    let device: DeviceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router

    var body: some View {
        if case .failed(let reason) = device.status {
            unreachable(reason)
        } else {
            revoked
        }
    }

    private func unreachable(_ reason: String) -> some View {
        ContentUnavailableView {
            Gone(title: "Can't reach \(device.label)")
        } description: {
            Text(reason)
        } actions: {
            PrimaryButton("Try Again") { session.resume() }
            Button("Copy Error") { UIPasteboard.general.string = reason }
                .buttonStyle(.borderless)
        }
    }

    private var revoked: some View {
        ContentUnavailableView {
            Gone(title: "\(device.label) doesn't know this iPhone")
        } description: {
            Text(
                "It was removed under Settings › Pair device on \(device.label). Create an invite there and scan it to connect again."
            )
        } actions: {
            PrimaryButton("Pair Again") { router.pairingAnother = true }
        }
    }
}

/// The head of a computer it can't reach: the score's fallen bars over what went wrong.
struct Gone: View {
    let title: LocalizedStringKey

    var body: some View {
        VStack(spacing: 22) {
            Fallen(width: 96)
            Text(title)
                .font(.title2.bold())
                .multilineTextAlignment(.center)
        }
    }
}

/// A terminal, a Chat or a group chat, which a tap opens and a long press can close.
struct PaneRow: View {
    let ref: PaneRef
    let pane: PaneView
    @Environment(Session.self) private var session
    @State private var closing = false

    var body: some View {
        NavigationLink(value: DeviceRoute.pane(ref)) { label }
            .contextMenu {
                Button(pane.closes, systemImage: "xmark", role: .destructive) {
                    if pane.runsAgent { closing = true } else { session.closeTerminal(ref) }
                }
            }
            .asksToClose(ref, pane, asking: $closing)
    }

    private var label: some View {
        HStack(spacing: 13) {
            AgentAvatar(
                kind: pane.agent?.kind, status: pane.agent?.status, side: 32,
                surface: Color(.secondarySystemGroupedBackground))
            VStack(alignment: .leading, spacing: 1) {
                Text(pane.name)
                    .font(.body)
                    .lineLimit(1)
                Group {
                    if let agent = pane.agent {
                        agentStatusLine(agent, in: pane)
                    } else if pane.exited {
                        Text("Exited")
                    } else {
                        Text("Shell")
                    }
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            Spacer(minLength: 0)
            if pane.attention {
                Image(systemName: "bell.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Rang the bell")
            }
        }
        .padding(.vertical, 2)
    }
}

/// An Agent's state in words. The glyph carries the colour; only a wait or a failure is
/// also said in red, in bold, with what it waits for or why it halted.
func agentStatusLine(_ agent: AgentView, in pane: PaneView, kind: Bool = false) -> Text {
    // A group chat is no one Agent's, and says which of its Members work.
    let prefix = kind && !pane.group ? Text("\(agent.label) · ") : Text("")
    if agent.status.needsYou {
        let need = Text(pane.paused ? .groupPaused : agent.status.title).fontWeight(.semibold)
            .foregroundStyle(agent.status.tint)
        let on = agent.detail.map { " · \($0)" } ?? ""
        return Text("\(prefix)\(need)\(on)")
    }
    if let working = atWork(pane.atWork) { return Text(verbatim: working) }
    return Text("\(prefix)\(agent.status.title)")
}
