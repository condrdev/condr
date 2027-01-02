import CondrKit
import CoreImage.CIFilterBuiltins
import SwiftUI

/// Pairing with a computer (ADR 0040, ADR 0098): the computer shows an Invite as a QR code
/// and a pairing code, the phone scans the one or takes the other typed, or the link pasted,
/// names itself the first time, and connects. On first launch a welcome comes first.
struct PairingFlow: View {
    enum Step: String, Hashable { case code, scan, name, connecting }

    var firstLaunch: Bool
    /// The flow ended: paired, or cancelled when it was a sheet.
    let finished: () -> Void
    @Environment(Session.self) private var session
    @Environment(Preferences.self) private var preferences
    @State private var path: [Step] = []
    @State private var link = ""
    @State private var name = ""
    /// The handshake under way, or done: one per visit to the last step.
    @State private var pairing: Pairing?

    init(firstLaunch: Bool, finished: @escaping () -> Void) {
        self.firstLaunch = firstLaunch
        self.finished = finished
        // A demo scene opens the flow on one of its steps.
        let order: [Step] = [.code, .scan, .name, .connecting]
        let start: Int? =
            switch DemoScene.launched {
            case .pair: 0
            case .scan: 1
            case .name: 2
            case .connecting, .paired: 3
            default: nil
            }
        _path = State(
            initialValue: start.map { last in
                // The scanner gives way to the step after it, as `take` does.
                order[(firstLaunch ? 0 : 1)...last].filter { $0 != .scan || $0 == order[last] }
            } ?? [])
        _link = State(initialValue: start == nil ? "" : DemoWorld.jpdev + ".f3a91c0d")
    }

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if firstLaunch {
                    Welcome { path.append(.code) }
                } else {
                    inviteStep
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) {
                                Button("Cancel", systemImage: "xmark") { finished() }
                            }
                        }
                }
            }
            .navigationDestination(for: Step.self) { step in
                switch step {
                case .code: inviteStep
                case .scan: ScanStep(found: take)
                case .name: NameStep(name: $name, next: connect)
                case .connecting:
                    // Through the binding: this closure can run with the flow's state from
                    // before `connect()`, and `pairing` read here would still be nil.
                    ConnectingDestination(pairing: $pairing, firstLaunch: firstLaunch) {
                        finished()
                    } back: {
                        pairing = nil
                        path.removeAll { $0 == .connecting }
                    }
                }
            }
        }
        .onAppear {
            if name.isEmpty { name = preferences.phoneName }
            // A demo scene opens on the last step; it pairs as the person would have.
            if path.last == .connecting, pairing == nil { connect() }
        }
    }

    /// The last step: the handshake starts once, as the person moves on to it.
    private func connect() {
        if pairing == nil {
            pairing = Pairing(session: session, preferences: preferences, link: link, name: name)
        }
        if path.last != .connecting { path.append(.connecting) }
    }

    private var inviteStep: some View {
        InviteStep(offersDemo: firstLaunch, scan: { path.append(.scan) }, pasted: take)
    }

    /// An Invite link, scanned or pasted, moves the flow on to naming the phone, or
    /// straight to pairing once it has a name.
    private func take(_ link: String) {
        self.link = link
        // The scanner stops on the code it found, so the step after it replaces it: back
        // returns to the code step, not to a frozen camera.
        path.removeAll { $0 == .scan }
        if preferences.named {
            connect()
        } else if path.last != .name {
            path.append(.name)
        }
    }
}

// MARK: - Welcome

/// The brand's one loud moment: ink, the mark building itself, and the score playing out
/// what the app is for before a word of it is read.
struct Welcome: View {
    let next: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .largeTitle) private var headlineSize: CGFloat = 46
    @State private var stage = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                Logo(assembled: stage >= 1, color: .paper)
                    .frame(width: 30, height: 30)
                Text("Condr")
                    .font(.title3.weight(.semibold))
                    .opacity(stage >= 1 ? 1 : 0)
            }
            .padding(.top, 8)
            Spacer(minLength: 8)
            WelcomeStage(playing: stage >= 2)
                .frame(height: 250)
                .padding(.horizontal, -28)
                .opacity(stage >= 2 ? 1 : 0)
            Spacer(minLength: 8)
            VStack(alignment: .leading, spacing: 14) {
                Text("Every agent,\nwithin reach.")
                    .font(.system(size: headlineSize, weight: .bold))
                    .minimumScaleFactor(0.7)
                    .tracking(-1.4)
                    .lineSpacing(-2)
                Text(
                    "See which agent waits for you, read what it did, and answer it. From anywhere."
                )
                .font(.title3)
                .foregroundStyle(Color.paper.opacity(0.6))
                .fixedSize(horizontal: false, vertical: true)
            }
            .opacity(stage >= 3 ? 1 : 0)
            .offset(y: stage >= 3 ? 0 : 14)
            Spacer(minLength: 0)
        }
        .foregroundStyle(Color.paper)
        .padding(.horizontal, 28)
        .safeAreaBar(edge: .bottom) {
            // The steps' footer, so the button sits where theirs do.
            StepFooter {
                Button(action: next) {
                    Text("Pair with Your Computer")
                        .font(.headline)
                        .foregroundStyle(Color.ink)
                        .frame(maxWidth: .infinity, minHeight: 34)
                }
                .buttonStyle(.glassProminent)
                .tint(.paper)
                .controlSize(.large)
            } secondary: {
            }
            .opacity(stage >= 3 ? 1 : 0)
        }
        // Black like the steps after it in dark mode, so the cover hands over without a seam.
        .background(Color.black.ignoresSafeArea())
        .environment(\.colorScheme, .dark)
        .toolbarVisibility(.hidden, for: .navigationBar)
        .task {
            if reduceMotion {
                stage = 3
                return
            }
            try? await Task.sleep(for: .milliseconds(300))
            withAnimation(.spring(duration: 0.9, bounce: 0.35)) { stage = 1 }
            try? await Task.sleep(for: .milliseconds(500))
            withAnimation(.smooth(duration: 0.9)) { stage = 2 }
            try? await Task.sleep(for: .milliseconds(400))
            withAnimation(.smooth(duration: 0.8)) { stage = 3 }
        }
    }
}

/// Three computers' Agents as the first screen's score draws them, a column each, idling
/// and working, while one after another rises to need you or settles as done, its mark
/// and words floating over it: the home screen's language, taught before it is seen.
struct WelcomeStage: View {
    var playing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var cue: Int?

    private struct Story {
        let column: Int
        let bar: Int
        let status: AgentStatus
        let kind: String
        let words: LocalizedStringResource
    }
    /// The names are arguments, so a story reads as the banner it pictures does.
    private let stories = [
        Story(column: 0, bar: 2, status: .blocked, kind: "claude", words: "\("Claude") needs you"),
        Story(column: 1, bar: 4, status: .done, kind: "codex", words: "\("Codex") is done"),
        Story(
            column: 2, bar: 1, status: .blocked, kind: "claude",
            words: "\("Claude") asks a question"),
        Story(column: 1, bar: 0, status: .done, kind: "opencode", words: "\("OpenCode") is done"),
    ]
    private let computers = ["macmini", "buildbox", "thinkbook"]
    /// Each bar's own state when no story uses it.
    private let base: [[AgentStatus]] = [
        [.working, .idle, .working, .idle, .working, .idle],
        [.working, .idle, .working, .working, .idle, .working, .idle],
        [.idle, .working, .idle, .working, .idle],
    ]

    var body: some View {
        GeometryReader { proxy in
            let margin: CGFloat = 26
            let gap: CGFloat = 30
            let spacing: CGFloat = 7
            let count = base.reduce(0) { $0 + $1.count }
            let width =
                (proxy.size.width - margin * 2 - gap * CGFloat(base.count - 1) - spacing
                    * CGFloat(count - base.count))
                / CGFloat(count)
            let baseline = proxy.size.height - 30
            let tall = baseline - 58
            let story = cue.map { stories[$0] }
            let origin = { (column: Int) -> CGFloat in
                let before = base[..<column].reduce(0) { $0 + $1.count }
                return margin + CGFloat(before) * width + CGFloat(before - column) * spacing
                    + CGFloat(column) * gap
            }
            let status = { (column: Int, bar: Int) -> AgentStatus in
                if let story, story.column == column, story.bar == bar { return story.status }
                return base[column][bar]
            }
            TimelineView(.animation(minimumInterval: 1 / 30, paused: reduceMotion || !playing)) {
                timeline in
                let time = timeline.date.timeIntervalSinceReferenceDate
                ZStack(alignment: .topLeading) {
                    ForEach(base.indices, id: \.self) { column in
                        ForEach(base[column].indices, id: \.self) { bar in
                            let index = base[..<column].reduce(0) { $0 + $1.count } + bar
                            let current = status(column, bar)
                            let h = Bars.height(
                                current, tall: tall, wave: sin(time * 2.4 - Double(index) * 0.32))
                            RoundedRectangle(cornerRadius: min(4, width * 0.28), style: .continuous)
                                .fill(
                                    current == .idle
                                        ? AnyShapeStyle(Color.paper.opacity(0.14))
                                        : AnyShapeStyle(current.tint.gradient)
                                )
                                .frame(width: width, height: h)
                                .position(
                                    x: origin(column) + CGFloat(bar) * (width + spacing) + width
                                        / 2, y: baseline - h / 2)
                        }
                        let columnWidth = CGFloat(base[column].count) * (width + spacing) - spacing
                        Text(computers[column])
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color.paper.opacity(0.42))
                            .frame(width: columnWidth, alignment: .leading)
                            .position(x: origin(column) + columnWidth / 2, y: baseline + 17)
                    }
                }
            }
            if let story {
                let h = Bars.height(story.status, tall: tall, wave: 0)
                let x = origin(story.column) + CGFloat(story.bar) * (width + spacing) + width / 2
                HStack(spacing: 8) {
                    AgentMark(kind: story.kind)
                        .frame(width: 15, height: 15)
                    Text(story.words)
                        .font(.footnote.weight(.semibold))
                }
                .padding(.horizontal, 13)
                .padding(.vertical, 9)
                .glassEffect(.regular, in: .capsule)
                .fixedSize()
                .position(x: min(max(x, 104), proxy.size.width - 104), y: baseline - h - 28)
                .transition(.scale(scale: 0.6, anchor: .bottom).combined(with: .opacity))
                .id(cue)
            }
        }
        .accessibilityHidden(true)
        .task(id: playing) {
            guard playing else { return }
            var next = 0
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(0.7))
                withAnimation(.spring(duration: 0.7, bounce: 0.3)) { cue = next }
                try? await Task.sleep(for: .seconds(2.8))
                withAnimation(.smooth(duration: 0.6)) { cue = nil }
                next = (next + 1) % stories.count
            }
        }
    }
}

// MARK: - Showing the code

struct InviteStep: View {
    let offersDemo: Bool
    let scan: () -> Void
    let pasted: (String) -> Void
    @State private var pasting = false
    @State private var showingDemo = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                StepTitle("Show the pairing code on your computer")
                InviteIllustration()
                    .padding(.horizontal, 4)
                VStack(alignment: .leading, spacing: 16) {
                    numbered(1, Text("Open **Condr** on your computer."))
                    numbered(2, Text("Go to **Settings › Pair device**."))
                    numbered(3, Text("Choose **Show pairing code**."))
                }
            }
            .padding(.horizontal, 24)
            .padding(.top, 8)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaBar(edge: .bottom) {
            VStack(spacing: 0) {
                // Without a camera the code is the way in, not the alternative. A demo scene
                // shows the step as a phone with a camera would.
                if CodeScanner.available || DemoScene.launched != nil {
                    StepFooter {
                        PrimaryButton("Scan Code", systemImage: "qrcode.viewfinder", action: scan)
                    } secondary: {
                        Button("Enter a Code Instead") { pasting = true }
                            .font(.subheadline.weight(.medium))
                    }
                } else {
                    StepFooter {
                        PrimaryButton("Enter a Code") { pasting = true }
                    } secondary: {
                        EmptyView()
                    }
                }
                if offersDemo {
                    Button {
                        showingDemo = true
                    } label: {
                        Text(
                            "No computer to pair? \(Text("Try Demo").foregroundStyle(Color.accentColor))"
                        )
                        .foregroundStyle(.secondary)
                        .font(.footnote)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .padding(.horizontal, 24)
                    .accessibilityIdentifier("tryDemo")
                }
            }
        }
        .sheet(isPresented: $pasting) {
            EnterCode { link in
                pasting = false
                pasted(link)
            }
        }
        .fullScreenCover(isPresented: $showingDemo) { DemoExperience() }
        // Pairing starts here: iOS's Local Network prompt now, not on the pairing dial.
        .onAppear {
            if DemoScene.launched == nil { LocalNetwork.ask() }
        }
    }

    private func numbered(_ number: Int, _ text: Text) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(number)")
                .font(.footnote.weight(.bold).monospacedDigit())
                .frame(width: 24, height: 24)
                .background(.fill.secondary, in: .circle)
            text.font(.body)
        }
    }
}

struct StepTitle: View {
    let title: LocalizedStringResource
    let detail: LocalizedStringResource?

    init(_ title: LocalizedStringResource, _ detail: LocalizedStringResource? = nil) {
        self.title = title
        self.detail = detail
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.largeTitle.bold())
                .tracking(-0.4)
                .fixedSize(horizontal: false, vertical: true)
            if let detail {
                Text(detail)
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// The desktop's Settings window as the person will find it, invite code showing.
struct InviteIllustration: View {
    private static let window = Color(hex: 0x16181c)
    private static let pages: [LocalizedStringKey] = [
        "General", "Appearance", "Terminal", "Pair device", "About",
    ]
    private static let pairDevice = 3

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                ForEach([0xff5f57, 0xfebc2e, 0x28c840] as [UInt32], id: \.self) { color in
                    Circle().fill(Color(hex: color)).frame(width: 9, height: 9)
                }
                Spacer()
            }
            .overlay {
                Text("Settings").font(.system(size: 11, weight: .semibold)).foregroundStyle(
                    .white.opacity(0.55))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(Self.pages.enumerated()), id: \.offset) { index, page in
                        let shown = index == Self.pairDevice
                        Text(page)
                            .font(
                                .system(
                                    size: 10.5,
                                    weight: shown ? .semibold : .regular)
                            )
                            .foregroundStyle(.white.opacity(shown ? 1 : 0.55))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                shown ? Color.white.opacity(0.1) : .clear,
                                in: .rect(cornerRadius: 6, style: .continuous))
                    }
                    Spacer()
                }
                .frame(width: 104)
                .padding(.horizontal, 8)
                Rectangle().fill(.white.opacity(0.08)).frame(width: 1)
                // The card as Settings shows it: another computer's steps and the code,
                // then the QR code a phone scans (ADR 0098).
                VStack(alignment: .leading, spacing: 9) {
                    HStack(alignment: .top, spacing: 8) {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Pair with another device")
                                .font(.system(size: 9, weight: .semibold))
                                .lineLimit(1)
                            step(1) { bar(width: 62) }
                            step(2) {
                                HStack(spacing: 2) {
                                    Capsule().fill(Color(hex: 0x5aa2ff)).frame(width: 24, height: 8)
                                    Capsule().fill(.white.opacity(0.14)).frame(width: 15, height: 8)
                                }
                            }
                            step(3) { bar(width: 44) }
                            CodeCells(
                                code: "K7QF-2M9X", height: 13,
                                font: .system(size: 7.5, weight: .semibold, design: .monospaced),
                                spacing: 1.5, radius: 2.5)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Rectangle().fill(.white.opacity(0.1)).frame(width: 1)
                        VStack(spacing: 5) {
                            QRCode(text: DemoWorld.jpdev + ".f3a91c0d")
                                .frame(width: 50, height: 50)
                                .padding(4)
                                .background(.white, in: .rect(cornerRadius: 6, style: .continuous))
                            Text("Peer-to-peer link")
                                .font(.system(size: 6.5))
                                .foregroundStyle(.white.opacity(0.5))
                        }
                    }
                    Rectangle().fill(.white.opacity(0.08)).frame(height: 1)
                    HStack(spacing: 10) {
                        Text("New code")
                        Text("Copy link")
                        Spacer()
                        Text("Expires in 9:12")
                            .monospacedDigit()
                            .foregroundStyle(.white.opacity(0.5))
                    }
                    .font(.system(size: 7.5, weight: .medium))
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 14)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
            .frame(height: 170)
        }
        .foregroundStyle(.white)
        .background(Self.window, in: .rect(cornerRadius: 16, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(
                .white.opacity(0.1), lineWidth: 1)
        }
        .shadow(color: .black.opacity(0.22), radius: 28, y: 14)
        .environment(\.colorScheme, .dark)
        .accessibilityElement()
        .accessibilityLabel(
            "Condr's Settings on your computer, with the Pair device page open and a pairing code showing"
        )
    }
}

extension InviteIllustration {
    /// One of the card's numbered steps, its words drawn as a bar.
    fileprivate func step(_ number: Int, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 5) {
            Text("\(number)")
                .font(.system(size: 6.5, weight: .bold).monospacedDigit())
                .frame(width: 11, height: 11)
                .background(.white.opacity(0.12), in: .circle)
            content()
        }
    }

    fileprivate func bar(width: CGFloat) -> some View {
        Capsule().fill(.white.opacity(0.22)).frame(width: width, height: 4)
    }
}

struct QRCode: View {
    let text: String
    private static let context = CIContext()

    var body: some View {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        let image = filter.outputImage.flatMap { Self.context.createCGImage($0, from: $0.extent) }
        return Group {
            if let image {
                Image(decorative: image, scale: 1)
                    .interpolation(.none)
                    .resizable()
            }
        }
        .aspectRatio(1, contentMode: .fit)
    }
}

/// A pairing code typed into eight cells, or the link the QR code holds pasted instead
/// (ADR 0098). A code is redeemed here for the link it stands for: Direct at the address
/// when one is given, otherwise at the Device Condr Cloud finds by it. A failure stays
/// under its field.
struct EnterCode: View {
    let done: (String) -> Void
    @Environment(Session.self) private var session
    @State private var code = ""
    @State private var link = ""
    @State private var pastingLink = false
    @State private var address = ""
    @State private var problem: String?
    @State private var addressProblem: String?
    @State private var redeeming: Task<Void, Never>?
    @FocusState private var focus: Field?

    enum Field { case code, link, address }

    /// What the cells' field holds once typed into: up to eight of a code's symbols,
    /// uppercase, whatever case or dash came in, or a link pasted into it. 0, 1, I and O are
    /// never in a code, so a misread one is not taken (condr-client's `pairing::ALPHABET`).
    enum Typed: Equatable {
        case code(String)
        case link(String)
    }

    nonisolated static func typed(_ raw: String) -> Typed {
        // A link always names its scheme; a code never holds a colon.
        if raw.contains(":") {
            return .link(raw.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        let characters = raw.uppercased().filter { "23456789ABCDEFGHJKLMNPQRSTUVWXYZ".contains($0) }
        return .code(String(characters.prefix(8)))
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 10) {
                if pastingLink {
                    Text("Paste the link from your computer.")
                        .foregroundStyle(.secondary)
                    field("p2p:// or tcp://", text: $link, axis: .vertical)
                        .focused($focus, equals: .link)
                        .accessibilityIdentifier("pairingLink")
                        .onChange(of: link) { withAnimation { problem = nil } }
                    ProblemLabel(problem: problem)
                } else {
                    Text("Type the code your computer shows.")
                        .foregroundStyle(.secondary)
                    CodeInput(code: $code, focus: $focus) { pasted in
                        link = pasted
                        switchTo(link: true)
                    }
                    .onChange(of: code) { withAnimation { problem = nil } }
                    ProblemLabel(problem: problem)
                    Text("Address (optional)")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.secondary)
                        .padding(.top, 10)
                    field("host[:port]", text: $address)
                        .keyboardType(.URL)
                        .focused($focus, equals: .address)
                        .accessibilityIdentifier("pairingAddress")
                        .onChange(of: address) { withAnimation { addressProblem = nil } }
                    ProblemLabel(problem: addressProblem)
                }
                Spacer()
                Button(pastingLink ? "Enter a Code Instead" : "Paste a Link Instead") {
                    switchTo(link: !pastingLink)
                }
                .font(.subheadline.weight(.medium))
                .frame(maxWidth: .infinity)
                // A code's refusal goes under the code, not a link switched to meanwhile.
                .disabled(redeeming != nil)
                .accessibilityIdentifier("pairingSwitch")
            }
            .padding(20)
            .navigationTitle(pastingLink ? "Paste a Link" : "Enter a Code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    if redeeming == nil {
                        Button("Continue", systemImage: "checkmark", action: submit)
                    } else {
                        ProgressView()
                    }
                }
            }
            .onAppear { focus = .code }
            .onDisappear { redeeming?.cancel() }
        }
        .presentationDetents([.medium, .large])
    }

    private func switchTo(link: Bool) {
        withAnimation {
            problem = nil
            addressProblem = nil
            pastingLink = link
        }
        focus = link ? .link : .code
    }

    private func field(_ prompt: String, text: Binding<String>, axis: Axis = .horizontal)
        -> some View
    {
        TextField(prompt, text: text, axis: axis)
            .font(.body.monospaced())
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .padding(14)
            .background(
                Color(.secondarySystemBackground), in: .rect(cornerRadius: 14, style: .continuous))
    }

    private func submit() {
        guard redeeming == nil else { return }
        if pastingLink {
            // A paste may bring whitespace or invisible marks along; a link is letters,
            // digits and a few signs.
            let typed = link.filter { $0.isLetter || $0.isNumber || "-_.:@/[]".contains($0) }
            guard !typed.isEmpty else {
                return show(localized("Paste the link from your computer."))
            }
            if CodeScanner.isInvite(typed) {
                done(typed)
            } else {
                show(
                    localized("That isn't a pairing link. It starts with p2p:// or tcp://."))
            }
            return
        }
        guard !code.isEmpty else {
            return show(localized("Type the code your computer shows."))
        }
        guard (try? pairingSlot(code: code)) != nil else {
            return show(
                localized("A pairing code has 8 letters and digits, like K7QF-2M9X."))
        }
        let address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        let direct = !address.isEmpty
        let (session, code) = (session, code)
        redeeming = Task {
            defer { redeeming = nil }
            do {
                let link = try await session.redeem(code: code, address: direct ? address : nil)
                if !Task.isCancelled { done(link) }
            } catch {
                guard !Task.isCancelled else { return }
                let (atAddress, message) = Self.failure(error, direct: direct)
                withAnimation {
                    if atAddress { addressProblem = message } else { problem = message }
                }
            }
        }
    }

    private func show(_ message: String) {
        withAnimation { problem = message }
    }

    /// Where a failed redemption shows, under the address or the code, and in what words.
    nonisolated static func failure(_ error: any Error, direct: Bool) -> (
        atAddress: Bool, message: String
    ) {
        let words: LocalizedStringResource
        switch error as? MobileError {
        case .CodeUnknown: words = "No device is showing this code."
        case .CodeWrong: words = "This code is wrong."
        case .CodeRetired:
            words = "This code was entered wrong too many times; show a new one."
        case .CodeGone: words = "This code has expired or was already used."
        case .CodeOutdated:
            words = "That device's Condr is too old for pairing codes; paste its link."
        // Direct could not reach the address; Condr Cloud or the dial failed otherwise.
        default: return (direct, error.words)
        }
        return (false, localized(words))
    }
}

/// The code's eight cells, typed into through one field laid over them, so the keyboard,
/// paste and dictation work as in any field and VoiceOver reads one field; the cells only
/// draw what it holds. A link pasted in leaves for the link's field.
struct CodeInput: View {
    @Binding var code: String
    var focus: FocusState<EnterCode.Field?>.Binding
    let pastedLink: (String) -> Void

    var body: some View {
        CodeCells(code: code, active: focus.wrappedValue == .code ? code.count : nil)
            .accessibilityHidden(true)
            .overlay {
                TextField("", text: $code)
                    // Written back here, not in a binding's setter, so the field itself
                    // holds the code too and Delete takes off what the cells show.
                    .onChange(of: code) {
                        switch EnterCode.typed(code) {
                        case .code(let typed):
                            if typed != code { code = typed }
                        case .link(let link):
                            code = ""
                            pastedLink(link)
                        }
                    }
                    .focused(focus, equals: .code)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .keyboardType(.asciiCapable)
                    // Laid over the cells to take the taps, its own text and caret unseen.
                    .foregroundStyle(.clear)
                    .tint(.clear)
                    .accessibilityLabel("Pairing code")
                    .accessibilityIdentifier("pairingCode")
            }
    }
}

/// A pairing code in eight cells, four and four, as the computer shows it and the phone
/// takes it; `active` marks the cell the next character goes in.
struct CodeCells: View {
    let code: String
    var active: Int?
    var height: CGFloat = 50
    var font: Font = .title2.monospaced().weight(.medium)
    var spacing: CGFloat = 6
    var radius: CGFloat = 10

    var body: some View {
        let characters = Array(code.uppercased().filter { $0 != "-" })
        HStack(spacing: spacing) {
            ForEach(0..<8, id: \.self) { index in
                if index == 4 {
                    Text("-").font(font).foregroundStyle(.secondary)
                }
                let marked = index == min(active ?? -1, 7)
                Text(index < characters.count ? String(characters[index]) : "")
                    .font(font)
                    .frame(maxWidth: height * 0.8)
                    .frame(height: height)
                    .overlay {
                        RoundedRectangle(cornerRadius: radius, style: .continuous)
                            .strokeBorder(
                                marked ? Color.accentColor : Color(.separator),
                                lineWidth: marked ? 2 : 1)
                    }
            }
        }
    }
}

/// A field's failure, under it.
struct ProblemLabel: View {
    let problem: String?

    var body: some View {
        if let problem {
            Label {
                Text(problem)
            } icon: {
                Image(systemName: "exclamationmark.circle.fill")
            }
            .font(.footnote)
            .foregroundStyle(.red)
        }
    }
}

// MARK: - Scanning

/// The camera on the QR code the computer shows; where there is no camera, the pairing code
/// typed.
struct ScanStep: View {
    let found: (String) -> Void
    @State private var pasting = false

    var body: some View {
        Group {
            if CodeScanner.available {
                CodeScanner(found: found)
                    .ignoresSafeArea()
                    .overlay {
                        Reticle()
                            .stroke(
                                Color.white.opacity(0.85),
                                style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round)
                            )
                            .frame(width: 250, height: 250)
                            .shadow(color: .black.opacity(0.3), radius: 8)
                            .allowsHitTesting(false)
                    }
                    .overlay(alignment: .bottom) {
                        Text("Point at the QR code on your computer")
                            .font(.subheadline.weight(.semibold))
                            .padding(.horizontal, 18)
                            .padding(.vertical, 12)
                            .glassEffect(.regular, in: .capsule)
                            .padding(.bottom, 24)
                    }
                    .environment(\.colorScheme, .dark)
            } else {
                ContentUnavailableView {
                    Label("No camera to scan with", systemImage: "camera")
                } description: {
                    Text("Type the pairing code your computer shows instead.")
                } actions: {
                    PrimaryButton("Enter a Code") { pasting = true }
                }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $pasting) {
            EnterCode { link in
                pasting = false
                found(link)
            }
        }
    }
}

nonisolated struct Reticle: Shape {
    func path(in rect: CGRect) -> Path {
        let arm = rect.width * 0.16
        let radius = rect.width * 0.08
        var path = Path()
        let corners: [(CGPoint, CGFloat, CGFloat)] = [
            (CGPoint(x: rect.minX, y: rect.minY), 1, 1),
            (CGPoint(x: rect.maxX, y: rect.minY), -1, 1),
            (CGPoint(x: rect.minX, y: rect.maxY), 1, -1),
            (CGPoint(x: rect.maxX, y: rect.maxY), -1, -1),
        ]
        for (corner, dx, dy) in corners {
            path.move(to: CGPoint(x: corner.x, y: corner.y + dy * arm))
            path.addLine(to: CGPoint(x: corner.x, y: corner.y + dy * radius))
            path.addQuadCurve(to: CGPoint(x: corner.x + dx * radius, y: corner.y), control: corner)
            path.addLine(to: CGPoint(x: corner.x + dx * arm, y: corner.y))
        }
        return path
    }
}

// MARK: - Naming

struct NameStep: View {
    @Binding var name: String
    let next: () -> Void
    @Environment(Session.self) private var session
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            StepTitle(
                "Name this iPhone", "Your computer's Pair device page lists it by this name.")
            HStack {
                Image(systemName: "iphone")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                TextField("Name", text: $name)
                    .font(.title3.weight(.medium))
                    .focused($focused)
                    .submitLabel(.continue)
                    .onSubmit { if !trimmed.isEmpty { next() } }
                if !name.isEmpty {
                    Button("Clear", systemImage: "xmark.circle.fill") { name = "" }
                        .labelStyle(.iconOnly)
                        .foregroundStyle(.tertiary)
                }
            }
            .padding(.horizontal, 18)
            .frame(minHeight: 60)
            .background(
                Color(.secondarySystemBackground), in: .rect(cornerRadius: 18, style: .continuous))
            PairedPreview(name: trimmed.isEmpty ? "iPhone" : trimmed, key: session.fingerprint)
            Spacer()
        }
        .padding(.horizontal, 24)
        .padding(.top, 8)
        .safeAreaBar(edge: .bottom) {
            StepFooter {
                PrimaryButton("Continue", action: next)
                    .disabled(trimmed.isEmpty)
            } secondary: {
                EmptyView()
            }
        }
        .onAppear { focused = true }
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespaces) }
}

/// The row the computer's Settings › Pair device will show, drawn as the desktop draws
/// it and following the name as it is typed.
struct PairedPreview: View {
    let name: String
    let key: String

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Paired devices on your computer")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(.white.opacity(0.5))
            HStack(spacing: 12) {
                Image(systemName: "iphone")
                    .font(.system(size: 18, weight: .light))
                    .frame(width: 30, height: 30)
                    .background(
                        .white.opacity(0.08), in: .rect(cornerRadius: 7, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(name)
                        .font(.system(size: 13, weight: .semibold))
                        .contentTransition(.interpolate)
                        .animation(.snappy, value: name)
                    HStack(spacing: 5) {
                        Circle()
                            .fill(Color(hex: Palette.green))
                            .frame(width: 6, height: 6)
                        Text("Connected")
                        Text("·")
                        Text(key.prefix(8)).monospaced()
                    }
                    .font(.system(size: 11))
                    .foregroundStyle(.white.opacity(0.5))
                    .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
        }
        .foregroundStyle(.white)
        .padding(14)
        .background(Color(hex: 0x16181c), in: .rect(cornerRadius: 14, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(
                .white.opacity(0.1), lineWidth: 1)
        }
        .environment(\.colorScheme, .dark)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Your computer will list this iPhone as \(name)")
    }
}

/// A step's footer: its one action, then a slot of fixed height for a second action or a
/// note, so the button sits at the same place on every step.
struct StepFooter<Primary: View, Secondary: View>: View {
    @ViewBuilder let primary: Primary
    @ViewBuilder let secondary: Secondary

    var body: some View {
        VStack(spacing: 6) {
            primary
            secondary
                .frame(maxWidth: .infinity, minHeight: 44, maxHeight: 44)
        }
        .padding(.horizontal, 24)
    }
}

// MARK: - Nearby

/// The phone and the computer on one network: Wi-Fi rings spreading between them.
struct Nearby: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { timeline in
            let time = timeline.date.timeIntervalSinceReferenceDate
            ZStack {
                ForEach(0..<4) { ring in
                    let progress = (time / 3.2 + Double(ring) / 4).truncatingRemainder(
                        dividingBy: 1)
                    Circle()
                        .stroke(Color.primary.opacity((1 - progress) * 0.28), lineWidth: 1.2)
                        .frame(width: 70 + 220 * progress, height: 70 + 220 * progress)
                }
                Image(systemName: "wifi")
                    .font(.system(size: 26, weight: .semibold))
                    .frame(width: 64, height: 64)
                    .background(Color(.systemBackground), in: .circle)
                    .overlay { Circle().strokeBorder(Color.primary.opacity(0.12)) }
                HStack {
                    device("iphone")
                    Spacer()
                    device("desktopcomputer")
                }
            }
        }
        .frame(height: 230)
        .clipped()
        .accessibilityHidden(true)
    }

    private func device(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 42, weight: .light))
            .symbolRenderingMode(.hierarchical)
            .frame(width: 92, height: 92)
            .background(Color(.systemBackground), in: .circle)
    }
}

/// A computer's score arriving: its bars rise one by one over its name.
struct Rising: View {
    let statuses: [AgentStatus]
    let shown: Int
    let label: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .bottom, spacing: 9) {
                ForEach(Array(statuses.enumerated()), id: \.offset) { index, status in
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(
                            status == .idle || status == .unknown
                                ? AnyShapeStyle(.tertiary) : AnyShapeStyle(status.tint.gradient)
                        )
                        .frame(
                            width: 24,
                            height: index < shown ? Bars.height(status, tall: 120, wave: 0.5) : 0)
                }
            }
            .frame(height: 120, alignment: .bottom)
            Text(label)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.secondary)
        }
        .accessibilityHidden(true)
    }
}

// MARK: - Connecting

/// One handshake with a computer (ADR 0040): started by the flow, watched by the last step,
/// tried again on request. The phone's name goes to the library first, so the Server records
/// it; a success keeps the name as the phone's.
@Observable
@MainActor
final class Pairing {
    enum Phase: Equatable {
        case pairing
        case paired(SavedDevice)
        case failed(String)
    }

    private(set) var phase = Phase.pairing
    private let session: Session
    private let preferences: Preferences
    private let link: String
    private let name: String
    private var task: Task<Void, Never>?

    init(session: Session, preferences: Preferences, link: String, name: String) {
        self.session = session
        self.preferences = preferences
        self.link = link
        self.name = name
        start()
    }

    var paired: SavedDevice? {
        if case .paired(let device) = phase { return device }
        return nil
    }

    func retry() {
        guard case .failed = phase else { return }
        start()
    }

    private func start() {
        phase = .pairing
        task?.cancel()
        task = Task {
            do {
                let device = try await session.pair(link: link, phoneName: name)
                preferences.phoneName = name
                withAnimation(.spring(duration: 0.6, bounce: 0.25)) { phase = .paired(device) }
            } catch {
                withAnimation { phase = .failed(error.words) }
            }
        }
    }
}

/// The last step once its handshake exists.
struct ConnectingDestination: View {
    @Binding var pairing: Pairing?
    let firstLaunch: Bool
    let finish: () -> Void
    let back: () -> Void

    var body: some View {
        if let pairing {
            ConnectingStep(pairing: pairing, firstLaunch: firstLaunch, finish: finish, back: back)
        }
    }
}

/// The handshake with the computer, then its score and Agents arriving.
struct ConnectingStep: View {
    let pairing: Pairing
    let firstLaunch: Bool
    let finish: () -> Void
    let back: () -> Void
    @Environment(Session.self) private var session
    @State private var shown = 0
    @State private var rose = 0

    private var paired: SavedDevice? { pairing.paired }

    /// The new computer's Agents, as they arrive with its Bootstrap.
    private var found: [AgentItem] {
        paired.flatMap { session.device($0.address) }.map { session.agents(of: $0).byUrgency() }
            ?? []
    }

    var body: some View {
        VStack(spacing: 0) {
            Spacer()
            ZStack {
                if let paired {
                    Rising(statuses: found.map(\.agent.status), shown: rose, label: paired.label)
                        .transition(.opacity)
                } else {
                    Nearby()
                        .transition(.opacity)
                }
            }
            .frame(height: 230)
            VStack(spacing: 10) {
                Text(title)
                    .font(.largeTitle.bold())
                    .multilineTextAlignment(.center)
                    .contentTransition(.opacity)
                Text(detail)
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.top, 18)
            if paired != nil, !found.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(found.enumerated()), id: \.element.id) { index, item in
                        HStack(spacing: 13) {
                            AgentAvatar(
                                kind: item.agent.kind, status: item.agent.status, side: 34,
                                surface: Color(.secondarySystemBackground))
                            VStack(alignment: .leading, spacing: 1) {
                                Text(item.pane.name)
                                    .font(.subheadline.weight(.semibold))
                                agentStatusLine(item.agent, in: item.pane, kind: true)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 11)
                        .opacity(shown > index ? 1 : 0)
                        .offset(y: shown > index ? 0 : 12)
                        if index < found.count - 1 {
                            Divider().padding(.leading, 61)
                        }
                    }
                }
                .background(
                    Color(.secondarySystemBackground),
                    in: .rect(cornerRadius: 22, style: .continuous)
                )
                .padding(.top, 32)
            }
            Spacer()
            Spacer()
        }
        .padding(.horizontal, 28)
        .frame(maxWidth: .infinity)
        .navigationBarBackButtonHidden()
        .safeAreaBar(edge: .bottom) {
            switch pairing.phase {
            case .paired:
                StepFooter {
                    PrimaryButton(firstLaunch ? "Show My Agents" : "Done", action: finish)
                } secondary: {
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            case .failed:
                StepFooter {
                    PrimaryButton("Try Again") { pairing.retry() }
                } secondary: {
                    Button("Back", action: back)
                        .font(.subheadline.weight(.medium))
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            case .pairing:
                EmptyView()
            }
        }
        .sensoryFeedback(.success, trigger: paired)
        .task(id: found.count) {
            // Each Agent's bar rises, then its row, as they come.
            guard paired != nil else { return }
            for index in rose..<found.count {
                try? await Task.sleep(for: .milliseconds(index == 0 ? 250 : 110))
                withAnimation(.spring(duration: 0.55, bounce: 0.35)) { rose = index + 1 }
            }
            for index in shown..<found.count {
                try? await Task.sleep(for: .milliseconds(index == 0 ? 300 : 140))
                withAnimation(.spring(duration: 0.5, bounce: 0.3)) { shown = index + 1 }
            }
        }
    }

    private var title: LocalizedStringResource {
        switch pairing.phase {
        case .pairing: "Pairing…"
        case .paired(let device): "Paired with \(device.label)"
        case .failed: "Couldn't pair"
        }
    }

    private var detail: LocalizedStringResource {
        switch pairing.phase {
        case .pairing: "Exchanging keys with your computer."
        case .paired: "Its agents show up here now."
        case .failed(let reason): "\(reason)"
        }
    }
}
