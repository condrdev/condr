import CondrKit
import SwiftUI

// The library's records as the lists show them.

nonisolated extension DeviceView: @retroactive Identifiable {
    public var id: String { address }

    var connected: Bool { status == .connected }
}

nonisolated extension WorkspaceView: @retroactive Identifiable {}

nonisolated extension PaneView: @retroactive Identifiable {
    /// The title its program set, else what stands in: its Agent's name or "Shell".
    func name(fallback: String) -> String {
        title ?? fallback
    }

    var name: String { name(fallback: agent?.label ?? "Shell") }

    /// A group chat that waits only to be told to go on (ADR 0120).
    var paused: Bool { group && agent?.status == .blocked && agent?.detail == nil }

    /// Where it is, after its name; a group chat's stands elsewhere already.
    func place(in workspace: String, on device: String) -> String {
        let first = group ? (paused ? localized(.groupPaused) : nil) : name
        return [first, workspace, device].compactMap(\.self).joined(separator: " · ")
    }
}

nonisolated extension NeedsYouItem: @retroactive Identifiable {
    public var id: String { "\(address)#\(pane)" }

    var ref: PaneRef { PaneRef(address: address, pane: pane) }
}

extension AgentView {
    /// The mark from `assets/agents` for the Agent's kind, or none for a kind this build
    /// has no mark for.
    var mark: ImageResource? { AgentMarks.resource(for: kind) }

    /// Whether it came to call for the person since `before`. In a group chat another Member may
    /// need them while one does (ADR 0120).
    func calls(since before: AgentView, inGroup: Bool) -> Bool {
        let another = inGroup && status.needsYou && detail != nil && detail != before.detail
        return (status.needsYou || status == .done) && (status != before.status || another)
    }
}

enum AgentMarks {
    /// Stands for a group chat's Members together (ADR 0120).
    nonisolated static let group = "group"
    private static let marks: [String: ImageResource] = [
        "antigravity": .agentAntigravity, "claude": .agentClaude, "codebuddy": .agentCodebuddy,
        "codex": .agentCodex,
        "copilot": .agentCopilot, "cursor": .agentCursor, "grok": .agentGrok,
        "kilo": .agentKilo, "kimi": .agentKimi, "mimo": .agentMimo,
        "minimax": .agentMinimax, "omp": .agentOmp, "opencode": .agentOpencode, "pi": .agentPi,
        "goose": .agentGoose, "qoder": .agentQoder, "qodercn": .agentQoder,
        "qwen": .agentQwen, "vibe": .agentVibe,
    ]

    static func resource(for kind: String?) -> ImageResource? {
        kind.flatMap { marks[$0] }
    }
}

extension AgentStatus {
    /// The desktop sidebar's tones (`agent_sidebar_status`), as the platform's semantic colours.
    var tint: Color {
        switch self {
        case .working: .orange
        case .blocked, .error: .red
        case .done: .green
        case .idle, .unknown: .secondary
        }
    }

    /// The same words in every language, as the desktop's (ADR 0066).
    var title: LocalizedStringResource {
        switch self {
        case .working: "Working"
        case .blocked: "Needs you"
        case .error: "Failed"
        // A key of its own: the buttons that say Done are translated.
        case .done: LocalizedStringResource("status.done", defaultValue: "Done")
        case .idle: "Idle"
        case .unknown: "Not reporting"
        }
    }

    /// "2 working": how many Agents are in this state.
    func counted(_ count: Int) -> LocalizedStringResource {
        switch self {
        case .blocked where count == 1: "1 needs you"
        case .blocked: "\(count) need you"
        case .error: "\(count) failed"
        case .working: "\(count) working"
        case .done: "\(count) done"
        case .idle, .unknown: "\(count) idle"
        }
    }

    /// Waiting for an answer or halted on a failure: the person has to come (ADR 0044).
    /// Read off the main actor too, by the demo world and the tests' fake client.
    nonisolated var needsYou: Bool { self == .blocked || self == .error }

    /// Most urgent first, the order a score draws them in, so each colour reads as a run.
    var urgency: Int {
        switch self {
        case .blocked: 0
        case .error: 1
        case .done: 2
        case .working: 3
        case .unknown: 4
        case .idle: 5
        }
    }
}

extension Array where Element == AgentStatus {
    func byUrgency() -> [AgentStatus] {
        sorted { $0.urgency < $1.urgency }
    }
}

extension Array where Element == AgentItem {
    /// In the order a score draws them: most urgent first, stable within a state.
    func byUrgency() -> [AgentItem] {
        enumerated()
            .sorted {
                ($0.element.agent.status.urgency, $0.offset) < (
                    $1.element.agent.status.urgency, $1.offset
                )
            }
            .map(\.element)
    }
}

/// "condr · macmini"
func place(_ workspace: String, _ device: String) -> String { "\(workspace) · \(device)" }

/// A Blocked Agent's `detail` as the agent wrote it (ADR 0024): "Tool: command" for a
/// permission, else a question or the notification's text. In a group chat the Member's name
/// comes first.
struct BlockedOn {
    var member: String?
    let tool: String?
    let text: String

    init(_ raw: String, inGroup: Bool = false) {
        var raw = raw
        if inGroup {
            let parts = raw.split(separator: ": ", maxSplits: 1).map(String.init)
            member = parts.first
            raw = parts.count > 1 ? parts[1] : ""
        }
        if let colon = raw.range(of: ": "),
            raw[..<colon.lowerBound].allSatisfy({ $0.isLetter || $0.isNumber || $0 == "_" })
        {
            tool = String(raw[..<colon.lowerBound])
            text = String(raw[colon.upperBound...])
        } else {
            tool = nil
            text = raw
        }
    }
}

nonisolated extension MobileError {
    /// The library's own words for what went wrong (ADR 0020). uniffi's own
    /// `errorDescription` is the enum's debug dump, so a failure shows this instead.
    var message: String {
        switch self {
        case .Invalid(let message), .Connection(let message), .CodeUnknown(let message),
            .CodeWrong(let message), .CodeRetired(let message), .CodeGone(let message),
            .CodeOutdated(let message), .Refused(let message), .TeardownFailed(let message),
            .Interrupted(let message), .ChatsUnsupported(let message),
            .OtherProcesses(let message), .FolderMissing(let message),
            .RequestClosed(let message), .MessageGone(let message):
            message
        }
    }
}

nonisolated extension Error {
    /// What to show for it: the library's own words, else the system's.
    var words: String { (self as? MobileError)?.message ?? localizedDescription }
}
