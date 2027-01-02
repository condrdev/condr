import CondrKit
import Foundation
import Synchronization
import UIKit

/// The sample Chat: what is asked in it can be answered and what is written shows, and none of
/// it goes anywhere. `-chat <state>` opens one of its other states, for design review and the
/// UI tests.
nonisolated enum DemoChatState: String {
    /// Waits for a command to be allowed, then asks a question, then shows its plan.
    case asks
    case edit, question, several, secret, plan, long
    case working, answering, queued, paused
    case done, editing, text, failed, lost, unconfirmed, marks
    /// Steps that gave images, one of which is gone.
    case images
    /// A Turn of a great many steps.
    case many
    /// The same, and its Agent goes on to write.
    case writing
    /// A Member of the sample group chat, at work or with a command that is asked about.
    case member, migrate, fixture
    case empty, trust, missing, signin, old, held, gone, failedstart, updating, restoring

    static var launched: DemoChatState {
        UserDefaults.standard.string(forKey: "chat").flatMap(DemoChatState.init(rawValue:)) ?? .asks
    }
}

nonisolated final class DemoChat: Chat, @unchecked Sendable {
    private struct State {
        var order: [String] = []
        var rows: [String: ChatRowContent] = [:]
        var now: ChatNow
        var queue = ChatQueue(messages: [], paused: nil, goesOn: false)
        var requests: [ChatRequest] = []
        /// What it asks once those are answered.
        var next: [ChatRequest] = []
        /// Those of each row.
        var steps: [String: [ChatStep]] = [:]
        var images: [String: Data] = [:]
        var said: Set<String> = []
        var isMember = false
        var count = 0

        /// A row of `steps`, told by the one there is to tell of or by `counts`.
        mutating func add(
            _ steps: [ChatStep], counts: [ChatStepCount] = [], failed: UInt32 = 0,
            atWork: ChatWork? = nil
        ) {
            let id = "steps:" + steps[0].id
            let told = steps.first { $0.kind != .thought } ?? steps[0]
            self.steps[id] = steps
            add(
                .steps(
                    line: counts.isEmpty
                        ? .step(step: told)
                        : .group(kind: steps[0].kind, purpose: nil, counts: counts, failed: failed),
                    atWork: atWork != nil,
                    status: atWork != nil || told.status == .running ? .running : .completed,
                    waits: false, now: atWork, only: steps.count == 1 ? steps[0].id : nil,
                    images: steps.flatMap { DemoChat.images(of: $0) }), id: id)
        }

        mutating func add(_ content: ChatRowContent, id: String? = nil) {
            count += 1
            let id = id ?? "row\(count)"
            order.append(id)
            rows[id] = content
        }

        /// The Turn under way ends, and with it what only a present one shows.
        mutating func endTurn(_ status: ChatStepStatus = .interrupted) {
            (now.running, now.working, now.todo, now.subagents) = (false, false, [], [])
            order.removeAll { $0 == DemoChat.present }
            for (id, row) in rows {
                guard case .steps(_, true, _, _, _, let only, let images) = row,
                    var step = steps[id]?.first
                else { continue }
                (step.status, step.endedAt) = (status, step.startedAt.map { $0 + 24_000 })
                steps[id] = [step]
                rows[id] = .steps(
                    line: .step(step: step), atWork: false, status: status, waits: false, now: nil,
                    only: only, images: images)
            }
        }

        /// Lets go of a message and of all that came after it.
        mutating func goBack(to row: String) {
            guard let at = order.firstIndex(of: row) else { return }
            order.removeSubrange(at...)
            endTurn()
            (requests, next) = ([], [])
        }
    }

    private let state: Mutex<State>
    /// Says that there is something to take, and what the Agent does by now.
    private let changed: @Sendable (AgentStatus) -> Void

    init(_ shown: DemoChatState, changed: @escaping @Sendable (AgentStatus) -> Void) {
        self.changed = changed
        state = Mutex(Self.state(shown))
        super.init(noHandle: Chat.NoHandle())
        if shown == .writing { Task { [weak self] in await self?.write() } }
    }

    /// Writes one answer after another, a few words at a time.
    private func write() async {
        for at in 0... {
            try? await Task.sleep(for: .milliseconds(100))
            change { state in
                let words = (0...at % 40).map { "word \($0) of answer \(at / 40)" }
                    .joined(separator: ", ")
                state.rows["writing\(at / 40)"] = .answer(
                    blocks: [Self.text(words)], running: true, cut: nil, foot: nil)
                if at.isMultiple(of: 40) { state.order.append("writing\(at / 40)") }
            }
        }
    }

    @available(*, unavailable)
    required init(unsafeFromHandle handle: UInt64) { fatalError() }

    private func change<Answer>(_ change: (inout sending State) -> sending Answer) -> Answer {
        defer { changed(status) }
        return state.withLock(change)
    }

    var status: AgentStatus {
        state.withLock { state in
            if !state.requests.isEmpty { return .blocked }
            if state.now.running { return .working }
            if case .problem(let kind, _, _, _, _, _, _) = state.now.phase {
                return kind == .folderNotTrusted ? .blocked : .error
            }
            if case .outcome(.failed, _, _, _, _, _) = state.order.last.flatMap({ state.rows[$0] })
            {
                return .error
            }
            return .idle
        }
    }

    // MARK: What there is

    override func take() -> ChatChanges {
        state.withLock { state in
            ChatChanges(
                order: state.order,
                rows: state.order.compactMap { id in
                    state.rows[id].map { ChatRow(id: id, content: $0) }
                }, grown: [], now: state.now, queue: state.queue, requests: state.requests,
                offer: Self.offer, steps: true)
        }
    }

    override func steps(row: String) -> [ChatStep] {
        state.withLock { $0.steps[row] ?? [] }
    }

    override func step(id: String) -> ChatStepContent? {
        guard
            let step = state.withLock({ $0.steps.values.joined().first { $0.id == id } })
        else { return nil }
        var content = ChatStepContent(
            step: step, blocks: [], input: "", output: "", diffs: [], images: [], todo: [],
            request: nil, steps: [], cut: nil)
        switch step.kind {
        case .thought:
            content.blocks = [
                Self.text(
                    "The Pane drops its content as soon as a Bootstrap comes and draws the new one a moment later. Keeping the old content until then should be enough."
                )
            ]
        case .edit: content.diffs = [Self.diff(step.title)]
        case .run:
            content.input = step.title
            content.output =
                step.id == Self.serving.step
                ? "ready in 420 ms\n\nLocal  http://localhost:4321/\nGET / 200 in 38 ms\n"
                : step.exitCode == 101
                    ? "error: unused variable: `resumed`\n  --> crates/condr-client/src/model.rs:88:13\n"
                    : """
                    running 4 tests
                    test preview_pane::tests::keeps_scroll_after_replace ... ok
                    test preview_pane::tests::marks_stale_on_reconnect ... ok
                    test preview_pane::tests::drops_stale_after_answer ... ok
                    test preview_pane::tests::shows_images_from_server ... ok

                    test result: ok. 4 passed; 0 failed; finished in 0.41s
                    """
        case .todo: content.todo = Self.todo
        case .subagent:
            content.input = "Look for other Panes that clear their content on a Bootstrap."
            content.steps = [Self.looked[1], Self.edited]
        default: content.input = step.title
        }
        content.images = Self.images(of: step)
        return content
    }

    override func changedFile(turn: String, path: String) -> [ChatDiff] { [Self.diff(path)] }

    override func text(row: String) -> String? {
        state.withLock { state in
            switch state.rows[row] {
            case .message(_, let parts, _, _, _, _, _, _): parts.text
            case .answer(let blocks, _, _, _): blocks.map(\.plain).joined(separator: "\n\n")
            default: nil
            }
        }
    }

    override func image(id: String) throws -> Data {
        if let known = state.withLock({ $0.images[id] }) { return known }
        if id == "shot-gone" { throw MobileError.Refused(message: "it was removed") }
        // Those of a phone among those of a window.
        let size =
            id.hasSuffix("phone")
            ? CGSize(width: 500, height: 900) : CGSize(width: 900, height: 700)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: size, format: format).pngData { context in
            let colors = [UIColor.systemIndigo.cgColor, UIColor.systemTeal.cgColor] as CFArray
            if let gradient = CGGradient(colorsSpace: nil, colors: colors, locations: nil) {
                context.cgContext.drawLinearGradient(
                    gradient, start: .zero, end: CGPoint(x: size.width, y: size.height), options: []
                )
            }
        }
    }

    // MARK: What is done to it

    override func answer(request: String, answer: ChatAnswer) throws {
        change { state in
            guard state.requests.first?.id == request else { return }
            state.requests.removeFirst()
            if case .deny = answer, state.next.first.map({ $0.id != "question" }) != true {
                state.next = []
            }
            if state.next.isEmpty {
                // A Member goes on with what it was at.
                if !state.isMember { Self.finish(&state) }
            } else {
                state.requests = [state.next.removeFirst()]
            }
        }
    }

    override func wholeRequest(request: String) throws {}

    override func send(parts: [ChatPart], steer: Bool) throws -> ChatSent {
        change { state in
            if state.now.running, !steer {
                state.count += 1
                state.queue.messages.append(
                    ChatQueued(
                        id: "queued\(state.count)", parts: parts, cut: false, sender: nil,
                        command: false, edits: nil))
                return .queued(ahead: UInt32(state.queue.messages.count - 1))
            }
            Self.receive(parts, &state)
            return .delivered
        }
    }

    /// What is under way has left something running, which is asked about.
    override func sendEdited(row: String, parts: [ChatPart], endOthers: Bool) throws -> ChatSent {
        if !endOthers, state.withLock({ $0.now.running }) {
            throw MobileError.OtherProcesses(message: "vite")
        }
        return change { state in
            state.goBack(to: row)
            Self.receive(parts, &state)
            return .delivered
        }
    }

    override func filesStay(row: String) -> Bool {
        state.withLock { state in
            state.order.drop { $0 != row }.contains { id in
                if case .files = state.rows[id] { true } else { false }
            }
        }
    }

    override func fork(row: String) throws -> UInt64 {
        throw MobileError.Refused(message: DemoClient.refusal)
    }

    override func takeBack(message: String) throws -> [ChatPart] {
        change { state in
            let parts = state.queue.messages.first { $0.id == message }?.parts ?? []
            state.queue.messages.removeAll { $0.id == message }
            return parts
        }
    }

    override func sendNow(message: String) throws {
        change { state in
            guard let queued = state.queue.messages.first(where: { $0.id == message }) else {
                return
            }
            state.queue.messages.removeAll { $0.id == message }
            state.add(Self.message(queued.parts))
        }
    }

    override func sendAgain(message: String) throws -> ChatSent {
        change { state in
            for (id, row) in state.rows {
                if case .message(message, let parts, _, _, _, true, _, _) = row {
                    state.rows[id] = Self.message(parts)
                }
            }
            return .delivered
        }
    }

    override func interrupt() throws {
        change { state in
            state.endTurn()
            state.requests = []
            state.next = []
            state.add(Self.outcome(.interrupted))
            if !state.queue.messages.isEmpty {
                state.queue.paused = .interrupted
                state.queue.goesOn = true
            }
        }
    }

    override func stopStep(step: String) throws {
        change { state in
            state.now.subagents.removeAll { $0.step == step }
            state.now.background.removeAll { $0.step == step }
            let id = "steps:" + step
            guard var stopped = state.steps[id]?.first else { return }
            (stopped.status, stopped.endedAt) = (.interrupted, Self.start + 200_000)
            state.steps[id] = [stopped]
            state.rows[id] = .steps(
                line: .step(step: stopped), atWork: false, status: .interrupted, waits: false,
                now: nil, only: step, images: [])
        }
    }

    override func goOn() throws {
        change { state in
            state.now.phase = .ready
            state.queue.paused = nil
            state.queue.goesOn = false
            for (id, row) in state.rows {
                if case .outcome(let outcome, let by, let took, let detail, let cut, true) = row {
                    state.rows[id] = .outcome(
                        outcome: outcome, by: by, took: took, detail: detail, cutByRestart: cut,
                        goesOn: false)
                }
            }
            let waiting = state.queue.messages
            state.queue.messages = []
            for queued in waiting {
                if let row = queued.edits { state.goBack(to: row) }
                Self.receive(queued.parts, &state)
            }
        }
    }

    override func trustFolder() throws { change { $0.now.phase = .ready } }
    override func setAgent(agent: String) throws {}
    override func setMode(mode: String) throws { change { $0.now.mode = mode } }
    override func setModel(model: String) throws { change { $0.now.model = model } }
    override func setEffort(effort: String) throws { change { $0.now.effort = effort } }
    override func setFast(on: Bool) throws { change { $0.now.fast = on } }
    override func setUltracode(on: Bool) throws { change { $0.now.ultracode = on } }
    override func loadEarlier() throws {}
    override func leave() {}

    override func searchFiles(query: String) throws -> [ChatFile] {
        [
            ChatFile(path: "crates/condr-gui/src/app/preview_pane.rs", folder: false),
            ChatFile(path: "crates/condr-gui/src/app/diff_pane.rs", folder: false),
            ChatFile(path: "crates/condr-client/src", folder: true),
            ChatFile(path: "docs/code-organization.md", folder: false),
        ].filter { query.isEmpty || $0.path.localizedCaseInsensitiveContains(query) }
    }

    override func uploadImage(image: Data, mime: String, name: String?) throws -> ChatPart {
        state.withLock { state in
            state.count += 1
            let id = "image\(state.count)"
            state.images[id] = image
            return .image(
                image: ChatImage(id: id, mime: mime, name: name, bytes: UInt64(image.count)))
        }
    }

    override func uploadFile(path: String) throws -> ChatPart {
        .file(path: "/tmp/condr/" + fileName(path))
    }

    private static func receive(_ parts: [ChatPart], _ state: inout State) {
        state.now.empty = false
        state.now.suggestion = []
        state.add(message(parts))
        state.add(
            .answer(
                blocks: [
                    text(
                        "This is sample data, so nothing was sent. Pair a computer to start a chat."
                    )
                ], running: false, cut: nil,
                foot: ChatFoot(took: nil, endedAt: nil, forks: true)))
    }

    /// What it was doing is done.
    private static func finish(_ state: inout State) {
        state.endTurn(.completed)
        state.now.suggestion = [.text(text: "Commit this and open a pull request")]
        state.add([edited2])
        state.add(checked, counts: [count(.run, 3)], failed: 1)
        state.add(answer)
        state.add(changes)
    }
}

// MARK: - Its content

nonisolated extension DemoChat {
    private static let start = UInt64(Date.now.timeIntervalSince1970 * 1000) - 240_000

    private static func now(_ phase: ChatPhase = .ready, empty: Bool = false) -> ChatNow {
        ChatNow(
            updating: false, ended: nil, empty: empty, earlier: .nothing, phase: phase,
            running: false,
            todo: [], subagents: [], background: [], stopsSteps: true, mode: "edits",
            model: "large", effort: "high",
            fast: false, ultracode: false,
            context: empty ? nil : ChatContext(used: 44_000, total: 200_000), working: false,
            steers: false, handsOver: !empty, takesImages: true, suggestion: [])
    }

    private static let offer = ChatOffer(
        modes: [
            ChatChoice(id: "ask", label: "Ask before edits", description: nil),
            ChatChoice(id: "edits", label: "Accept edits", description: nil),
            ChatChoice(id: "plan", label: "Plan", description: nil),
        ],
        models: ["Large", "Small"].map { name in
            ChatModelChoice(
                id: name.lowercased(), label: name,
                description: name == "Large" ? "For hard problems" : "For quick answers",
                efforts: ["Low", "Medium", "High"].map {
                    ChatChoice(id: $0.lowercased(), label: $0, description: nil)
                },
                fast: name == "Large"
                    ? ChatChoice(id: "fast", label: "Fast", description: nil) : nil,
                takesImages: true)
        },
        commands: [
            ChatCommand(
                name: "review", description: "Review the changes in this branch",
                hint: "[pull request]", fromCondr: false),
            ChatCommand(
                name: "compact", description: "Shorten the conversation so far",
                hint: "[instructions]", fromCondr: false),
            ChatCommand(name: "clear", description: nil, hint: nil, fromCondr: true),
            ChatCommand(name: "model", description: nil, hint: nil, fromCondr: true),
            ChatCommand(name: "effort", description: nil, hint: nil, fromCondr: true),
            ChatCommand(name: "fast", description: nil, hint: nil, fromCondr: true),
        ], compacts: true, ultracode: true)

    private static let todo = [
        ChatTodo(text: "Find where the content is dropped", status: .completed),
        ChatTodo(text: "Keep it until the new one is here", status: .completed),
        ChatTodo(text: "Do the same in the Diff Pane", status: .running),
        ChatTodo(text: "Add a test for a reconnect", status: .pending),
        ChatTodo(text: "Run clippy", status: .pending),
    ]

    private static func step(
        _ id: String, _ kind: ChatStepKind, _ title: String, seconds: UInt64 = 0,
        status: ChatStepStatus = .completed, added: UInt32 = 0, deleted: UInt32 = 0,
        exit: Int32? = nil
    ) -> ChatStep {
        ChatStep(
            id: id, kind: kind, tool: "", title: title, status: status, startedAt: start,
            endedAt: status == .running ? nil : start + seconds * 1000, added: added,
            deleted: deleted, exitCode: exit, answer: nil)
    }

    /// The row of the Turn under way.
    fileprivate static let present = "running"

    private static let looked = [
        step("thought", .thought, "", seconds: 4),
        step("read", .read, "crates/condr-gui/src/app/preview_pane.rs"),
    ]
    private static let edited = step(
        "edit", .edit, "crates/condr-gui/src/app/preview_pane.rs", added: 3, deleted: 2)
    private static let subagent = step("agent", .subagent, "Check the other Panes", seconds: 38)
    /// A command that goes on whatever its Turn does.
    private static let serving = ChatRunningStep(
        step: "serve", title: "Run the dev server", stopping: false)
    private static let edited2 = step(
        "edit2", .edit, "crates/condr-gui/src/app/diff_pane.rs", added: 2, deleted: 1)
    private static let checked = [
        step("test", .run, "cargo test -p condr-gui preview_pane", seconds: 24, exit: 0),
        step(
            "clippy", .run, "cargo clippy --all-targets", seconds: 11, status: .failed, exit: 101),
        step("clippy2", .run, "cargo clippy --all-targets", seconds: 9, exit: 0),
    ]

    private static let shots = ["before", "after", "phone", "gone", "light"].map {
        step("shot-\($0)", .read, "/tmp/shots/\($0).png")
    }

    /// What a step showed.
    fileprivate static func images(of step: ChatStep) -> [ChatImage] {
        guard step.id.hasPrefix("shot-") else { return [] }
        return [
            ChatImage(id: step.id, mime: "image/png", name: fileName(step.title), bytes: 8_000)
        ]
    }

    private static func count(_ kind: ChatStepKind, _ count: UInt32) -> ChatStepCount {
        ChatStepCount(kind: kind, tool: "", count: count)
    }

    private static func outcome(
        _ outcome: TurnOutcome, took: UInt64? = 192_000, detail: String? = nil,
        cutByRestart: Bool = false, goesOn: Bool = false
    ) -> ChatRowContent {
        .outcome(
            outcome: outcome, by: nil, took: took, detail: detail, cutByRestart: cutByRestart,
            goesOn: goesOn)
    }

    /// `text` with its `code` and **bold** parts.
    static func rich(_ text: String) -> RichText {
        var plain = ""
        var spans: [TextSpan] = []
        for (index, part) in text.split(separator: "`", omittingEmptySubsequences: false)
            .enumerated()
        {
            let pieces =
                index.isMultiple(of: 2)
                ? part.split(separator: "**", omittingEmptySubsequences: false) : [part]
            for (inner, piece) in pieces.enumerated() {
                let start = UInt32(plain.utf16.count)
                plain += piece
                let style: TextStyle? =
                    index.isMultiple(of: 2) ? (inner.isMultiple(of: 2) ? nil : .bold) : .code
                if let style {
                    spans.append(
                        TextSpan(start: start, end: UInt32(plain.utf16.count), style: style))
                }
            }
        }
        return RichText(text: plain, spans: spans)
    }

    private static func text(_ words: String, _ id: UInt32 = 0) -> ChatBlock {
        ChatBlock(id: id, insets: [], marker: nil, content: .paragraph(text: rich(words)))
    }

    private static func item(
        _ words: String, _ id: UInt32, _ marker: ChatListMarker = .bullet, depth: Int = 1
    ) -> ChatBlock {
        ChatBlock(
            id: id, insets: Array(repeating: .list, count: depth), marker: marker,
            content: .paragraph(text: rich(words)))
    }

    private static func message(
        _ parts: [ChatPart], sender: ChatSender? = nil, unconfirmed: Bool = false,
        editing: ChatEditing = .possible
    ) -> ChatRowContent {
        .message(
            message: "message", parts: parts, sender: sender, at: start, steered: false,
            unconfirmed: unconfirmed, sending: false, editing: editing)
    }

    private static let picture = ChatImage(
        id: "sample", mime: "image/png", name: "flicker.png", bytes: 8_000)

    private static let answer = ChatRowContent.answer(
        blocks: [
            text("Fixed. The Pane no longer flickers when it connects again."),
            item(
                "The Preview Pane marks its content as stale and keeps it, scroll position and all, until the new one is here.",
                1),
            item("The Diff Pane was written the same way, so I changed it too.", 2),
            item("A new test, `marks_stale_on_reconnect`, covers both.", 3),
            text("All tests and clippy pass. I did not run it on Windows.", 4),
        ], running: false, cut: nil,
        foot: ChatFoot(took: 192_000, endedAt: start + 192_000, forks: true))

    private static let changes = ChatRowContent.files(
        turn: "then",
        files: [
            ChangedFile(
                path: "crates/condr-gui/src/app/preview_pane.rs", change: .modified, added: 3,
                deleted: 2),
            ChangedFile(
                path: "crates/condr-gui/src/app/diff_pane.rs", change: .modified, added: 2,
                deleted: 1),
        ], added: 5, deleted: 3)

    private static func diff(_ path: String) -> ChatDiff {
        let lines: [(ChatDiffLineKind, String)] = [
            (.context, "    pub fn apply_bootstrap(&mut self, bootstrap: Bootstrap) {"),
            (.removed, "        self.sequence = bootstrap.sequence;"),
            (.removed, "        self.content.clear();"),
            (.added, "        let resumed = self.epoch == Some(bootstrap.epoch);"),
            (.added, "        self.sequence = bootstrap.sequence;"),
            (.added, "        self.content.stale = resumed;"),
            (.context, "        self.session = Some(bootstrap.session);"),
            (.gap, ""),
            (.context, "    }"),
        ]
        return ChatDiff(
            file: ChangedFile(path: path, change: .modified, added: 3, deleted: 2), oldPath: nil,
            lines: lines.enumerated().map {
                ChatDiffLine(
                    kind: $1.0, oldNumber: UInt32($0 + 84), newNumber: UInt32($0 + 84), text: $1.1)
            })
    }

    private static func option(
        _ id: String, _ meaning: ChatOptionMeaning, _ label: String? = nil, _ rule: ChatRule? = nil
    ) -> ChatOption {
        ChatOption(id: id, meaning: meaning, label: label, rule: rule)
    }

    private static func request(_ id: String, _ content: ChatRequestContent) -> ChatRequest {
        ChatRequest(id: id, content: content, blocking: true, whole: true)
    }

    private static let push = request(
        "push",
        .permission(
            kind: .run, tool: "Bash", title: "Push the branch", reason: nil,
            input: "git push origin preview-reconnect", diffs: [],
            options: [
                option("yes", .allowOnce),
                option(
                    "always", .allowAlways, nil,
                    ChatRule(text: "git push origin:*", reach: .folder, inTerminal: true)),
                option("no", .denyOnce),
            ]))

    private static let edit = request(
        "edit",
        .permission(
            kind: .edit, tool: "Edit", title: "crates/condr-client/src/model.rs", reason: nil,
            input: "", diffs: [diff("crates/condr-client/src/model.rs")],
            options: [
                option("yes", .allowOnce),
                option("mode", .allowAlways, "Allow all edits in this conversation"),
                option("no", .denyOnce),
            ]))

    private static let long = request(
        "long",
        .permission(
            kind: .run, tool: "Bash", title: "Try the change on every platform",
            reason: "It runs outside the sandbox",
            input: (1...40).map { "cargo test -p condr-gui preview_pane::case_\($0) --release" }
                .joined(separator: " &&\n"), diffs: [],
            options: [option("yes", .allowOnce), option("no", .denyOnce)]))

    private static func question(
        _ id: String, _ text: String, _ options: [(String, String?)], multiple: Bool = false,
        own: Bool = true, secret: Bool = false, required: Bool = false
    ) -> ChatQuestion {
        ChatQuestion(
            id: id, header: nil, text: text,
            options: options.map {
                ChatQuestionOption(id: $0.0, label: $0.0, description: $0.1, preview: [])
            }, multiple: multiple, ownWords: own, format: .text, secret: secret, required: required)
    }

    private static let stale = question(
        "stale", "How should stale content look?",
        [
            ("As it always does", "It lasts less than a second (recommended)"),
            ("Dimmed", "As a terminal does while it is disconnected"),
            ("With a spinner in the title", "One more state to draw"),
        ])

    private static let panes = question(
        "panes", "Which other Panes should do the same?",
        [("Diff", nil), ("Git Graph", nil), ("Files", nil)], multiple: true)

    private static let plan = request(
        "plan",
        .plan(
            blocks: [
                ChatBlock(
                    id: 0, insets: [], marker: nil,
                    content: .heading(level: 3, text: rich("No flicker on a reconnect"))),
                item(
                    "`preview_pane.rs`: mark the content as stale on a Bootstrap, do not clear it.",
                    1),
                item("`diff_pane.rs`: the same.", 2),
                item(
                    "Test: disconnect, connect again, and the old content stays until the new one comes.",
                    3),
                ChatBlock(
                    id: 4, insets: [], marker: nil,
                    content: .heading(level: 3, text: rich("Left out"))),
                item("No change to the protocol, no new request.", 5),
            ],
            options: [
                option("yes", .allowOnce), option("edits", .allowWithEdits),
                option("no", .denyOnce),
            ]))

    private static let running = step(
        "running", .run, "cargo test -p condr-gui preview_pane", status: .running)

    /// The row of the second message, and what it says.
    static let second = "second"
    static let secondParts: [ChatPart] = [
        .image(image: picture),
        .text(text: "Do the first, and add a test while you are at it."),
    ]

    /// The conversation so far, whose last Turn goes on.
    private static func working(
        held: Bool = false, editing: ChatEditing = .possible
    ) -> State {
        var state = State(now: now())
        state.add(
            message(
                [.text(text: "The Preview Pane flickers when a Device connects again. Why?")],
                editing: editing))
        state.add([
            step("thought0", .thought, "", seconds: 6),
            step("read0", .read, "crates/condr-gui/src/app/session.rs"),
        ])
        state.add(
            .answer(
                blocks: [
                    text("A Bootstrap clears the Pane before its new content is here:"),
                    ChatBlock(
                        id: 1, insets: [], marker: nil,
                        content: .code(
                            language: "rust",
                            text:
                                "fn settle_bootstrap(&mut self, key: ConnectionKey) {\n    self.preview.clear();           // the old content goes\n    self.request_preview(key, cx);  // the new one comes later\n}\n"
                        )),
                    text("There are two ways out:", 2),
                    item(
                        "**Keep the old content**, marked as stale, until the new one is here. The scroll position stays too.",
                        3),
                    item("Show a placeholder. That is simpler, but it still flickers.", 4),
                    text("I suggest the first.", 5),
                ], running: false, cut: nil,
                foot: ChatFoot(took: 21_000, endedAt: start + 21_000, forks: true)))
        state.add(message(secondParts, editing: editing), id: second)
        state.add(looked)
        state.add([edited])
        state.add(
            .answer(
                blocks: [
                    text(
                        "The old content now stays until the new one is here. I am writing the test, and have a subagent look at the other viewers."
                    )
                ], running: false, cut: nil, foot: nil))
        state.add([step(serving.step, .run, "npm run dev", status: .running)])
        state.add([subagent])
        state.add([running], counts: [count(.run, 1)], atWork: .command(text: running.title))
        state.add(.running(startedAt: start, held: held), id: present)
        (state.now.running, state.now.working) = (true, true)
        state.now.todo = todo
        state.now.background = [serving]
        state.now.steers = true
        state.now.handsOver = false
        return state
    }

    private static func asking(_ request: ChatRequest, then next: [ChatRequest] = []) -> State {
        var state = working(held: true)
        state.now.steers = false
        state.requests = [request]
        state.next = next
        return state
    }

    private static func ended(_ rows: ChatRowContent..., editing: ChatEditing = .possible)
        -> State
    {
        var state = working(editing: editing)
        state.endTurn()
        state.now.steers = false
        state.now.handsOver = true
        for row in rows { state.add(row) }
        return state
    }

    private static func trouble(
        _ kind: ChatProblem, _ message: String = "", needed: String? = nil, found: String? = nil,
        pane: UInt64? = nil
    ) -> ChatPhase {
        let fills = [.folderNotTrusted, .notInstalled, .notSignedIn, .tooOld].contains(kind)
        let stuck = [.heldElsewhere, .conversationGone, .handoverFailed].contains(kind)
        return .problem(
            kind: kind, message: message, needed: needed, found: found, pane: pane,
            fillsPage: fills, canWrite: !stuck)
    }

    private static func member(_ said: String, _ asks: ChatRequest? = nil) -> State {
        var state = State(now: now())
        state.isMember = true
        state.add(
            message(
                [.text(text: said)],
                sender: ChatSender(kind: .group, name: "lead", origin: .server),
                editing: .no))
        let step = step("present", .edit, "auth/session.rs", status: .running)
        state.add([DemoChat.step("found", .search, "return_to")])
        state.add([step], atWork: .step(step: step))
        state.add(.running(startedAt: start, held: asks != nil), id: present)
        (state.now.running, state.now.working, state.now.handsOver) = (true, true, false)
        state.requests = [asks].compactMap(\.self)
        return state
    }

    private static func command(
        _ id: String, _ input: String, rule: String, at: UInt64
    ) -> ChatRequest {
        var request = request(
            id,
            .permission(
                kind: .run, tool: "Bash", title: input, reason: nil, input: input, diffs: [],
                options: [
                    option("yes", .allowOnce),
                    option(
                        "always", .allowAlways, nil,
                        ChatRule(text: rule, reach: .folder, inTerminal: true)),
                    option("no", .denyOnce),
                ]))
        request.at = start + at
        return request
    }

    private static func state(_ shown: DemoChatState) -> State {
        let empty = { (phase: ChatPhase) in State(now: now(phase, empty: true)) }
        switch shown {
        case .asks:
            return asking(
                push,
                then: [request("question", .question(message: nil, questions: [stale])), plan])
        case .edit: return asking(edit)
        case .long: return asking(long)
        case .question:
            return asking(request("question", .question(message: nil, questions: [stale])))
        case .several:
            return asking(
                request("question", .question(message: nil, questions: [stale, panes])))
        case .secret:
            return asking(
                request(
                    "question",
                    .question(
                        message: "The registry asks who you are.",
                        questions: [
                            question("token", "Access token", [], secret: true, required: true)
                        ])))
        case .plan: return asking(plan)
        case .working: return working()
        case .answering:
            var state = working()
            state.endTurn(.completed)
            (state.now.running, state.now.working) = (true, true)
            state.add(
                .answer(
                    blocks: [text("The tests pass. Now the Diff Pane, which was")], running: true,
                    cut: nil, foot: nil))
            state.add(.running(startedAt: start, held: false), id: present)
            return state
        case .queued, .paused:
            var state =
                shown == .queued
                ? working()
                : ended(outcome(.interrupted))
            state.queue.messages = [
                ChatQueued(
                    id: "a",
                    parts: [.text(text: "Once the tests pass, commit it with a clear message")],
                    cut: false, sender: nil, command: false, edits: nil),
                ChatQueued(
                    id: "b", parts: [.text(text: "Then have a look at the Team log")], cut: false,
                    sender: ChatSender(kind: .agent, name: "reviewer", origin: .cli),
                    command: false, edits: nil),
            ]
            if shown == .paused {
                (state.queue.paused, state.queue.goesOn) = (.interrupted, true)
                state.queue.messages.insert(
                    ChatQueued(
                        id: "c", parts: [.text(text: "Show a placeholder instead")], cut: false,
                        sender: nil, command: false, edits: second), at: 0)
            }
            return state
        case .done, .editing:
            var state = working()
            finish(&state)
            (state.now.steers, state.now.handsOver) = (false, true)
            state.now.earlier = .dropped
            return state
        case .text: return ended(everyText)
        case .failed:
            return ended(
                outcome(.failed, detail: "API Error: 529 Overloaded", goesOn: true))
        case .lost:
            return ended(outcome(.lost, took: nil, cutByRestart: true, goesOn: true))
        case .unconfirmed:
            return ended(message([.text(text: "And check the Diff Pane too")], unconfirmed: true))
        case .marks:
            return ended(
                .marker(kind: .compacted, text: "", by: nil),
                .marker(
                    kind: .modeChanged, text: "plan",
                    by: ChatSender(kind: .user, name: nil, origin: .cli)),
                message(
                    [.text(text: "The tests on Linux pass now.")],
                    sender: ChatSender(kind: .agent, name: "tester", origin: .cli)),
                .marker(kind: .modelChanged, text: "Small", by: nil),
                .marker(kind: .processLost, text: "", by: nil),
                .unknown(summary: "holographic_note"),
                .unsupported(summary: "mcp/elicit: choose a colour"), editing: .compacted)
        case .images:
            var state = ended()
            state.add(shots, counts: [count(.read, 5)])
            state.add(answer)
            return state
        case .many, .writing:
            var state = working()
            state.endTurn(.completed)
            for at in 1...60 {
                state.add(
                    [
                        step("read\(at)", .read, "crates/condr-gui/src/app/part\(at).rs"),
                        step("search\(at)", .search, "content.clear"),
                    ], counts: [count(.read, 1), count(.search, 1)])
                state.add([
                    step(
                        "edit-\(at)", .edit, "crates/condr-gui/src/app/part\(at).rs", added: 3,
                        deleted: 2)
                ])
                if at.isMultiple(of: 4) {
                    state.add(
                        .answer(
                            blocks: [text("Part \(at) keeps its content too. On to the next.")],
                            running: false, cut: nil, foot: nil))
                }
            }
            finish(&state)
            return state
        case .member: return member(DemoGroup.found)
        case .migrate:
            return member(
                DemoGroup.found,
                command(
                    "migrate", "sqlx migrate run --database-url postgres://localhost/app_dev",
                    rule: "sqlx migrate:*", at: 1000))
        case .fixture:
            return member(
                DemoGroup.found,
                command(
                    "fixture", "docker compose up -d database", rule: "docker compose:*", at: 2000))
        case .empty: return empty(.ready)
        case .trust: return empty(trouble(.folderNotTrusted))
        case .missing: return empty(trouble(.notInstalled))
        case .signin: return empty(trouble(.notSignedIn, "Run /login in a terminal"))
        case .old: return empty(trouble(.tooOld, needed: "2.1.0", found: "1.9.3"))
        case .held:
            var state = ended(answer)
            state.now.phase = trouble(.heldElsewhere, pane: 1)
            return state
        case .gone:
            var state = ended(answer)
            state.now.phase = trouble(.conversationGone)
            return state
        case .failedstart:
            return State(
                now: now(trouble(.startFailed, "The process ended at once with exit code 1")))
        case .updating:
            var state = working()
            state.now.updating = true
            return state
        case .restoring:
            var state = State(now: now(.starting))
            state.now.earlier = .loading
            return state
        }
    }

    /// One of each block an answer can have.
    private static let everyText = ChatRowContent.answer(
        blocks: [
            ChatBlock(
                id: 0, insets: [], marker: nil,
                content: .heading(level: 1, text: rich("What changed"))),
            ChatBlock(
                id: 1, insets: [], marker: nil,
                content: .paragraph(
                    text: RichText(
                        text: "See the pull request, not the old notes, for 断开重连 in detail.",
                        spans: [
                            TextSpan(start: 8, end: 20, style: .link(target: "https://condr.dev")),
                            TextSpan(start: 26, end: 39, style: .strikethrough),
                            TextSpan(start: 45, end: 47, style: .bold),
                            TextSpan(start: 47, end: 49, style: .italic),
                        ]))),
            item("First, the model", 2, .number(number: 1)),
            item("its `sequence`", 3, .bullet, depth: 2),
            item("Then both Panes", 4, .number(number: 2)),
            item("Mark the content as stale", 5, .task(done: true)),
            item("Run it on Windows", 6, .task(done: false)),
            ChatBlock(
                id: 7, insets: [.quote], marker: nil,
                content: .paragraph(
                    text: rich("The scroll position must not move while the old content stays."))),
            ChatBlock(
                id: 8, insets: [], marker: nil,
                content: .table(
                    columns: [.leading, .trailing, .trailing],
                    header: ["Pane", "Before", "After"].map(rich),
                    rows: [["Preview", "210 ms", "0 ms"], ["Diff", "180 ms", "0 ms"]]
                        .map { $0.map(rich) })),
            ChatBlock(id: 9, insets: [], marker: nil, content: .rule),
            text("That is all.", 10),
        ], running: false, cut: 1_300_000,
        foot: ChatFoot(took: 8_000, endedAt: start + 8_000, forks: true))
}

nonisolated extension ChatBlock {
    var plain: String {
        switch content {
        case .paragraph(let text), .heading(_, let text): text.text
        case .code(_, let text): text
        case .table(_, let header, let rows):
            ([header] + rows).map { $0.map(\.text).joined(separator: "\t") }
                .joined(separator: "\n")
        case .rule: "---"
        }
    }
}
