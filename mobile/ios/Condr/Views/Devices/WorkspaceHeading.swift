import CondrKit
import SwiftUI

/// The sheets a Device's page opens to change its Workspaces (ADR 0112).
enum WorkspaceSheet: Hashable, Identifiable {
    case newWorkspace
    case newWorktree(WorkspaceView)
    case newTerminal(WorkspaceView)
    case pastConversations(WorkspaceView)
    case removeWorktree(WorkspaceView)

    var id: Self { self }
}

/// A Workspace's name over its terminals, which is the menu of what can be done to it. A
/// `contextMenu` does not open on a List's section header.
struct WorkspaceHeading: View {
    let address: String
    let workspace: WorkspaceView
    let present: (WorkspaceSheet) -> Void
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Preferences.self) private var preferences
    @Environment(Alerts.self) private var alerts
    @State private var opening = false
    @State private var renaming = false
    @State private var newName = ""
    @State private var closing = false

    var body: some View {
        Menu {
            actions
        } label: {
            HStack(spacing: 9) {
                WorkspaceAvatar(name: workspace.name, side: 22)
                Text(workspace.name)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                if workspace.pinned {
                    Image(systemName: "pin.fill")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "ellipsis")
                    .font(.body.weight(.medium))
                    .foregroundStyle(.secondary)
                    .frame(width: 44, height: 44)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(workspace.name) Actions")
        .accessibilityValue(workspace.pinned ? "Pinned" : "")
        .alert("Rename \(workspace.name)", isPresented: $renaming) {
            TextField("Name", text: $newName)
            Button("Rename") {
                session.renameWorkspace(address, workspace.id, to: newName)
            }
            .disabled(newName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog(
            "Close \(workspace.name)?", isPresented: $closing, titleVisibility: .visible
        ) {
            Button("Close Workspace", role: .destructive) {
                session.closeWorkspace(address, workspace.id)
            }
        } message: {
            Text("The workspace terminals will be stopped. Files on disk are not deleted.")
        }
        .textCase(nil)
    }

    private func newChat() {
        opening = true
        Task {
            do {
                router.push(
                    try await session.createChat(
                        address, workspace.id, preferring: preferences.lastAgent))
            } catch { alerts.report(error.words) }
            opening = false
        }
    }

    @ViewBuilder
    private var actions: some View {
        // A Device whose Condr has no Chats says so where they would be opened.
        let device = session.device(address)
        let old = device?.chats == true ? nil : device?.label
        Section {
            Button {
                newChat()
            } label: {
                Label("New Chat", systemImage: "bubble")
                if let old { Text("Update Condr on \(old) first") }
            }
            .disabled(old != nil || opening)
            Button("New Terminal", systemImage: "terminal") { present(.newTerminal(workspace)) }
            if workspace.takesWorktrees {
                Button("New Worktree", systemImage: "arrow.triangle.branch") {
                    present(.newWorktree(workspace))
                }
            }
            Button {
                present(.pastConversations(workspace))
            } label: {
                Label("Past Conversations", systemImage: "clock.arrow.circlepath")
                if let old { Text("Update Condr on \(old) first") }
            }
            .disabled(old != nil)
        }
        Section {
            Button("Rename", systemImage: "pencil") {
                newName = workspace.name
                renaming = true
            }
            Button(
                workspace.pinned ? "Unpin" : "Pin",
                systemImage: workspace.pinned ? "pin.slash" : "pin"
            ) {
                session.pinWorkspace(address, workspace.id, !workspace.pinned)
            }
        }
        Section {
            Button("Close Workspace", systemImage: "xmark", role: .destructive) { closing = true }
            if workspace.managedWorktree {
                Button("Remove Worktree", systemImage: "trash", role: .destructive) {
                    present(.removeWorktree(workspace))
                }
            }
        }
    }
}

/// A Device's Workspaces alone, to drag into the order every Client shows. The pinned ones
/// stay first (ADR 0103).
struct WorkspaceOrder: View {
    let address: String
    @Environment(Session.self) private var session

    var body: some View {
        let workspaces = session.workspaces[address] ?? []
        let pinned = workspaces.prefix { $0.pinned }
        List {
            if !pinned.isEmpty {
                Section("Pinned") { rows(pinned) }
            }
            Section { rows(workspaces.dropFirst(pinned.count)) }
        }
        .environment(\.editMode, .constant(.active))
    }

    private func rows(_ part: ArraySlice<WorkspaceView>) -> some View {
        ForEach(part) { workspace in
            HStack(spacing: 12) {
                WorkspaceAvatar(name: workspace.name, side: 28)
                Text(workspace.name).lineLimit(1)
            }
        }
        .onMove { from, to in
            guard let source = from.first else { return }
            session.moveWorkspace(
                address, part[part.startIndex + source].id,
                to: part.startIndex + (to > source ? to - 1 : to))
        }
    }
}

extension View {
    /// Asks before a terminal closes with its Agent; `closeTerminal` raises it.
    func asksToClose(_ ref: PaneRef, _ pane: PaneView, asking: Binding<Bool>) -> some View {
        modifier(ClosingTerminal(ref: ref, pane: pane, asking: asking))
    }
}

extension PaneView {
    /// Closing it stops an Agent. A Chat with no message yet loses nothing.
    var runsAgent: Bool { agent != nil && !exited && !empty }
}

private struct ClosingTerminal: ViewModifier {
    let ref: PaneRef
    let pane: PaneView
    @Binding var asking: Bool
    @Environment(Session.self) private var session

    func body(content: Content) -> some View {
        content.confirmationDialog(
            "Close \(pane.name)?", isPresented: $asking, titleVisibility: .visible
        ) {
            Button(pane.chat ? "Close Chat" : "Close Terminal", role: .destructive) {
                session.closeTerminal(ref)
            }
        } message: {
            if let agent = pane.agent {
                Text("\(agent.label) will be stopped.")
            } else {
                Text("Its program will be stopped.")
            }
        }
    }
}
