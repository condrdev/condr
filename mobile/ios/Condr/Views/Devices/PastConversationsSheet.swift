import CondrKit
import SwiftUI

/// What the CLIs have recorded of earlier conversations, to go on with (ADR 0115): those of a
/// Workspace's folder, or all on the Device.
struct PastConversationsSheet: View {
    let address: String
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(\.dismiss) private var dismiss
    @State private var everywhere = false
    @State private var search = ""
    @State private var found: [PastConversation] = []
    @State private var failures: [PastConversationFailure] = []
    @State private var next: String?
    @State private var problem: String?
    @State private var loading = true
    @State private var opening: String?
    /// One whose folder is gone, and whether it was to open in a terminal.
    @State private var homeless: (conversation: PastConversation, inTerminal: Bool)?
    @State private var tries = 0

    private struct Asked: Hashable {
        let everywhere: Bool
        let search: String
        let tries: Int
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Picker("Past Conversations", selection: $everywhere) {
                        Text(verbatim: workspace.name).tag(false)
                        Text("All on \(session.device(address)?.label ?? "")").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
                if let problem { failed(problem) }
                ForEach(failures, id: \.agent.kind) { failure in
                    failed(
                        localized(
                            "Could not read \(failure.agent.label)'s conversations: \(failure.message)"
                        ))
                }
                ForEach(days(of: found), id: \.title) { day in
                    Section {
                        ForEach(day.conversations, id: \.key) { row($0) }
                    } header: {
                        Text(verbatim: day.title).textCase(nil)
                    }
                }
                if next != nil {
                    ProgressView()
                        .frame(maxWidth: .infinity)
                        .listRowBackground(Color.clear)
                        .task { await more() }
                }
            }
            .listSectionSpacing(.compact)
            .overlay {
                if found.isEmpty, loading {
                    ProgressView()
                } else if found.isEmpty, problem == nil, failures.isEmpty {
                    Text("No past conversations").foregroundStyle(.secondary)
                }
            }
            .searchable(text: $search, placement: .navigationBarDrawer(displayMode: .always))
            .navigationTitle("Past Conversations")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
            .disabled(opening != nil)
            .task(id: Asked(everywhere: everywhere, search: search, tries: tries)) { await load() }
            .confirmationDialog(
                "Continue in “\(workspace.name)”?",
                isPresented: Binding(
                    get: { homeless != nil }, set: { if !$0 { homeless = nil } }),
                titleVisibility: .visible, presenting: homeless
            ) { homeless in
                Button("Continue") {
                    open(homeless.conversation, inTerminal: homeless.inTerminal, here: true)
                }
            } message: { homeless in
                Text(
                    "Its folder \(homeless.conversation.folder) no longer exists. The Agent will change the files in \(workspace.root) instead."
                )
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func failed(_ problem: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(verbatim: problem).font(.footnote).foregroundStyle(.red)
            Spacer(minLength: 8)
            Button("Retry") { tries += 1 }.font(.footnote.weight(.semibold))
        }
    }

    private func row(_ conversation: PastConversation) -> some View {
        Button {
            open(conversation, inTerminal: !conversation.agent.chat)
        } label: {
            HStack(spacing: 12) {
                AgentMark(kind: conversation.agent.kind).frame(width: 20, height: 20)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: conversation.title).lineLimit(1)
                    under(conversation).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 4)
                if opening == conversation.key {
                    ProgressView()
                } else {
                    Text(verbatim: clock(conversation.updatedAt)).font(.footnote).monospacedDigit()
                        .foregroundStyle(.secondary)
                }
            }
            .contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .contextMenu {
            if conversation.pane == nil, conversation.agent.chat {
                Button("Open in Terminal", systemImage: "terminal") {
                    open(conversation, inTerminal: true)
                }
            }
        }
        .accessibilityIdentifier("pastConversation")
    }

    /// Where it was, or that it is open or cannot go on there.
    private func under(_ conversation: PastConversation) -> Text {
        if conversation.pane != nil { return Text("Already open") }
        if conversation.folderMissing { return Text("Folder no longer exists") }
        let place = [everywhere ? conversation.folderName : nil, conversation.branch]
            .compactMap(\.self).joined(separator: " · ")
        return Text(verbatim: place.nonEmpty ?? conversation.folderName)
    }

    // MARK: Asking

    private func load() async {
        loading = true
        if !search.isEmpty {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
        }
        do {
            let page = try await session.pastConversations(
                address, everywhere ? nil : workspace.id, search: search, after: nil)
            guard !Task.isCancelled else { return }
            (found, failures, next, problem) =
                (page.conversations, page.failures, page.next, nil)
        } catch {
            guard !Task.isCancelled else { return }
            (found, failures, next, problem) = ([], [], nil, error.words)
        }
        loading = false
    }

    private func more() async {
        guard let after = next else { return }
        do {
            let page = try await session.pastConversations(
                address, everywhere ? nil : workspace.id, search: search, after: after)
            guard !Task.isCancelled, after == next else { return }
            let known = Set(found.map(\.key))
            found += page.conversations.filter { !known.contains($0.key) }
            next = page.next
        } catch {
            guard !Task.isCancelled else { return }
            (next, problem) = (nil, error.words)
        }
    }

    private func open(_ conversation: PastConversation, inTerminal: Bool, here: Bool = false) {
        if conversation.folderMissing, conversation.pane == nil, !here {
            homeless = (conversation, inTerminal)
            return
        }
        opening = conversation.key
        Task {
            do {
                let ref = try await session.openConversation(
                    address, conversation, workspace.id, inTerminal: inTerminal, here: here)
                dismiss()
                router.push(ref)
            } catch MobileError.FolderMissing {
                homeless = (conversation, inTerminal)
            } catch { problem = error.words }
            opening = nil
        }
    }
}

extension PastConversation {
    fileprivate var key: String { "\(agent.kind)#\(session)" }
}

/// Conversations of one day, newest first as they came.
struct PastDay {
    let title: String
    var conversations: [PastConversation]
}

func days(of conversations: [PastConversation], calendar: Calendar = .current, now: Date = .now)
    -> [PastDay]
{
    var days: [(day: Date, conversations: [PastConversation])] = []
    for conversation in conversations {
        let at = Date(timeIntervalSince1970: Double(conversation.updatedAt) / 1000)
        let day = calendar.startOfDay(for: at)
        if days.last?.day == day {
            days[days.count - 1].conversations.append(conversation)
        } else {
            days.append((day, [conversation]))
        }
    }
    let today = calendar.startOfDay(for: now)
    return days.map { day, conversations in
        let title =
            switch calendar.dateComponents([.day], from: day, to: today).day {
            case 0: localized("Today")
            case 1: localized("Yesterday")
            default:
                day.formatted(Date.FormatStyle(date: .long, time: .omitted).locale(.spoken))
            }
        return PastDay(title: title, conversations: conversations)
    }
}

/// The time of day alone: the day stands over it.
private func clock(_ milliseconds: UInt64) -> String {
    Date(timeIntervalSince1970: Double(milliseconds) / 1000)
        .formatted(Date.FormatStyle(date: .omitted, time: .shortened).locale(.spoken))
}
