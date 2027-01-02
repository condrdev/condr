import CondrKit
import SwiftUI

// What a Chat's records are called, in the desktop's words (ADR 0066).

/// How long something took: "12s", "3m 12s", "1h 5m". Part of a second counts as one.
nonisolated func duration(_ milliseconds: UInt64) -> String {
    let seconds = Int((milliseconds + 999) / 1000)
    if seconds < 60 { return localized("\(seconds)s") }
    if seconds < 3600 { return localized("\(seconds / 60)m \(seconds % 60)s") }
    return localized("\(seconds / 3600)h \(seconds / 60 % 60)m")
}

nonisolated func duration(_ from: UInt64?, _ to: UInt64?) -> String? {
    guard let from, let to, to > from else { return nil }
    return duration(to - from)
}

/// The end of a path, which is what a phone has room for.
nonisolated func fileName(_ path: String) -> String {
    path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? path
}

/// "44K", in every language, as the Agents write it.
nonisolated func tokens(_ count: UInt64) -> String {
    count.formatted(
        .number.notation(.compactName).precision(.significantDigits(1...3))
            .locale(Locale(identifier: "en")))
}

// Keys of their own, since the app has the same English for something else.
nonisolated extension LocalizedStringResource {
    static var chatFailed: Self { Self("chat.failed", defaultValue: "Failed") }
    static var dismissQuestion: Self {
        Self("chat.dismiss_question", defaultValue: "Dismiss")
    }
    static var previousQuestion: Self { Self("chat.previous_question", defaultValue: "Back") }
    static var groupChat: Self { "Group Chat" }
}

extension ChatSender {
    var title: String {
        if let name, !name.isEmpty {
            // Who wrote it in the group chat, which gave it.
            return kind == .group ? localized("From \(name) · group chat") : name
        }
        return switch kind {
        case .user where origin == .cli: localized("condr command")
        case .user: localized("You, on another device")
        case .agent: localized("Agent")
        case .teamMember: localized("Team member")
        case .condr: "Condr"
        case .group: localized("From you · group chat")
        case .unknown: localized("Unknown sender")
        }
    }
}

extension ChatAnswered {
    /// How a Request was answered, naming who did when that was not the user in an app.
    func title(of kind: ChatStepKind) -> String {
        let name = by?.title
        switch (outcome, kind) {
        case (.withdrawn, _): return localized("Withdrawn")
        case (.allowed, .plan), (.alwaysAllowed, .plan):
            return name.map { localized("Plan approved by \($0)") } ?? localized("Plan approved")
        case (_, .plan):
            return name.map { localized("Sent back to planning by \($0)") }
                ?? localized("Planning goes on")
        case (.denied, .question):
            return name.map { localized("Question skipped by \($0)") }
                ?? localized("Question skipped")
        case (.allowed, _):
            return name.map { localized("Allowed by \($0)") } ?? localized("Allowed")
        case (.alwaysAllowed, _):
            return name.map { localized("Always allowed by \($0)") }
                ?? localized("Always allowed from now on")
        case (.denied, _):
            return name.map { localized("Denied by \($0)") } ?? localized("Denied")
        case (.answered, _):
            return name.map { localized("Answered by \($0)") } ?? localized("Answered")
        }
    }
}

extension ChatStepKind {
    var symbol: String {
        switch self {
        case .thought: "brain"
        case .read: "doc.text"
        case .edit: "pencil"
        case .run: "apple.terminal"
        case .search: "magnifyingglass"
        case .fetch: "globe"
        case .subagent: "person.2"
        case .tool: "wrench.and.screwdriver"
        case .answer: "text.bubble"
        case .todo, .plan: "checklist"
        case .permission: "hand.raised"
        case .question: "questionmark.bubble"
        case .unknown: "questionmark.circle"
        }
    }
}

extension ChatStepStatus {
    /// In place of what the step is.
    var symbol: String? {
        switch self {
        case .interrupted: "square"
        // Never taken for success.
        case .unknown: "questionmark.circle"
        case .running, .completed, .failed: nil
        }
    }
}

// What a step does is said in English in every language, as the Agents' own terminals say it.

extension [ChatStepCount] {
    /// "Ran 3 commands · Read 2 files", or "Running" and "Reading" while the Agent is at it.
    func words(atWork: Bool) -> String {
        map { sort in
            let count = sort.count
            func of(_ thing: String) -> String { "\(count) \(thing)\(count == 1 ? "" : "s")" }
            return switch sort.kind {
            case .thought: "Thought"
            case .todo: "Updated the to-dos"
            case .run: "\(atWork ? "Running" : "Ran") \(of("command"))"
            case .read: "\(atWork ? "Reading" : "Read") \(of("file"))"
            case .fetch: "\(atWork ? "Fetching" : "Fetched") \(of("page"))"
            case .search where atWork: "Searching"
            case .search: count == 1 ? "Searched once" : "Searched \(count) times"
            case _ where atWork: "Calling \(sort.tool)"
            default: "Called \(sort.tool)\(count == 1 ? "" : " \(count) times")"
            }
        }.joined(separator: " · ")
    }
}

extension ChatWork {
    var words: String {
        switch self {
        case .command(let text):
            "$ " + text.split(whereSeparator: \.isNewline).joined(separator: " ")
        case .step(let step):
            [step.verb, step.target].filter { !$0.isEmpty }.joined(separator: " ")
        }
    }
}

extension ChatStep {
    var symbol: String {
        if let answer { return answer.outcome == .denied ? "xmark" : kind.symbol }
        return status.symbol ?? kind.symbol
    }

    /// What it does.
    var verb: String {
        if let answer { return answer.title(of: kind) }
        return switch kind {
        case .thought:
            status == .running ? "Thinking" : "Thought"
        case .read: "Read"
        case .edit: "Edit"
        case .run: "Run"
        case .search: "Search"
        case .fetch: "Fetch"
        case .subagent: "Subagent"
        case .tool: tool
        case .answer: localized("Answer")
        case .todo: "To-dos"
        case .permission, .question: localized("Request")
        case .plan: localized("Plan review")
        case .unknown: localized("Content this version does not know")
        }
    }

    /// What it does it to, on one line.
    var target: String {
        let title =
            answer.map(\.text).flatMap(\.nonEmpty)
            ?? title.trimmingCharacters(in: .whitespacesAndNewlines)
        let line = title.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        return line == verb ? "" : line
    }

    /// Whether that is code or a path, in the code font.
    var targetsCode: Bool {
        switch kind {
        case .read, .edit, .run, .search, .fetch: answer == nil
        default: false
        }
    }

    /// How long it ran, where that says something.
    var took: String? {
        switch kind {
        case .thought, .run, .subagent, .fetch, .tool:
            guard let startedAt, let endedAt, endedAt >= startedAt + 1000 else { return nil }
            return duration(endedAt - startedAt)
        default: return nil
        }
    }
}

extension ChatRequest {
    var symbol: String {
        switch content {
        case .permission(let kind, _, _, _, _, _, _): kind.symbol
        case .question: ChatStepKind.question.symbol
        case .plan: ChatStepKind.plan.symbol
        case .unknown: ChatStepKind.unknown.symbol
        }
    }

    /// What it asks, `agent` being the one that does.
    /// `at`: the question that is shown, of several.
    func title(_ agent: String, at: Int = 0) -> String {
        switch content {
        case .permission(let kind, let tool, _, _, _, _, _):
            switch kind {
            case .read: localized("Allow reading a file?")
            case .edit: localized("Allow this edit?")
            case .run: localized("Allow this command?")
            case .search: localized("Allow this search?")
            case .fetch: localized("Allow network access?")
            case .subagent: localized("Allow starting a subagent?")
            default: localized("Allow \(tool)?")
            }
        case .question(_, let questions):
            questions.dropFirst(at).first.map { $0.header.flatMap(\.nonEmpty) ?? $0.text }
                ?? localized("\(agent) needs you")
        case .plan: localized("Plan review")
        case .unknown: localized("\(agent) asked for something that needs a newer Condr")
        }
    }

    /// What of it fits on the bar it folds to.
    var brief: String {
        switch content {
        case .permission(_, _, let title, _, let input, let diffs, _):
            (diffs.first.map { fileName($0.file.path) } ?? input.nonEmpty ?? title)
                .split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        case .question, .plan: ""
        case .unknown(let summary): summary
        }
    }

    var options: [ChatOption] {
        switch content {
        case .permission(_, _, _, _, _, _, let options), .plan(_, let options): options
        case .question, .unknown: []
        }
    }
}

extension ChatOption {
    var allows: Bool {
        switch meaning {
        case .allowOnce, .allowAlways, .allowWithEdits: true
        // One of the vendor's own may do anything.
        case .other: true
        case .denyOnce, .denyAlways: false
        }
    }

    /// The vendor's words, else Condr's by what it means; none for one that says neither.
    func title(plan: Bool) -> String? {
        if let label = label?.nonEmpty { return label }
        return switch meaning {
        case .allowOnce: plan ? localized("Approve") : localized("Allow")
        case .allowAlways: localized("Always allow")
        case .allowWithEdits: localized("Approve and accept edits")
        case .denyOnce: plan ? localized("Keep planning") : localized("Deny")
        case .denyAlways: localized("Always deny")
        case .other: nil
        }
    }
}

extension ChatRule {
    /// Where it is kept and whether a terminal follows it too.
    var place: String {
        switch (reach, inTerminal) {
        case (.conversation, true): localized("This conversation only · in terminals too")
        case (.conversation, false): localized("This conversation only · not in terminals")
        case (.folder, true): localized("Kept in this folder, for you · in terminals too")
        case (.folder, false): localized("Kept in this folder, for you · not in terminals")
        case (.sharedFolder, true):
            localized("Kept in this folder, shared with others · in terminals too")
        case (.sharedFolder, false):
            localized("Kept in this folder, shared with others · not in terminals")
        case (.everywhere, true): localized("Kept for every folder · in terminals too")
        case (.everywhere, false): localized("Kept for every folder · not in terminals")
        }
    }
}

extension ChatPause {
    func title(_ agent: String) -> String {
        switch self {
        case .interrupted: localized("Queue paused: the turn was interrupted")
        case .turnFailed: localized("Queue paused: the turn failed")
        case .processLost: localized("Queue paused: \(agent) exited")
        case .serverRestarted: localized("Queue paused: the Condr Server restarted")
        }
    }
}

extension ChatCommand {
    /// Condr's own are said in the app's words.
    var words: String? {
        guard fromCondr else { return description }
        return switch name {
        case "clear": localized("Start a new conversation")
        case "model": localized("Choose the model")
        case "effort": localized("Choose the effort")
        case "fast": localized("Turn Fast mode on or off")
        default: description
        }
    }

    /// Alone it is a menu's, not text.
    var opensMenu: Bool { fromCondr && ["model", "effort", "fast"].contains(name) }
}

extension [ChatPart] {
    /// A message's text, a file it names as it was typed.
    nonisolated var text: String {
        compactMap { part in
            switch part {
            case .text(let text), .mention(let text): text
            case .reference(let path, _): "@" + path
            case .file, .image: nil
            }
        }.joined()
    }

    /// What its bubble shows of the text, each Member it names a link, and whether that is only
    /// the beginning.
    nonisolated var bubble: (text: AttributedString, isCut: Bool) {
        var all = AttributedString()
        for part in self {
            var run = AttributedString([part].text)
            if case .mention(let name) = part {
                var link = URLComponents()
                (link.scheme, link.path) = (memberScheme, String(name.dropFirst()))
                run.link = link.url
            }
            all += run
        }
        let letters = all.characters
        guard let first = letters.firstIndex(where: { !$0.isWhitespace }),
            let last = letters.lastIndex(where: { !$0.isWhitespace })
        else { return (AttributedString(), false) }
        let text = String(letters[first...last])
        guard let start = beginning(of: text) else {
            return (AttributedString(all[first...last]), false)
        }
        // Its last letter is the sign that there is more.
        let end = letters.index(first, offsetBy: start.count - 1)
        return (AttributedString(all[first..<end]) + AttributedString("…"), true)
    }

    /// A message in one run of words, the files with it by their names.
    nonisolated var words: String {
        map { if case .file(let path) = $0 { fileName(path) } else { [$0].text } }.joined()
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    nonisolated var images: [ChatImage] {
        compactMap { if case .image(let image) = $0 { image } else { nil } }
    }

    nonisolated var files: [String] {
        compactMap { if case .file(let path) = $0 { path } else { nil } }
    }
}

/// The beginning of a long message, which its bubble shows instead; none where it is short.
nonisolated func beginning(of text: String) -> String? {
    let (lines, letters) = (18, 900)
    var end = text.index(text.startIndex, offsetBy: letters, limitedBy: text.endIndex)
    var breaks = 0
    for index in text.indices where text[index].isNewline {
        breaks += 1
        if breaks == lines {
            end = min(end ?? text.endIndex, index)
            break
        }
    }
    guard let end, end < text.endIndex else { return nil }
    return text[..<end].trimmingCharacters(in: .whitespacesAndNewlines) + "…"
}

/// Text a program wrote, without the codes that move a terminal's cursor or colour it.
nonisolated func withoutEscapes(_ text: String) -> String {
    guard text.contains("\u{1b}") || text.contains("\r") else { return text }
    return text.replacing(
        /\u{1b}\[[0-9;?]*[ -\/]*[@-~]|\u{1b}\][^\u{7}\u{1b}]*(?:\u{7}|\u{1b}\\)|\u{1b}[@-_]/,
        with: ""
    )
    .replacing("\r\n", with: "\n")
}

/// When a Turn ended: the time today, with the day before that.
nonisolated func moment(_ milliseconds: UInt64) -> String {
    let date = Date(timeIntervalSince1970: Double(milliseconds) / 1000)
    let today = Calendar.current.isDateInToday(date)
    var style = Date.FormatStyle(date: today ? .omitted : .abbreviated, time: .shortened)
    style.locale = .spoken
    return date.formatted(style)
}
