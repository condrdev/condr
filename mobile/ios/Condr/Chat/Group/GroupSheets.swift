import CondrKit
import SwiftUI

/// The Members of a group chat (ADR 0120): how each is, which opens its page, and those that
/// come and go.
struct MembersSheet: View {
    let room: GroupRoom
    /// Opens a Member's page.
    let open: (UInt64) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var leaving: GroupMember?

    var body: some View {
        // A Team of four fits, with what can be done below it.
        OpensOver(half: .fraction(0.66)) {
            List {
                Section {
                    ForEach(room.members, id: \.pane) { member in
                        Button {
                            dismiss()
                            open(member.pane)
                        } label: {
                            MemberRow(member: member)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("member-\(member.name)")
                        .swipeActions { if !member.leader { remove(member) } }
                        .contextMenu { if !member.leader { remove(member) } }
                        .confirmationDialog(
                            "Remove ‘\(member.name)’?",
                            isPresented: Binding(
                                get: { leaving?.pane == member.pane },
                                set: { if !$0 { leaving = nil } }),
                            titleVisibility: .visible
                        ) {
                            Button(role: .destructive) {
                                room.act { try $0.removeMember(member: member.name) }
                            } label: {
                                Text(.removeMember)
                            }
                        } message: {
                            Text(
                                "What it is doing ends. Its conversation stays in \(member.agent)."
                            )
                        }
                    }
                }
                let roles = room.now?.roles ?? []
                if !roles.isEmpty {
                    Section {
                        Menu {
                            ForEach(roles, id: \.name) { role in
                                Button {
                                    room.act { try $0.addMember(role: role.name) }
                                } label: {
                                    Label {
                                        Text(verbatim: role.name)
                                    } icon: {
                                        AgentMarks.resource(for: role.kind).map { Image($0) }
                                    }
                                }
                            }
                        } label: {
                            Label("Add Member", systemImage: "plus")
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(.rect)
                        }
                        .foregroundStyle(.primary)
                        .accessibilityIdentifier("addMember")
                    }
                }
                if room.members.contains(where: \.isBusy) {
                    Section {
                        Button("Stop All", systemImage: "stop", role: .destructive) {
                            room.act { try $0.stop() }
                            dismiss()
                        }
                        .foregroundStyle(.red)
                        .accessibilityIdentifier("stopAll")
                    }
                }
            }
            .listSectionSpacing(.compact)
            .contentMargins(.top, 8, for: .scrollContent)
            .disabled(room.updating)
            .navigationTitle("Members")
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private func remove(_ member: GroupMember) -> some View {
        Button(
            "Remove from Group Chat", systemImage: "person.badge.minus", role: .destructive
        ) { leaving = member }
        .tint(.red)
    }
}

private struct MemberRow: View {
    let member: GroupMember

    var body: some View {
        HStack(spacing: 13) {
            AgentAvatar(
                kind: member.kind, status: member.shown, side: 34,
                surface: Color(.secondarySystemGroupedBackground))
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: member.name)
                    if member.leader {
                        Text(verbatim: "Leader").font(.footnote).foregroundStyle(.secondary)
                    }
                }
                Text(verbatim: member.says)
                    .font(.subheadline)
                    .foregroundStyle(
                        member.status.needsYou ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            if member.isBusy, let since = member.since {
                RunningTime(from: since).font(.footnote).monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold))
                .foregroundStyle(.tertiary)
        }
        .padding(.vertical, 2)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The Device's Teams, each of which a group chat can be started with in a Workspace.
struct TeamsSheet: View {
    let address: String
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Alerts.self) private var alerts
    @Environment(\.dismiss) private var dismiss
    @State private var teams: [TeamChoice]?
    @State private var problem: String?
    @State private var starting = false

    var body: some View {
        OpensOver {
            List(teams ?? [], id: \.name) { team in
                Button {
                    start(team)
                } label: {
                    HStack(spacing: 12) {
                        Faces(kinds: team.kinds, side: 28)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(verbatim: team.name).lineLimit(1)
                            (team.unfit.map { Text("Not available with \($0)") }
                                ?? Text("^[\(team.kinds.count) Member](inflect: true)"))
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold))
                            .foregroundStyle(.tertiary)
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(team.unfit != nil)
                .accessibilityIdentifier("team")
            }
            .disabled(starting)
            .overlay {
                if let problem {
                    ContentUnavailableView(problem, systemImage: "exclamationmark.triangle")
                } else if teams == nil || starting {
                    ProgressView()
                } else if teams?.isEmpty == true {
                    ContentUnavailableView("No Teams", systemImage: "person.2")
                }
            }
            .navigationTitle("New Group Chat")
            .navigationSubtitle(workspace.name)
            .navigationBarTitleDisplayMode(.inline)
        }
        .task {
            do { teams = try await session.teams(address) } catch { problem = error.words }
        }
    }

    private func start(_ team: TeamChoice) {
        starting = true
        Task {
            do {
                let ref = try await session.startGroup(address, workspace.id, team: team.name)
                dismiss()
                router.push(ref)
            } catch { alerts.report(error.words) }
            starting = false
        }
    }
}
