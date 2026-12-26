import CondrKit
import SwiftUI

/// New Workspace, as on the desktop: a folder that is there, a clone, a new folder, or a
/// worktree of a repository that is open (ADR 0059, ADR 0112). Then its Chat or its terminal
/// opens, where the first message is typed.
struct NewWorkspaceSheet: View {
    enum Way { case open, clone, folder, worktree }

    let address: String
    /// New Worktree from a Workspace's menu: that repository and no other way.
    var only: WorkspaceView?

    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Preferences.self) private var preferences
    @Environment(\.dismiss) private var dismiss
    @State private var asking = Asking()
    @State private var way = Way.open
    @State private var opened = ""
    /// The folder that will hold a clone or a new one.
    @State private var parent = ""
    @State private var url = ""
    @State private var name = ""
    @State private var worktree = WorktreeDraft()
    @State private var agent: String?
    @State private var chat = false

    var body: some View {
        NavigationStack {
            Form {
                if only == nil {
                    Picker("From", selection: $way) {
                        Text("Open").tag(Way.open)
                        Text("Clone").tag(Way.clone)
                        Text("New Folder").tag(Way.folder)
                        if !repositories.isEmpty { Text("Worktree").tag(Way.worktree) }
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
                switch way {
                case .open:
                    Section { FolderRow(title: "Folder", address: address, folder: $opened) }
                case .clone:
                    Section {
                        TextField("Repository URL", text: $url)
                            .keyboardType(.URL)
                            .typedVerbatim()
                        TextField(
                            "Folder Name", text: $name, prompt: cloneName.map { Text($0) }
                        )
                        .typedVerbatim()
                        FolderRow(title: "In", address: address, folder: $parent)
                    }
                case .folder:
                    Section {
                        TextField("Folder Name", text: $name).typedVerbatim()
                        FolderRow(title: "In", address: address, folder: $parent)
                    }
                case .worktree:
                    WorktreeFields(
                        address: address, repositories: only.map { [$0] } ?? repositories,
                        draft: $worktree)
                }
                // A clone runs in the Workspace's first terminal, so no Agent can.
                if way != .clone { AgentPicker(address: address, agent: $agent, chat: $chat) }
            }
            .navigationTitle(only == nil ? "New Workspace" : "New Worktree")
            .navigationSubtitle(only?.name ?? session.device(address)?.label ?? "")
            .asks(asking, confirm: confirm, ready: ready) {
                guard let place else { return }
                let ref = try await session.createWorkspace(
                    address, place, agent: way == .clone ? nil : agent?.nonEmpty,
                    chat: way != .clone && chat)
                if way != .clone { preferences.lastAgent = agent }
                guard !Task.isCancelled else { return }
                dismiss()
                router.push(ref)
            }
        }
        .onAppear {
            guard parent.isEmpty else { return }
            parent = session.places(address).first?.path ?? ""
            worktree.repository = (only ?? repositories.first)?.id
            if only != nil { way = .worktree }
        }
    }

    private var repositories: [WorkspaceView] {
        (session.workspaces[address] ?? []).filter(\.takesWorktrees)
    }

    private var confirm: LocalizedStringKey {
        switch way {
        case .open: "Open"
        case .clone: "Clone"
        case .folder, .worktree: "Create"
        }
    }

    private var ready: Bool { place != nil && (way == .clone || agent != nil) }

    private var cloneName: String? { cloneDirectoryName(url: url) }

    /// What the fields ask for, once they are enough to ask.
    private var place: NewWorkspace? {
        let name = name.trimmingCharacters(in: .whitespaces).nonEmpty
        switch way {
        case .open:
            return opened.isEmpty ? nil : .open(path: opened)
        case .clone:
            guard let name = name ?? cloneName, !parent.isEmpty, !url.isEmpty else { return nil }
            return .clone(url: url, parent: parent, name: name)
        case .folder:
            guard let name, !parent.isEmpty else { return nil }
            return .directory(parent: parent, name: name)
        case .worktree:
            return worktree.place
        }
    }
}

/// What New Worktree asks for; the Server's own rule picks the folder and copies the
/// include files (ADR 0083).
struct WorktreeDraft {
    var repository: UInt64?
    var branch = ""
    /// The branch to start from; none is the one the repository is on.
    var start: String?
    var options: WorktreeOptions?
    var runsSetup = false

    var place: NewWorkspace? {
        guard let repository, let options, !branch.isEmpty else { return nil }
        return .worktree(
            workspace: repository, branch: branch, start: start ?? options.current,
            setup: runsSetup ? options.setup : nil)
    }
}

private struct WorktreeFields: View {
    let address: String
    let repositories: [WorkspaceView]
    @Binding var draft: WorktreeDraft
    @Environment(Session.self) private var session
    @State private var problem: String?

    var body: some View {
        Section {
            if repositories.count > 1 {
                Picker("Repository", selection: $draft.repository) {
                    ForEach(repositories) { Text($0.name).tag(Optional($0.id)) }
                }
            }
            TextField("New Branch", text: $draft.branch)
                .typedVerbatim()
                .onChange(of: draft.branch) { _, typed in
                    let clean = cleanBranchName(text: typed)
                    if clean != typed { draft.branch = clean }
                }
            if let options = draft.options {
                NavigationLink {
                    BranchList(branches: options.branches, chosen: $draft.start)
                } label: {
                    LabeledContent("Start From") {
                        if let start = draft.start ?? options.current {
                            Text(start)
                        } else {
                            Text("Current Commit")
                        }
                    }
                    .lineLimit(1)
                }
            } else if problem == nil {
                LabeledContent("Start From") { ProgressView() }
            }
        } footer: {
            if let problem { Text(problem).foregroundStyle(.red) }
        }
        .task(id: draft.repository) {
            guard let repository = draft.repository else { return }
            draft.options = nil
            draft.start = nil
            problem = nil
            do {
                let options = try await session.worktreeOptions(address, repository)
                guard !Task.isCancelled else { return }
                draft.options = options
                draft.runsSetup = options.setup != nil && options.setupApproved
            } catch {
                if !Task.isCancelled { problem = error.words }
            }
        }
        if let setup = draft.options?.setup {
            Section {
                Toggle("Run Setup", isOn: $draft.runsSetup)
                Text(setup)
                    .font(.footnote.monospaced())
                    .foregroundStyle(.secondary)
            } footer: {
                if draft.options?.setupApproved == false {
                    Text("Not approved yet; running it approves this setup for later worktrees.")
                }
            }
        }
    }
}

private struct BranchList: View {
    let branches: [String]
    @Binding var chosen: String?
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""

    var body: some View {
        List(
            branches.filter { search.isEmpty || $0.localizedCaseInsensitiveContains(search) },
            id: \.self
        ) { branch in
            Button {
                chosen = branch
                dismiss()
            } label: {
                HStack {
                    Text(branch)
                    Spacer(minLength: 0)
                    if branch == chosen { Image(systemName: "checkmark").foregroundStyle(.tint) }
                }
            }
            .foregroundStyle(.primary)
        }
        .searchable(text: $search)
        .navigationTitle("Start From")
        .navigationBarTitleDisplayMode(.inline)
    }
}

extension View {
    /// A name or path goes as it is typed.
    func typedVerbatim() -> some View {
        textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}
