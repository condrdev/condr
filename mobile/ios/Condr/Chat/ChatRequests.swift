import CondrKit
import SwiftUI

/// The fields of a Chat's page that take the keyboard.
enum ChatField { case message, reason, answer }

/// The Member that asks, in a group chat (ADR 0120), and the way to what the others do.
struct Asker {
    let name: String
    let kind: String
    /// Which it is of `total`.
    let at: Int
    let total: Int
    /// Turns to the one before it or after it.
    let turn: (Int) -> Void
    /// Opens the Member's page.
    let open: () -> Void
}

/// What is asked of the person, in the composer's place: what it is and, above that, who asks,
/// where that is not plain; the rest of the card is under it.
struct AskCard<Content: View>: View {
    let symbol: String
    let title: String
    /// How many wait behind it.
    var behind = 0
    var asker: Asker?
    let fold: () -> Void
    @ViewBuilder let content: Content
    @State private var armed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            head
            content
        }
        .padding(.top, 8)
        .padding(.bottom, 14)
        .glassEffect(.regular, in: .rect(cornerRadius: 30, style: .continuous))
        // A tap meant for what was here before is no answer.
        .allowsHitTesting(armed)
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            armed = true
        }
    }

    private var head: some View {
        VStack(spacing: 6) {
            Capsule().fill(.tertiary).frame(width: 36, height: 5).frame(height: 16)
                .allowsHitTesting(false)
            if let asker { line(asker) }
            HStack(alignment: .firstTextBaseline, spacing: 9) {
                Image(systemName: symbol).foregroundStyle(.red)
                Text(verbatim: title)
                Spacer(minLength: 0)
                if behind > 0 {
                    Text("And \(behind) more").font(.footnote).foregroundStyle(.secondary)
                }
            }
            .font(.headline)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .padding(.horizontal, 18)
            .allowsHitTesting(false)
        }
        .background(alignment: .top) {
            // Under the title too, or it would be too small for a finger.
            Button(action: fold) {
                Color.clear.frame(maxWidth: .infinity).frame(height: 44).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Minimize")
            .accessibilityIdentifier("foldRequest")
        }
        .contentShape(.rect)
        // Else the button under the finger would keep the drag.
        .simultaneousGesture(
            DragGesture(minimumDistance: 12).onEnded { drag in
                if drag.translation.height > 24 { fold() }
            })
    }

    private func line(_ asker: Asker) -> some View {
        HStack(spacing: 0) {
            Button(action: asker.open) {
                HStack(spacing: 7) {
                    AgentMark(kind: asker.kind).frame(width: 17, height: 17)
                    Text(verbatim: asker.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                }
                .reaches()
            }
            .accessibilityIdentifier("asker")
            Spacer(minLength: 8)
            if asker.total > 1 {
                turn("chevron.left", .previousAsked, -1, asker).accessibilityIdentifier(
                    "previousAsked")
                Text(verbatim: "\(asker.at) / \(asker.total)").font(.footnote).monospacedDigit()
                    .foregroundStyle(.secondary)
                    .allowsHitTesting(false)
                turn("chevron.right", .nextAsked, 1, asker).accessibilityIdentifier("nextAsked")
            }
        }
        .buttonStyle(.plain)
        .frame(minHeight: 30)
        .padding(.leading, 18)
        .padding(.trailing, asker.total > 1 ? 6 : 18)
    }

    private func turn(
        _ symbol: String, _ label: LocalizedStringResource, _ step: Int, _ asker: Asker
    ) -> some View {
        Button {
            asker.turn(step)
        } label: {
            Image(systemName: symbol).font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
                .frame(width: 44, height: 30)
                .contentShape(Rectangle().inset(by: -7))
        }
        .accessibilityLabel(Text(label))
    }
}

/// What the Agent waits for, in the composer's place (ADR 0115): what it asks about scrolls by
/// itself, and the buttons stay in sight.
struct RequestCard: View {
    let request: ChatRequest
    /// How many wait behind it.
    var behind = 0
    var asker: Asker?
    let room: ChatRoom
    let agent: String
    /// How tall what it asks about may get.
    let most: CGFloat
    let field: FocusState<ChatField?>.Binding
    let fold: () -> Void
    @State private var tall: CGFloat = 0

    var body: some View {
        AskCard(
            symbol: request.symbol, title: request.title(agent, at: form.wrappedValue.at),
            behind: behind, asker: asker, fold: fold
        ) {
            switch request.content {
            case .question(let message, let questions):
                Questions(
                    request: request, message: message, questions: questions, room: room,
                    form: form, most: most, field: field, answer: answer)
            case .unknown(let summary):
                Text(verbatim: summary).font(.subheadline).foregroundStyle(.secondary)
                    .padding(.horizontal, 16)
                Button(.dismissQuestion) { answer(.deny(reason: nil)) }
                    .buttonStyle(ChoiceStyle(main: false))
                    .disabled(room.holds(request))
                    .padding(.horizontal, 16)
            case .permission, .plan:
                LaidOut(parts: request.parts, agent: agent, room: room) { tall = $0 }
                    .frame(height: min(most, max(40, tall + 8)))
                Missing(request: request, room: room)
                if form.wrappedValue.denying { reasonLine } else { choices }
            }
        }
    }

    private var isPlan: Bool { if case .plan = request.content { true } else { false } }

    /// The room has it, so that putting the card aside loses nothing.
    private var form: Binding<ChatForm> {
        Binding {
            room.forms[request.id] ?? ChatForm()
        } set: {
            room.forms[request.id] = $0
        }
    }

    private func answer(_ answer: ChatAnswer) {
        // Nothing is being typed any more that the next one could be in the way of.
        field.wrappedValue = nil
        room.answer(request.id, answer)
    }

    // MARK: Answers

    private var choices: some View {
        let options = request.options
        let main = options.first { $0.meaning == .allowOnce }
        let no = options.first { $0.meaning == .denyOnce }
        let apart = options.filter { $0.id != main?.id && $0.id != no?.id }
        let held = room.holds(request)
        return VStack(spacing: 12) {
            HStack(spacing: 10) {
                Button {
                    withAnimation(.snappy) { form.wrappedValue.denying = true }
                    field.wrappedValue = .reason
                } label: {
                    Text(verbatim: no?.title(plan: isPlan) ?? localized("Deny"))
                }
                .buttonStyle(ChoiceStyle(main: false))
                .accessibilityIdentifier("deny")
                if let main {
                    Button {
                        answer(.option(id: main.id))
                    } label: {
                        Text(verbatim: main.title(plan: isPlan) ?? localized("Allow"))
                    }
                    .buttonStyle(ChoiceStyle(main: true))
                    .disabled(held || !request.whole)
                    .accessibilityIdentifier("allow")
                }
            }
            ForEach(apart, id: \.id) { option in
                if let title = option.title(plan: isPlan) {
                    Button {
                        answer(.option(id: option.id))
                    } label: {
                        VStack(spacing: 2) {
                            Text(verbatim: title).font(.subheadline.weight(.medium))
                            if let rule = option.rule {
                                Text(verbatim: rule.text)
                                    .font(.system(.footnote, design: .monospaced))
                                    .foregroundStyle(.primary)
                                Text(verbatim: rule.place).font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .multilineTextAlignment(.center)
                        .lineLimit(3)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.borderless)
                    .disabled(held || option.allows && !request.whole)
                    .accessibilityIdentifier("option-\(option.id)")
                }
            }
        }
        .padding(.horizontal, 16)
    }

    private var reasonLine: some View {
        VStack(spacing: 10) {
            TextField(
                isPlan ? "Comment on the plan" : "Tell \(agent) what to do instead",
                text: form.reason, axis: .vertical
            )
            .lineLimit(1...4)
            .focused(field, equals: .reason)
            .padding(.horizontal, 16)
            .padding(.vertical, 11)
            .background(.fill.tertiary, in: .rect(cornerRadius: 20, style: .continuous))
            .accessibilityIdentifier("reason")
            HStack(spacing: 10) {
                Button("Back") { withAnimation(.snappy) { form.wrappedValue.denying = false } }
                    .buttonStyle(ChoiceStyle(main: false))
                Button {
                    answer(.deny(reason: form.wrappedValue.reason.nonEmpty))
                } label: {
                    Text(
                        verbatim: request.options.first { $0.meaning == .denyOnce }?
                            .title(plan: isPlan) ?? localized("Deny"))
                }
                .buttonStyle(ChoiceStyle(main: true))
                .disabled(room.holds(request))
                .accessibilityIdentifier("denyWithReason")
            }
        }
        .padding(.horizontal, 16)
    }
}

extension ChatRoom {
    /// No answer to it can go now.
    fileprivate func holds(_ request: ChatRequest) -> Bool {
        updating || answering.contains(request.id)
    }
}

/// That a Request is not all here, before which nothing of it can be allowed.
private struct Missing: View {
    let request: ChatRequest
    let room: ChatRoom

    var body: some View {
        if request.whole {
            EmptyView()
        } else if let reason = room.unread[request.id] {
            Notice(
                title: localized("The whole request could not be loaded"), detail: reason,
                tint: .red, action: "Retry"
            ) { room.fetchWhole(request.id) }
            .padding(.horizontal, 16)
        } else {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Loading the whole request").font(.footnote).foregroundStyle(.secondary)
            }
            .padding(.horizontal, 18)
        }
    }
}

/// One of a Request's buttons: as wide as its neighbour, the main one in the accent.
struct ChoiceStyle: ButtonStyle {
    let main: Bool
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.body.weight(.semibold))
            .lineLimit(2)
            .minimumScaleFactor(0.8)
            .multilineTextAlignment(.center)
            .foregroundStyle(main ? Color(.systemBackground) : .primary)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(
                main ? AnyShapeStyle(Color(.label)) : AnyShapeStyle(.fill.secondary), in: .capsule
            )
            .opacity(enabled ? (configuration.isPressed ? 0.7 : 1) : 0.35)
            .contentShape(.capsule)
    }
}

// MARK: - Questions

/// What was given to one question so far.
nonisolated struct ChatReply: Equatable {
    var chosen: [String] = []
    var words = ""

    /// Why it cannot be handed in; none when it can.
    func problem(_ question: ChatQuestion) -> LocalizedStringResource? {
        let words = words.trimmingCharacters(in: .whitespacesAndNewlines)
        if !words.isEmpty {
            switch question.format {
            case .text: break
            case .integer where Int(words) == nil: return "Enter a whole number"
            case .number where Double(words)?.isFinite != true: return "Enter a number"
            case .integer, .number: break
            }
        }
        if question.required, chosen.isEmpty, words.isEmpty { return "An answer is required" }
        return nil
    }

    /// The options by id, then one's own words; nothing for a question passed over.
    func answers(_ question: ChatQuestion) -> ChatQuestionAnswer? {
        let trimmed = words.trimmingCharacters(in: .whitespacesAndNewlines)
        let own = question.format == .text ? words : trimmed
        let given = chosen + (trimmed.isEmpty ? [] : [own])
        return given.isEmpty ? nil : ChatQuestionAnswer(question: question.id, answers: given)
    }

    mutating func choose(_ option: String, _ question: ChatQuestion) {
        if question.multiple {
            if let at = chosen.firstIndex(of: option) {
                chosen.remove(at: at)
            } else {
                // In the order they are asked in, whatever they were tapped in.
                let order = question.options.map(\.id)
                chosen = order.filter { $0 == option || chosen.contains($0) }
            }
        } else {
            chosen = [option]
            words = ""
        }
    }
}

/// One question after the other, answered together. There may be none, only something to agree
/// to.
private struct Questions: View {
    let request: ChatRequest
    let message: String?
    let questions: [ChatQuestion]
    let room: ChatRoom
    @Binding var form: ChatForm
    let most: CGFloat
    let field: FocusState<ChatField?>.Binding
    let answer: (ChatAnswer) -> Void
    @State private var tall: CGFloat = 0

    var body: some View {
        let at = form.at
        let question = questions.indices.contains(at) ? questions[at] : nil
        VStack(alignment: .leading, spacing: 12) {
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    if at == 0, let message = message?.nonEmpty {
                        Text(verbatim: message).textSelection(.enabled)
                    }
                    if let question {
                        // The card's title is the question itself where it has none.
                        if question.header?.nonEmpty != nil { Text(verbatim: question.text) }
                        ForEach(question.options, id: \.id) { option($0, question) }
                        if question.ownWords || question.options.isEmpty { own(question) }
                    }
                }
                .font(.subheadline)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { tall = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: min(most, max(40, tall)))
            if form.tried, let question, let problem = reply(question).problem(question) {
                Text(problem).font(.footnote).foregroundStyle(.red).padding(.horizontal, 18)
            }
            Missing(request: request, room: room)
            buttons(question).padding(.horizontal, 16)
        }
        .id(question?.id)
    }

    private func reply(_ question: ChatQuestion) -> ChatReply {
        form.replies[question.id] ?? ChatReply()
    }

    private func option(_ option: ChatQuestionOption, _ question: ChatQuestion) -> some View {
        let chosen = reply(question).chosen.contains(option.id)
        let on = question.multiple ? "checkmark.square.fill" : "largecircle.fill.circle"
        let off = question.multiple ? "square" : "circle"
        return Button {
            form.replies[question.id, default: ChatReply()].choose(option.id, question)
            if !question.multiple { field.wrappedValue = nil }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 11) {
                Image(systemName: chosen ? on : off)
                    .font(.body)
                    .foregroundStyle(chosen ? .primary : .secondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: option.label).font(.body)
                    if let words = option.description?.nonEmpty {
                        Text(verbatim: words).font(.footnote).foregroundStyle(.secondary)
                    }
                    if !option.preview.isEmpty { Preview(blocks: option.preview) }
                }
                Spacer(minLength: 0)
            }
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .frame(minHeight: 48)
            .background(.fill.tertiary, in: .rect(cornerRadius: 16, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(Color(.label), lineWidth: chosen ? 1.5 : 0)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .accessibilityIdentifier("answer-\(option.id)")
    }

    private func own(_ question: ChatQuestion) -> some View {
        let words = Binding {
            reply(question).words
        } set: { typed in
            form.replies[question.id, default: ChatReply()].words = typed
            // One answer is either an option or one's own words.
            if !question.multiple, !typed.isEmpty { form.replies[question.id]?.chosen = [] }
        }
        let prompt: LocalizedStringKey = question.options.isEmpty ? "Your answer" : "Something else"
        return Group {
            if question.secret {
                SecureField(prompt, text: words)
            } else {
                TextField(prompt, text: words, axis: .vertical).lineLimit(1...4)
                    .keyboardType(question.format == .text ? .default : .numbersAndPunctuation)
            }
        }
        .font(.body)
        .focused(field, equals: .answer)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(.fill.tertiary, in: .rect(cornerRadius: 16, style: .continuous))
        .accessibilityIdentifier("ownWords")
    }

    private func buttons(_ question: ChatQuestion?) -> some View {
        let last = form.at >= questions.count - 1
        let skips = question.map { !$0.required && reply($0).answers($0) == nil } == true
        return VStack(spacing: 8) {
            if questions.count > 1 {
                Text(verbatim: "\(form.at + 1) / \(questions.count)").font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            HStack(spacing: 10) {
                if form.at > 0 {
                    Button(.previousQuestion) {
                        form.tried = false
                        form.at -= 1
                    }
                    .buttonStyle(ChoiceStyle(main: false))
                    .accessibilityIdentifier("previousQuestion")
                } else {
                    Button(.dismissQuestion) { answer(.deny(reason: nil)) }
                        .buttonStyle(ChoiceStyle(main: false))
                        .disabled(room.holds(request))
                        .accessibilityIdentifier("dismissQuestion")
                }
                Button(last ? "Submit" : skips ? "Skip" : "Next") {
                    form.tried = question.flatMap { reply($0).problem($0) } != nil
                    guard !form.tried else { return }
                    field.wrappedValue = nil
                    if last { answer(questions.answer(form.replies)) } else { form.at += 1 }
                }
                .buttonStyle(ChoiceStyle(main: true))
                .disabled(last && (room.holds(request) || !request.whole))
                .accessibilityIdentifier("nextQuestion")
            }
        }
    }
}

extension [ChatQuestion] {
    /// What is handed in. Every one passed over is the Request turned away, but there may be
    /// none to pass over.
    nonisolated func answer(_ replies: [String: ChatReply]) -> ChatAnswer {
        let answers = compactMap { question in replies[question.id]?.answers(question) }
        return answers.isEmpty && !isEmpty ? .deny(reason: nil) : .answers(answers: answers)
    }
}

/// What an option would look like, to compare the options by.
private struct Preview: View {
    let blocks: [ChatBlock]
    @State private var tall: CGFloat = 60

    var body: some View {
        LaidOut(parts: [.blocks(blocks)], agent: "", room: nil) { tall = $0 }
            .frame(height: tall + 8)
            .padding(.horizontal, -ChatStyle.margin)
            .allowsHitTesting(false)
    }
}
