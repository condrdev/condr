import CondrKit
import SwiftUI

/// What the Chat's Agent runs with: its model, effort and mode, how full its context is, and
/// before the first message which Agent it is.
struct AgentSheet: View {
    let ref: PaneRef
    let room: ChatRoom
    let agent: AgentView
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                if room.now?.empty == true {
                    Section {
                        LabeledContent("Agent") { AgentMenu(ref: ref, room: room, agent: agent) }
                    }
                }
                Section {
                    if !models.isEmpty {
                        choice("Model", models, chosen: room.now?.model) { chosen in
                            room.act { try $0.setModel(model: chosen) }
                        }
                        .accessibilityIdentifier("model")
                    }
                    if !efforts.isEmpty {
                        choice("Effort", efforts, chosen: room.now?.effort) { chosen in
                            room.act { try $0.setEffort(effort: chosen) }
                        }
                        .accessibilityIdentifier("effort")
                    }
                    if let fast = room.model?.fast {
                        toggle(
                            Text("Fast mode"),
                            // The Agent's own words, where it has any.
                            fast.description?.nonEmpty
                                ?? localized(
                                    "Answers sooner at a higher price, which subscriptions pay from usage credits"
                                ),
                            on: room.now?.fast == true
                        ) { on in room.act { try $0.setFast(on: on) } }
                        .accessibilityIdentifier("fast")
                    }
                    if room.offer?.ultracode == true {
                        toggle(
                            Text(verbatim: "Ultracode"),
                            localized("Divides larger tasks among several Agents, which uses more"),
                            on: room.now?.ultracode == true
                        ) { on in room.act { try $0.setUltracode(on: on) } }
                        .accessibilityIdentifier("ultracode")
                    }
                    if let modes = room.offer?.modes, !modes.isEmpty {
                        choice("Mode", modes, chosen: room.now?.mode) { chosen in
                            room.act { try $0.setMode(mode: chosen) }
                        }
                        .accessibilityIdentifier("mode")
                    }
                }
                if let context = room.now?.context, context.total > 0 {
                    Section {
                        LabeledContent("Context") {
                            HStack(spacing: 10) {
                                Text(verbatim: "\(tokens(context.used)) / \(tokens(context.total))")
                                Gauge(
                                    value: Double(min(context.used, context.total)),
                                    in: 0...Double(context.total)
                                ) {}
                                .gaugeStyle(.accessoryCircularCapacity)
                                .scaleEffect(0.4)
                                .frame(width: 24, height: 24)
                                .accessibilityHidden(true)
                            }
                        }
                        if room.offer?.compacts == true {
                            Button("Compact") {
                                room.act {
                                    _ = try $0.send(parts: [.text(text: "/compact")], steer: false)
                                }
                                dismiss()
                            }
                        }
                    }
                }
            }
            .disabled(room.updating)
            .navigationTitle(agent.label)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
        }
        .saysErrors()
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .inAppLanguage()
    }

    private var models: [ChatChoice] {
        (room.offer?.models ?? []).map {
            ChatChoice(id: $0.id, label: $0.label, description: $0.description)
        }
    }

    /// Those of the model it runs with.
    private var efforts: [ChatChoice] {
        room.model?.efforts ?? []
    }

    private func toggle(
        _ title: Text, _ words: String, on: Bool, set: @escaping (Bool) -> Void
    ) -> some View {
        Toggle(isOn: Binding(get: { on }, set: set)) {
            VStack(alignment: .leading, spacing: 2) {
                title
                Text(verbatim: words).font(.footnote).foregroundStyle(.secondary)
            }
        }
    }

    /// A menu, or a page of its own where the choices need words.
    @ViewBuilder
    private func choice(
        _ title: LocalizedStringKey, _ choices: [ChatChoice], chosen: String?,
        set: @escaping (String) -> Void
    ) -> some View {
        let picked = Binding(get: { chosen }, set: { if let id = $0 { set(id) } })
        let picker = Picker(title, selection: picked) {
            if chosen == nil || !choices.contains(where: { $0.id == chosen }) {
                // One it was started with that it does not offer.
                Text(verbatim: chosen ?? "").tag(chosen)
            }
            ForEach(choices, id: \.id) { choice in
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: choice.label)
                    if let words = choice.description?.nonEmpty {
                        Text(verbatim: words).font(.footnote).foregroundStyle(.secondary)
                    }
                }
                .tag(Optional(choice.id))
            }
        }
        if choices.contains(where: { $0.description?.nonEmpty != nil }) {
            NavigationLink {
                Form { picker.pickerStyle(.inline).labelsHidden() }
                    // As the page before it: a sheet that is half open is glass.
                    .containerBackground(.clear, for: .navigation)
                    .navigationTitle(Text(title))
                    .navigationBarTitleDisplayMode(.inline)
            } label: {
                LabeledContent(title) {
                    Text(verbatim: choices.first { $0.id == chosen }?.label ?? chosen ?? "")
                }
            }
        } else {
            picker
        }
    }
}

extension ChatRoom {
    /// The one it runs with, as it is offered.
    var model: ChatModelChoice? { offer?.models.first { $0.id == now?.model } }

    /// What `/` lists: `/fast` only with a model that has it.
    var commands: [ChatCommand] {
        (offer?.commands ?? []).filter {
            !($0.fromCondr && $0.name == "fast" && model?.fast == nil)
        }
    }
}

/// Another Agent for a Chat that has no message yet.
struct AgentMenu: View {
    let ref: PaneRef
    let room: ChatRoom
    let agent: AgentView
    @Environment(Session.self) private var session
    @Environment(Preferences.self) private var preferences
    @State private var choices: [AgentChoice] = []

    var body: some View {
        Menu {
            ForEach(choices, id: \.kind) { choice in
                Button {
                    guard choice.kind != agent.kind else { return }
                    preferences.lastAgent = choice.kind
                    room.act { try $0.setAgent(agent: choice.kind) }
                } label: {
                    if choice.kind == agent.kind {
                        Label(choice.label, systemImage: "checkmark")
                    } else {
                        Text(verbatim: choice.label)
                    }
                }
            }
        } label: {
            HStack(spacing: 7) {
                AgentMark(kind: agent.kind).frame(width: 17, height: 17)
                Text(verbatim: agent.label)
                Image(systemName: "chevron.up.chevron.down").imageScale(.small)
                    .foregroundStyle(.secondary)
            }
            .contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .accessibilityIdentifier("agent")
        .task {
            choices = ((try? await session.agentsToStart(ref.address)) ?? []).filter(\.chat)
        }
    }
}
