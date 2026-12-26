import CondrKit
import SwiftUI

/// What a sheet asks of the computer. The sheet stays, with what was entered, until that
/// worked, and shows why it did not (ADR 0112).
@Observable
@MainActor
final class Asking {
    private(set) var error: String?
    private var task: Task<Void, Never>?

    var working: Bool { task != nil }

    /// `action` checks `Task.isCancelled` before it closes the sheet: Cancel closed it.
    func run(_ action: @escaping @MainActor () async throws -> Void) {
        guard task == nil else { return }
        error = nil
        task = Task {
            do { try await action() } catch { self.error = error.words }
            task = nil
        }
    }

    func cancel() { task?.cancel() }
}

extension View {
    /// The sheet's Cancel, its one action, and the reason the last try failed.
    func asks(
        _ asking: Asking, confirm: LocalizedStringKey, role: ButtonRole? = nil, ready: Bool,
        action: @escaping @MainActor () async throws -> Void
    ) -> some View {
        modifier(
            AskingChrome(asking: asking, confirm: confirm, role: role, ready: ready, action: action)
        )
    }
}

private struct AskingChrome: ViewModifier {
    let asking: Asking
    let confirm: LocalizedStringKey
    let role: ButtonRole?
    let ready: Bool
    let action: @MainActor () async throws -> Void
    @Environment(\.dismiss) private var dismiss

    func body(content: Content) -> some View {
        content
            .disabled(asking.working)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    // Its symbol leaves the title room beside a long action.
                    Button("Cancel", systemImage: "xmark") {
                        asking.cancel()
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if asking.working {
                        ProgressView()
                    } else {
                        Button(confirm, role: role) { asking.run(action) }
                            .tint(role == .destructive ? .red : nil)
                            .disabled(!ready)
                            .accessibilityIdentifier("confirm")
                    }
                }
            }
            .safeAreaBar(edge: .bottom) {
                if let error = asking.error {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .font(.subheadline)
                        .foregroundStyle(.red)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 20)
                        .padding(.vertical, 12)
                        .accessibilityIdentifier("problem")
                }
            }
            .interactiveDismissDisabled(asking.working)
    }
}

/// Which Agent a new terminal starts: the last one picked, else the computer's first, or
/// none. `agent` is its kind id, empty for none, and nil until the computer said what it has.
struct AgentPicker: View {
    let address: String
    @Binding var agent: String?
    /// Whether it opens as a Chat, where that is asked too; it is no Chat where the Agent or
    /// the Device has none.
    var chat: Binding<Bool>?
    @Environment(Session.self) private var session
    @Environment(Preferences.self) private var preferences
    @State private var choices: [AgentChoice]?
    @State private var problem: String?

    var body: some View {
        Section {
            if let choices, agent != nil {
                Picker("Agent", selection: $agent) {
                    Text("None").tag(Optional(""))
                    ForEach(choices, id: \.kind) { Text($0.label).tag(Optional($0.kind)) }
                }
                if chat != nil, choices.contains(where: { $0.kind == agent && $0.chat }) {
                    opensAs
                }
            } else {
                LabeledContent("Agent") { ProgressView() }
            }
        } footer: {
            if let problem {
                Text(problem).foregroundStyle(.red)
            } else if chat != nil, let device = session.device(address), !device.chats {
                Text("Update Condr on \(device.label) first")
            }
        }
        .onChange(of: opensChat, initial: true) { chat?.wrappedValue = opensChat }
        .task {
            guard choices == nil else { return }
            var offered: [AgentChoice] = []
            do {
                offered = try await session.agentsToStart(address)
            } catch {
                problem = error.words
            }
            choices = offered
            guard agent == nil else { return }
            let last = preferences.lastAgent
            agent =
                last == "" || offered.contains { $0.kind == last }
                ? last : offered.first?.kind ?? ""
        }
    }

    private var takesChats: Bool { session.device(address)?.chats == true }

    private var opensChat: Bool {
        takesChats && preferences.opensChat
            && choices?.contains { $0.kind == agent && $0.chat } == true
    }

    private var opensAs: some View {
        @Bindable var preferences = preferences
        return LabeledContent("Opens as") {
            Picker("Opens as", selection: takesChats ? $preferences.opensChat : .constant(false)) {
                Text("Chat").tag(true)
                Text("Terminal").tag(false)
            }
            .pickerStyle(.segmented)
            .fixedSize()
            .disabled(!takesChats)
            .accessibilityIdentifier("opensAs")
        }
    }
}

/// A terminal in a Workspace that is there already.
struct NewTerminalSheet: View {
    let address: String
    let workspace: WorkspaceView
    @Environment(Session.self) private var session
    @Environment(Router.self) private var router
    @Environment(Preferences.self) private var preferences
    @Environment(\.dismiss) private var dismiss
    @State private var asking = Asking()
    @State private var agent: String?

    var body: some View {
        NavigationStack {
            Form { AgentPicker(address: address, agent: $agent) }
                .navigationTitle("New Terminal")
                .navigationSubtitle(workspace.name)
                .asks(asking, confirm: "Create", ready: agent != nil) {
                    let ref = try await session.createTerminal(
                        address, workspace.id, agent: agent?.nonEmpty)
                    preferences.lastAgent = agent
                    guard !Task.isCancelled else { return }
                    dismiss()
                    router.push(ref)
                }
        }
        .presentationDetents([.medium, .large])
    }
}

extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}
