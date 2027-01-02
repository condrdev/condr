import CondrKit
import SwiftUI

// What a group chat's records are called, in the desktop's words (ADR 0066, ADR 0120).

// Keys of their own, since the app has the same English for something else.
nonisolated extension LocalizedStringResource {
    static var you: Self { Self("group.you", defaultValue: "You") }
    static var everyone: Self { Self("group.everyone", defaultValue: "all") }
    /// Between names.
    fileprivate static var separator: Self { Self("group.separator", defaultValue: ", ") }
    static var memberWaits: Self { Self("group.state.blocked", defaultValue: "Needs you") }
    fileprivate static var memberFailed: Self {
        Self("group.state.failed", defaultValue: "Failed")
    }
    fileprivate static var memberThinks: Self {
        Self("group.state.thinking", defaultValue: "Thinking")
    }
    fileprivate static var memberWorks: Self {
        Self("group.state.working", defaultValue: "Working")
    }
    fileprivate static var groupIdle: Self { Self("group.state.idle", defaultValue: "Idle") }
    static var removeMember: Self { Self("group.remove.submit", defaultValue: "Remove") }
    static var previousAsked: Self { Self("group.asked.before", defaultValue: "Previous") }
    static var nextAsked: Self { Self("group.asked.next", defaultValue: "Next") }
    static var groupPaused: Self { Self("group.paused.short", defaultValue: "Paused") }
}

/// Names as a sentence has them one after another.
nonisolated func list(_ names: [String]) -> String {
    names.joined(separator: localized(.separator))
}

/// Who works in a group chat, beside a mark that says so; none while nobody does.
nonisolated func atWork(_ names: [String]) -> String? {
    switch names.count {
    case 0: nil
    case 1, 2: list(names)
    case let count:
        localized("\(list(Array(names.prefix(2)))) and others (\(count))")
    }
}

extension GroupAuthor {
    var title: String {
        switch self {
        case .you: localized(.you)
        case .other(let sender): sender.title
        }
    }
}

extension GroupSpeaker {
    var title: String { name ?? localized("Agent") }
}

extension GroupMember {
    /// It is at work, or waits for the person with something of its work.
    nonisolated var isBusy: Bool { status == .working || status == .blocked }

    /// Its state as a dot; none at rest.
    var shown: AgentStatus? {
        switch status {
        case .working, .blocked, .error: status
        case .done, .idle, .unknown: nil
        }
    }

    /// What it is at; none at rest.
    var doing: String? {
        switch status {
        case .blocked:
            [localized(.memberWaits), detail].compactMap(\.self).joined(separator: " · ")
        case .error:
            [localized(.memberFailed), detail].compactMap(\.self).joined(separator: " · ")
        case .working: activity.map(\.words) ?? localized(.memberThinks)
        case .done, .idle, .unknown: nil
        }
    }

    /// What its row in the list says under its name.
    var says: String {
        let waits: String? =
            switch waiting {
            case 0: nil
            case 1: localized("1 message waiting")
            default: localized("\(Int(waiting)) messages waiting")
            }
        return [doing ?? agent, waits].compactMap(\.self).joined(separator: " · ")
    }
}

extension GroupActivity {
    fileprivate var words: String {
        guard let kind else { return localized("Writing") }
        let what = title.split(whereSeparator: \.isNewline).joined(separator: " ")
        guard !what.isEmpty else { return localized(.memberWorks) }
        return switch kind {
        case .read: localized("Reading \(what)")
        case .edit: localized("Editing \(what)")
        case .run: localized("Running \(what)")
        case .search: localized("Searching \(what)")
        case .fetch: localized("Fetching \(what)")
        case .subagent: localized("Subagent: \(what)")
        default: what
        }
    }
}

extension GroupPause {
    var title: String {
        switch self {
        case .wakes(let count): localized("Paused: the Members woke each other \(Int(count)) times")
        case .restarted: localized("Paused: the Server restarted")
        case .stopped: localized("Queue paused")
        }
    }
}

extension GroupGoes {
    var title: String {
        switch self {
        case .everyone: localized("To all")
        case .to(let names): localized("To \(list(names))")
        }
    }
}

extension GroupNow {
    /// How the group is as a whole, and as which state that counts: what the person has to see
    /// to first, as its row in the lists has it. `failed` is whether its Pane says so: what
    /// failed before the person did something in the group counts no more.
    func standing(failed: Bool) -> (status: AgentStatus, words: String) {
        func of(_ status: AgentStatus) -> [String] {
            members.filter { $0.status == status }.map(\.name)
        }
        let (blocked, broken, working) = (of(.blocked), of(.error), of(.working))
        func say(_ names: [String], _ words: LocalizedStringResource) -> String {
            "\(list(names)) · \(localized(words))"
        }
        if !blocked.isEmpty { return (.blocked, say(blocked, .memberWaits)) }
        if failed, !broken.isEmpty { return (.error, say(broken, .memberFailed)) }
        if paused != nil { return (.blocked, localized(.groupPaused)) }
        if let words = atWork(working) { return (.working, words) }
        return (.idle, localized(.groupIdle))
    }
}

extension GroupRowContent {
    /// What happened, in one line; none for what someone said.
    var line: String? {
        switch self {
        case .mine, .said, .failed: return nil
        case .joined(let name): return localized("\(name) joined")
        case .left(let name): return localized("\(name) was removed")
        case .silent(let name): return localized("\(name) had nothing to say")
        case .answered(let name, let request, let outcome, let by):
            let by = by.title
            switch outcome {
            case .allowed: return localized("\(by) allowed \(name): \(request)")
            case .alwaysAllowed: return localized("\(by) always allows \(name): \(request)")
            case .denied: return localized("\(by) denied \(name): \(request)")
            case .answered: return localized("\(by) answered \(name): \(request)")
            case .withdrawn: return localized("Withdrawn")
            }
        case .stopped(let name, let by):
            switch (name, by?.title) {
            case (nil, let by?): return localized("\(by) stopped every Member")
            case (nil, nil): return localized("Every Member was stopped")
            case (let name?, let by?): return localized("\(by) stopped \(name)")
            case (let name?, nil): return localized("\(name) was stopped")
            }
        case .unknown: return localized("Content this version does not know")
        }
    }
}
