import Foundation
import Observation

/// What the person set and the app keeps: the terminal's text size, this phone's name and
/// the Agent a new terminal starts.
@Observable
@MainActor
final class Preferences {
    static let smallestFont = 8.0
    static let largestFont = 20.0

    var fontSize: Double {
        didSet { defaults.set(fontSize, forKey: Keys.fontSize) }
    }
    /// The name the phone pairs under; a Server lists it by it (ADR 0040).
    var phoneName: String {
        didSet { defaults.set(phoneName, forKey: Keys.phoneName) }
    }
    /// Whether the phone has a name of its own yet: only the first pairing asks for one.
    var named: Bool { defaults.string(forKey: Keys.phoneName) != nil }

    /// The Agent last started from here, by kind id; empty for a terminal alone, and none
    /// before the first.
    var lastAgent: String? {
        didSet { defaults.set(lastAgent, forKey: Keys.lastAgent) }
    }

    /// Whether a new Workspace's Agent opens as a Chat: at first it does, since a terminal on a
    /// phone is resized for the desktop too (ADR 0115), and then as it was last chosen.
    var opensChat: Bool {
        didSet { defaults.set(opensChat, forKey: Keys.opensChat) }
    }

    /// Whether Send steers while a Chat's Agent works, rather than queue (ADR 0115).
    var steers: Bool {
        didSet { defaults.set(steers, forKey: Keys.steers) }
    }

    private let defaults: UserDefaults

    private enum Keys {
        static let fontSize = "terminal.fontSize"
        static let phoneName = "phone.name"
        static let lastAgent = "agent.last"
        static let opensChat = "agent.opensChat"
        static let steers = "chat.steers"
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        fontSize = defaults.object(forKey: Keys.fontSize) as? Double ?? 12.5
        phoneName = defaults.string(forKey: Keys.phoneName) ?? "iPhone"
        lastAgent = defaults.string(forKey: Keys.lastAgent)
        opensChat = defaults.object(forKey: Keys.opensChat) as? Bool ?? true
        steers = defaults.object(forKey: Keys.steers) as? Bool ?? true
    }
}
