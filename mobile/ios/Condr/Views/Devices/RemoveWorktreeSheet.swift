import CondrKit
import SwiftUI

/// Remove Worktree: everything that goes with it first, then one red button (ADR 0085).
struct RemoveWorktreeSheet: View {
    let address: String
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(\.dismiss) private var dismiss
    @State private var asking = Asking()
    @State private var removal: WorktreeRemoval?
    @State private var problem: String?
    @State private var deleteBranch = false
    @State private var teardownFailed = false

    var body: some View {
        NavigationStack {
            Form {
                if let removal {
                    losses(removal)
                } else if let problem {
                    Text(problem).foregroundStyle(.red)
                } else {
                    ProgressView().frame(maxWidth: .infinity)
                }
            }
            .navigationTitle("Remove Worktree")
            .navigationSubtitle(workspace.name)
            .asks(
                asking, confirm: (removal?.changeCount ?? 0) > 0 ? "Remove Anyway" : "Remove",
                role: .destructive, ready: removal != nil
            ) { try await remove(skipTeardown: false) }
        }
        .task {
            guard removal == nil else { return }
            do {
                let removal = try await session.worktreeRemoval(address, workspace.id)
                deleteBranch = removal.unmerged == 0
                self.removal = removal
            } catch {
                problem = error.words
            }
        }
    }

    @ViewBuilder
    private func losses(_ removal: WorktreeRemoval) -> some View {
        let agents = workspace.panes.filter(\.runsAgent).count
        Section {
            Label(removal.folder, systemImage: "folder")
                .font(.footnote.monospaced())
            if agents > 0 {
                Label(
                    "^[\(agents) running agent](inflect: true) will be stopped",
                    systemImage: "stop.circle")
            }
        }
        if removal.changeCount > 0 {
            Section("^[\(Int(removal.changeCount)) uncommitted file](inflect: true) will be lost") {
                ForEach(removal.changes, id: \.self) {
                    Text($0).font(.footnote.monospaced())
                }
                let more = Int(removal.changeCount) - removal.changes.count
                if more > 0 { Text("And \(more) more").foregroundStyle(.secondary) }
            }
        }
        if let branch = removal.branch {
            Section {
                Toggle(isOn: $deleteBranch) {
                    Text("Delete Branch")
                    Text(branch).font(.footnote.monospaced())
                }
            } footer: {
                if let unmerged = removal.unmerged, unmerged > 0 {
                    Text("^[\(Int(unmerged)) commit](inflect: true) on no other branch.")
                } else if removal.unmerged == nil {
                    Text("Its commits could not be compared with another branch.")
                }
            }
        }
        if let teardown = removal.teardown {
            Section {
                Text(teardown).font(.footnote.monospaced())
                if teardownFailed {
                    Button("Remove Without the Teardown", role: .destructive) {
                        asking.run { try await remove(skipTeardown: true) }
                    }
                }
            } header: {
                Text("Teardown")
            } footer: {
                if !removal.teardownApproved {
                    Text("It has not run before; removing approves it.")
                }
            }
        }
    }

    private func remove(skipTeardown: Bool) async throws {
        guard let removal else { return }
        do {
            try await session.removeWorktree(
                address, workspace.id, shown: removal, deleteBranch: deleteBranch,
                skipTeardown: skipTeardown)
        } catch {
            if case .TeardownFailed = error as? MobileError { teardownFailed = true }
            throw error
        }
        if !Task.isCancelled { dismiss() }
    }
}
