import CondrKit
import SwiftUI

/// A handover between a terminal and a Chat that was asked for here (ADR 0115). The Pane is
/// the one or the other before it is over, so it says neither the direction nor, once its
/// terminal has ended, the Agent.
struct PaneHandover: Equatable {
    enum Stop: Equatable {
        /// It would end these, which run there too.
        case others(String)
        /// The Pane is a terminal without its Agent.
        case failed(String)
    }

    let toChat: Bool
    let agent: String
    /// What the person has to say something to.
    var stop: Stop?
    /// Cancel was tapped, so that it did not happen is no news.
    var givenUp = false
}

/// Over the side the Pane leaves, while that can still be given up; the new one shows
/// itself how it starts.
struct HandoverVeil: View {
    let ref: PaneRef
    let step: HandoverStep?
    @Environment(Session.self) private var session

    var body: some View {
        if let step, step != .starting, let change = session.handovers[ref] {
            ZStack {
                Rectangle().fill(.ultraThinMaterial).ignoresSafeArea()
                VStack(spacing: 14) {
                    ProgressView()
                    Group {
                        if step == .waiting {
                            Text(
                                "Waiting for \(change.agent) to let go of the conversation, up to 90 seconds"
                            )
                        } else if change.toChat {
                            Text("Moving to Chat…")
                        } else {
                            Text("Moving to Terminal…")
                        }
                    }
                    .font(.subheadline.weight(.medium))
                    .multilineTextAlignment(.center)
                    Button("Cancel") { session.cancelChange(ref) }.buttonStyle(.bordered)
                }
                .padding(32)
            }
            .transition(.opacity)
        }
    }
}

extension View {
    /// Asks before a handover ends what else runs there.
    func asksToHandOver(_ ref: PaneRef) -> some View { modifier(AsksToHandOver(ref: ref)) }
}

private struct AsksToHandOver: ViewModifier {
    let ref: PaneRef
    @Environment(Session.self) private var session

    func body(content: Content) -> some View {
        let change = session.handovers[ref]
        let toChat = change?.toChat == true
        let others: String? = if case .others(let running) = change?.stop { running } else { nil }
        content
            .confirmationDialog(
                toChat ? "Continue in a chat?" : "Continue in a terminal?",
                isPresented: Binding(
                    get: { others != nil }, set: { if !$0 { session.readStop(ref) } }),
                titleVisibility: .visible, presenting: others
            ) { _ in
                Button("Continue", role: .destructive) {
                    session.change(ref, toChat: toChat, endOthers: true)
                }
            } message: { running in
                if toChat {
                    Text(
                        "This terminal will close with its scrollback, and what else runs in it will end: \(running)."
                    )
                } else {
                    Text("What the agent left running will end: \(running).")
                }
            }
    }
}

/// Over the terminal's foot, which says why its Agent did not start and keeps its size.
struct HandoverFailure: View {
    let ref: PaneRef
    @Environment(Session.self) private var session

    var body: some View {
        if let change = session.handovers[ref], case .failed(let why) = change.stop {
            Notice(
                title: localized("\(change.agent) did not start"), detail: why, tint: .red,
                action: "Retry",
                back: ("Go Back to Chat", { session.change(ref, toChat: true) })
            ) { session.change(ref, toChat: false) }
            .padding(12)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .accessibilityIdentifier("trouble")
        }
    }
}
