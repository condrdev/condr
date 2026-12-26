import CondrKit
import SwiftUI

/// What the Agent waits for, in the composer's place (ADR 0115): what it asks about scrolls by
/// itself, and the buttons stay in sight.
struct RequestCard: View {
    let request: ChatRequest
    /// How many wait behind it.
    let behind: Int
    let room: ChatRoom
    let agent: String
    /// How tall what it asks about may get.
    let most: CGFloat
    let fold: () -> Void
    @State private var armed = false
    @State private var denying = false
    @State private var reason = ""
    @State private var tall: CGFloat = 0
    @FocusState private var writing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            head
            switch request.content {
            case .question(let message, let questions):
                Questions(
                    request: request, message: message, questions: questions, room: room,
                    agent: agent, most: most)
            case .unknown(let summary):
                Text(verbatim: summary).font(.subheadline).foregroundStyle(.secondary)
                    .padding(.horizontal, 16)
                Button(.dismissQuestion) { answer(.deny(reason: nil)) }
                    .modifier(Choice(main: false))
                    .padding(.horizontal, 16)
            case .permission, .plan:
                LaidOut(parts: request.parts, agent: agent, room: room) { tall = $0 }
                    .frame(height: min(most, max(40, tall + 8)))
                if !request.whole { missing }
                if denying { reasonLine } else { choices }
            }
        }
        .padding(.top, 8)
        .padding(.bottom, 14)
        .disabled(busy)
        .glassEffect(.regular, in: .rect(cornerRadius: 30, style: .continuous))
        // A tap meant for what was here before is no answer.
        .allowsHitTesting(armed)
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            armed = true
        }
    }

    private var busy: Bool { room.answering.contains(request.id) || room.now?.updating != false }
    private var isPlan: Bool { if case .plan = request.content { true } else { false } }

    private func answer(_ answer: ChatAnswer) { room.answer(request.id, answer) }

    private var head: some View {
        VStack(spacing: 6) {
            Button(action: fold) {
                Capsule().fill(.tertiary).frame(width: 36, height: 5)
                    .frame(maxWidth: .infinity, minHeight: 16)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Minimize")
            .accessibilityIdentifier("foldRequest")
            HStack(alignment: .firstTextBaseline, spacing: 9) {
                Image(systemName: request.symbol).foregroundStyle(.red)
                Text(verbatim: request.title(agent))
                Spacer(minLength: 0)
                if behind > 0 {
                    Text("And \(behind) more").font(.footnote).foregroundStyle(.secondary)
                }
            }
            .font(.headline)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .padding(.horizontal, 18)
        }
        .contentShape(.rect)
        .gesture(
            DragGesture(minimumDistance: 12).onEnded { drag in
                if drag.translation.height > 24 { fold() }
            })
    }

    /// Nothing of it can be allowed before all of it was here to read.
    @ViewBuilder
    private var missing: some View {
        if let reason = room.unread[request.id] {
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

    // MARK: Answers

    private var choices: some View {
        let options = request.options
        let main = options.first { $0.meaning == .allowOnce }
        let no = options.first { $0.meaning == .denyOnce }
        let apart = options.filter { $0.id != main?.id && $0.id != no?.id }
        return VStack(spacing: 12) {
            HStack(spacing: 10) {
                Button {
                    withAnimation(.snappy) { denying = true }
                    writing = true
                } label: {
                    Text(verbatim: no?.title(plan: isPlan) ?? localized("Deny"))
                }
                .modifier(Choice(main: false))
                .accessibilityIdentifier("deny")
                if let main {
                    Button {
                        answer(.option(id: main.id))
                    } label: {
                        Text(verbatim: main.title(plan: isPlan) ?? localized("Allow"))
                    }
                    .modifier(Choice(main: true))
                    .disabled(!request.whole)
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
                        .frame(maxWidth: .infinity, minHeight: 32)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.borderless)
                    .disabled(option.allows && !request.whole)
                    .accessibilityIdentifier("option-\(option.id)")
                }
            }
        }
        .padding(.horizontal, 16)
    }

    private var reasonLine: some View {
        VStack(spacing: 10) {
            TextField(
                isPlan ? "Comment on the plan" : "Tell \(agent) what to do instead", text: $reason,
                axis: .vertical
            )
            .lineLimit(1...4)
            .focused($writing)
            .padding(.horizontal, 16)
            .padding(.vertical, 11)
            .background(.fill.tertiary, in: .rect(cornerRadius: 20, style: .continuous))
            .accessibilityIdentifier("reason")
            HStack(spacing: 10) {
                Button("Back") { withAnimation(.snappy) { denying = false } }
                    .modifier(Choice(main: false))
                Button {
                    answer(.deny(reason: reason.nonEmpty))
                } label: {
                    Text(
                        verbatim: request.options.first { $0.meaning == .denyOnce }?
                            .title(plan: isPlan) ?? localized("Deny"))
                }
                .modifier(Choice(main: true))
                .accessibilityIdentifier("denyWithReason")
            }
        }
        .padding(.horizontal, 16)
    }
}

/// One of a Request's buttons: as wide as its neighbour, the main one in the accent.
private struct Choice: ViewModifier {
    let main: Bool

    func body(content: Content) -> some View {
        let wide = content.font(.body.weight(.semibold)).controlSize(.large)
        if main {
            wide.buttonStyle(ChoiceStyle(main: true))
        } else {
            wide.buttonStyle(ChoiceStyle(main: false))
        }
    }
}

private struct ChoiceStyle: ButtonStyle {
    let main: Bool
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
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

/// One question after the other, answered together.
private struct Questions: View {
    let request: ChatRequest
    let message: String?
    let questions: [ChatQuestion]
    let room: ChatRoom
    let agent: String
    let most: CGFloat
    @State private var at = 0
    @State private var replies: [String: ChatReply] = [:]
    @State private var tall: CGFloat = 0
    @State private var tried = false
    @FocusState private var writing: Bool

    var body: some View {
        if questions.indices.contains(at) {
            let question = questions[at]
            VStack(alignment: .leading, spacing: 12) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        if at == 0, let message = message?.nonEmpty { Text(verbatim: message) }
                        // The title says it where there is no other.
                        if at > 0, let header = question.header?.nonEmpty {
                            Text(verbatim: header).font(.headline)
                        }
                        if at > 0 || question.header?.nonEmpty != nil {
                            Text(verbatim: question.text)
                        }
                        ForEach(question.options, id: \.id) { option($0, question) }
                        if question.ownWords || question.options.isEmpty { own(question) }
                    }
                    .font(.subheadline)
                    .padding(.horizontal, 16)
                    .onGeometryChange(for: CGFloat.self, of: \.size.height) { tall = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: min(most, max(40, tall)))
                if tried, let problem = reply(question).problem(question) {
                    Text(problem).font(.footnote).foregroundStyle(.red).padding(.horizontal, 18)
                }
                buttons(question).padding(.horizontal, 16)
            }
            .id(question.id)
        }
    }

    private func reply(_ question: ChatQuestion) -> ChatReply {
        replies[question.id] ?? ChatReply()
    }

    private func option(_ option: ChatQuestionOption, _ question: ChatQuestion) -> some View {
        let chosen = reply(question).chosen.contains(option.id)
        let on = question.multiple ? "checkmark.square.fill" : "largecircle.fill.circle"
        let off = question.multiple ? "square" : "circle"
        return Button {
            replies[question.id, default: ChatReply()].choose(option.id, question)
            if !question.multiple { writing = false }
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
            replies[question.id, default: ChatReply()].words = typed
            // One answer is either an option or one's own words.
            if !question.multiple, !typed.isEmpty { replies[question.id]?.chosen = [] }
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
        .focused($writing)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(.fill.tertiary, in: .rect(cornerRadius: 16, style: .continuous))
        .accessibilityIdentifier("ownWords")
    }

    private func buttons(_ question: ChatQuestion) -> some View {
        let last = at == questions.count - 1
        return HStack(spacing: 10) {
            if at > 0 {
                Button("Back") {
                    tried = false
                    at -= 1
                }
                .modifier(Choice(main: false))
            } else {
                Button(.dismissQuestion) { room.answer(request.id, .deny(reason: nil)) }
                    .modifier(Choice(main: false))
                    .accessibilityIdentifier("dismissQuestion")
            }
            let skips = !question.required && reply(question).answers(question) == nil
            Button(last ? "Submit" : skips ? "Skip" : "Next") {
                tried = true
                guard reply(question).problem(question) == nil else { return }
                tried = false
                writing = false
                if last { submit() } else { at += 1 }
            }
            .modifier(Choice(main: true))
            .accessibilityIdentifier("nextQuestion")
        }
        .overlay(alignment: .top) {
            if questions.count > 1 {
                Text(verbatim: "\(at + 1) / \(questions.count)").font(.caption).monospacedDigit()
                    .foregroundStyle(.secondary)
                    .offset(y: -14)
            }
        }
        .padding(.top, questions.count > 1 ? 10 : 0)
    }

    private func submit() {
        let answers = questions.compactMap { reply($0).answers($0) }
        // Every one passed over is the question turned away.
        room.answer(request.id, answers.isEmpty ? .deny(reason: nil) : .answers(answers: answers))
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
