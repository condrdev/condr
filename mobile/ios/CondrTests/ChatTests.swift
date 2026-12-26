import CondrKit
import SwiftUI
import Synchronization
import Testing
import UIKit

@testable import Condr

private func block(_ id: UInt32, _ content: ChatBlockContent, _ insets: [ChatInset] = [])
    -> ChatBlock
{
    ChatBlock(id: id, insets: insets, marker: nil, content: content)
}

private func paragraph(_ id: UInt32, _ text: String, _ spans: [TextSpan] = []) -> ChatBlock {
    block(id, .paragraph(text: RichText(text: text, spans: spans)))
}

private func pieces(_ items: [ChatItem]) -> [Piece] {
    items.compactMap { item in
        switch item.body {
        case .text(let piece), .card(let piece, _): piece
        case .line: nil
        }
    }
}

private func words(_ count: Int) -> String {
    (0..<count).map { "word\($0)" }.joined(separator: " ")
}

/// Text as it is laid out for the list (ADR 0115).
struct ChatTypeTests {
    private let type = ChatType(style: ChatStyle(width: 402))

    /// Drawing an answer that grows costs the same however long it is, which its first pieces
    /// staying the very same is what makes true.
    @Test func textThatGrowsKeepsThePiecesItHad() {
        var laid = type.lay([paragraph(0, words(300))], row: "a")
        let was = pieces(laid.items)
        #expect(was.count > 2)
        #expect(was.allSatisfy { $0.lines.count <= ChatType.most })

        laid = type.lay([paragraph(0, words(320))], row: "a", was: laid)
        let now = pieces(laid.items)
        #expect(zip(was.dropLast(), now).allSatisfy { $0 === $1 })
        let whole = pieces(type.lay([paragraph(0, words(320))], row: "a").items)
        #expect(now.map(\.spoken) == whole.map(\.spoken), "as if it had come at once")
        #expect(now.map(\.size) == whole.map(\.size))
    }

    /// The marks are drawn, so a screen reader is told them.
    @Test func aListIsHeardWithItsMarks() {
        let item = { (marker: ChatListMarker) in
            ChatBlock(
                id: 0, insets: [.list], marker: marker,
                content: .paragraph(text: RichText(text: "it", spans: [])))
        }
        let heard = { (marker: ChatListMarker) in
            pieces(type.lay([item(marker)], row: "a").items).map(\.spoken)
        }
        #expect(heard(.number(number: 3)) == ["3. it"])
        #expect(heard(.task(done: true)) == ["Done, it"])
        #expect(heard(.task(done: false)) == ["Pending, it"])
    }

    @Test func linksToOneSiteAreToldApart() {
        let link = { (start: UInt32, end: UInt32, path: String) in
            TextSpan(start: start, end: end, style: .link(target: "https://condr.dev/\(path)"))
        }
        let view = PieceView(left: 0)
        view.piece =
            pieces(
                type.lay(
                    [
                        paragraph(
                            0, "Docs and notes, here or here",
                            [
                                link(0, 4, "docs"), link(9, 14, "notes"), link(16, 20, "a"),
                                link(24, 28, "b"),
                            ])
                    ], row: "a"
                ).items
            ).first
        #expect(
            view.accessibilityCustomActions?.map(\.name) == [
                "Open Docs", "Open notes", "Open https://condr.dev/a", "Open https://condr.dev/b",
            ])
    }

    /// Its title is as tall as the text's size makes it.
    @Test func aCardsTitleGrowsWithTheText() {
        let head = { (category: UIContentSizeCategory) -> CGFloat in
            let type = ChatType(style: ChatStyle(width: 402, category: category))
            let items = type.code("x", wrap: true, title: "swift", row: "a", gap: 0)
            guard case .card(_, let card)? = items.first?.body else { return 0 }
            return card.head
        }
        #expect(head(.large) == 38)
        #expect(head(.accessibilityExtraExtraExtraLarge) > 60)
    }

    @Test func blocksKnownToBeTheSameAreNotLookedAtAgain() {
        let laid = type.lay([paragraph(0, "One"), paragraph(1, "Tw")], row: "a")
        // What `keep` covers is not even compared, so the wrong text in it goes unseen.
        let next = type.lay([paragraph(0, "-"), paragraph(1, "Two")], keep: 1, row: "a", was: laid)
        #expect(pieces(next.items).map(\.spoken) == ["One", "Two"])
        #expect(pieces(next.items)[0] === pieces(laid.items)[0])
    }

    @Test func everythingIsLaidOutAnewForAnotherWidthOrSize() {
        let tall = { (style: ChatStyle) in
            pieces(ChatType(style: style).lay([paragraph(0, words(40))], row: "a").items)
                .reduce(0) { $0 + $1.size.height }
        }
        let usual = tall(ChatStyle(width: 402))
        #expect(tall(ChatStyle(width: 874)) < usual)
        #expect(tall(ChatStyle(width: 402, category: .accessibilityLarge)) > usual)
    }

    @Test func onlyLinksThePhoneCanOpenAreLinks() {
        let text = paragraph(
            0, "a site and a file",
            [
                TextSpan(start: 2, end: 6, style: .link(target: "https://condr.dev")),
                TextSpan(start: 13, end: 17, style: .link(target: "src/main.rs")),
            ])
        let links = pieces(type.lay([text], row: "a").items).flatMap(\.links)
        #expect(links.map(\.url) == [URL(string: "https://condr.dev")])
    }

    /// Code of any length is one card, whose pieces scroll sideways together.
    @Test func codeIsOneCardOfManyPieces() throws {
        let code = (1...40).map { "let line\($0) = \($0)" }.joined(separator: "\n") + "\n"
        let items = type.lay([block(0, .code(language: "rust", text: code))], row: "a").items
        let cards = items.compactMap { item in
            if case .card(_, let card) = item.body { card } else { nil }
        }
        #expect(cards.count == 3)
        #expect(cards.map(\.first) == [true, false, false])
        #expect(cards.map(\.last) == [false, false, true])
        #expect(cards[0].title == "rust")
        #expect(cards[0].copies == code)
        #expect(Set(cards.map(\.wide)).count == 1)
        #expect(pieces(items).reduce(0) { $0 + $1.lines.count } == 40)
    }

    @Test func aDiffSaysWhatCameAndWhatWent() {
        let diff = ChatDiff(
            file: ChangedFile(path: "a.rs", change: .modified, added: 1, deleted: 1), oldPath: nil,
            lines: [
                ChatDiffLine(kind: .removed, oldNumber: 1, newNumber: nil, text: "old"),
                ChatDiffLine(kind: .added, oldNumber: nil, newNumber: 1, text: words(60)),
            ])
        let laid = { (wrap: Bool) in
            pieces(self.type.diff(diff, wrap: wrap, titled: true, row: "d", gap: 0))
        }
        #expect(laid(true).first?.spoken.hasPrefix("−old\n+word0") == true)
        #expect((laid(true).first?.size.height ?? 0) > (laid(false).first?.size.height ?? 0))
        #expect((laid(true).first?.size.width ?? 1000) <= 402)
    }

    @Test func aTablesCellsWrapAndItsRowsAreReused() {
        let cell = { RichText(text: $0, spans: []) }
        let table = { (rows: [[RichText]]) in
            block(
                0,
                .table(columns: [.leading, .trailing], header: [cell("A"), cell("B")], rows: rows))
        }
        let row = [cell("one"), cell(words(30))]
        let laid = type.lay([table([row, row])], row: "t")
        #expect(pieces(laid.items).count == 3)
        #expect(pieces(laid.items)[1].size.height > pieces(laid.items)[0].size.height * 2)
        let next = type.lay([table([row, row, row])], row: "t", was: laid)
        #expect(pieces(next.items)[1] === pieces(laid.items)[1])
        #expect(pieces(next.items).count == 4)
    }
}

/// The rows of a conversation, with what the app puts among them.
struct ConversationTests {
    private func lines(
        _ rows: [ChatRowContent], working: Bool = false, earlier: ChatEarlier = .nothing
    )
        -> [String]
    {
        let order = rows.indices.map { "\($0)" }
        let known = Dictionary(uniqueKeysWithValues: zip(order, rows))
        let type = ChatType(style: ChatStyle(width: 402))
        var texts: [String: LaidText] = [:]
        for case (let id, .answer(let blocks, _, _)) in known {
            texts[id] = type.lay(blocks, row: id)
        }
        let turn = working ? ChatTurn(id: "t", startedAt: 0, steps: 0, doing: .working) : nil
        let now = ChatNow(
            updating: false, ended: nil, empty: false, earlier: earlier, phase: .ready, turn: turn,
            todo: [], subagents: [], mode: nil, model: nil, effort: nil, context: nil,
            working: false, steers: false, switches: false, takesImages: true)
        return conversation(order, known, texts: texts, now: now).map { item in
            switch item.body {
            case .text(let piece), .card(let piece, _): piece.spoken
            case .line(.foot(let answer, let at)): "foot \(answer) \(at ?? 0)"
            case .line(.earlier): "earlier"
            case .line(.note): "note"
            case .line(.row(.message(_, let parts, _, _, _, _))): parts.text
            case .line(.row(.steps)): "steps"
            case .line(.row(.files)): "files"
            case .line(.row(.outcome)): "outcome"
            case .line(.row(.marker(_, _, let by))): "marker \(by?.name ?? "")"
            case .line: "other"
            }
        }
    }

    private func answer(_ text: String, running: Bool = false, cut: UInt64? = nil) -> ChatRowContent
    {
        .answer(blocks: [paragraph(0, text)], running: running, cut: cut)
    }
    private func message(_ text: String, steered: Bool = false) -> ChatRowContent {
        .message(
            message: nil, parts: [.text(text: text)], sender: nil, at: nil, steered: steered,
            unconfirmed: false)
    }
    private let steps = ChatRowContent.steps(turn: "t", count: 2, startedAt: 1, endedAt: 7)
    private let files = ChatRowContent.files(turn: "t", files: [], added: 0, deleted: 0)

    @Test func aTurnsLastAnswerCanBeCopiedBelowItsFiles() {
        #expect(
            lines([message("Hi"), answer("First"), steps, answer("Last"), files, message("And")])
                == ["Hi", "First", "steps", "Last", "files", "foot 3 7", "And"])
        #expect(
            lines([answer("First"), message("Wait", steered: true), answer("Last")])
                == ["First", "Wait", "Last", "foot 2 0"])
    }

    @Test func anAnswerThatMayGoOnHasNoFoot() {
        #expect(lines([answer("So", running: true)], working: true) == ["So"])
        #expect(lines([answer("So")], working: true) == ["So"])
        #expect(lines([answer("So", cut: 9)]) == ["So", "note", "foot 0 0"])
    }

    @Test func whoInterruptedIsSaidOnce() {
        let sender = ChatSender(kind: .agent, name: "reviewer", origin: .cli)
        let end = ChatRowContent.outcome(
            outcome: .interrupted, detail: nil, cutByRestart: false, goesOn: false)
        #expect(
            lines([message("Go"), .marker(kind: .interrupted, text: "", by: sender), end])
                == ["Go", "marker reviewer"])
        #expect(lines([message("Go"), end]) == ["Go", "outcome"])
    }

    @Test func whatIsBeforeTheFirstRowStandsAtTheTop() {
        #expect(lines([message("Hi")], earlier: .dropped) == ["earlier", "Hi"])
        #expect(lines([], earlier: .more).isEmpty)
    }
}

/// The list keeps what is read where it is (ADR 0115).
struct ChatListTests {
    private func item(_ id: Int, tall lines: Int = 5) -> ChatItem {
        let text = (0..<lines).map { "\(id).\($0)" }.joined(separator: "\n")
        let laid = ChatType(style: ChatStyle(width: 402)).text(text, row: "\(id)", gap: 10)
        return laid[0]
    }

    private func list(_ items: [ChatItem], follow: Int = 0) -> ChatList {
        ChatList(items: items, style: ChatStyle(width: 402), follow: follow)
    }

    private func coordinator(_ items: [ChatItem]) -> ChatList.Coordinator {
        let coordinator = ChatList.Coordinator(list([]))
        coordinator.view.frame = CGRect(x: 0, y: 0, width: 402, height: 500)
        coordinator.update(list(items), animated: false)
        coordinator.view.layoutIfNeeded()
        return coordinator
    }

    private func end(_ view: UICollectionView) -> CGFloat {
        view.collectionViewLayout.collectionViewContentSize.height - view.bounds.height
    }

    private let earlier = ChatItem(ChatItem.ID(row: "earlier"), gap: 8, .earlier(.more))

    /// At the very top, what stands for the earlier page stays first as the page comes below it.
    @Test func anEarlierPageLeavesTheTopWhereItIs() throws {
        let made = coordinator([earlier] + (0..<20).map { item($0) })
        final class Hand: UIScrollView {
            override var isTracking: Bool { true }
        }
        made.view.contentOffset.y = 0
        made.scrollViewDidScroll(Hand())
        #expect(!made.following)
        let top = { (index: Int) -> CGFloat in
            let path = IndexPath(item: index, section: 0)
            let frame = made.view.layoutAttributesForItem(at: path)?.frame ?? .zero
            return frame.minY - made.view.contentOffset.y
        }
        let was = top(1)
        made.update(list([earlier] + (-10..<20).map { item($0) }), animated: false)
        #expect(abs(top(11) - was) < 1)
    }

    /// Turned sideways, a paragraph has fewer pieces, and the one in sight may be gone.
    @Test func turningThePhoneKeepsThePlaceInALongText() throws {
        let long = { (width: CGFloat) -> [ChatItem] in
            let type = ChatType(style: ChatStyle(width: width))
            return (0..<4).flatMap { row in
                type.lay([paragraph(0, words(1200))], row: "\(row)").items
            }
        }
        let made = coordinator(long(402))
        final class Hand: UIScrollView {
            override var isTracking: Bool { true }
        }
        let narrow = long(402)
        let last = try #require(narrow.lastIndex { $0.id.row == "2" })
        let place = try #require(
            made.view.layoutAttributesForItem(at: IndexPath(item: last, section: 0)))
        made.view.contentOffset.y = place.frame.minY
        made.scrollViewDidScroll(Hand())
        let wide = long(874)
        #expect(wide.count < narrow.count)
        made.update(
            ChatList(items: wide, style: ChatStyle(width: 874), follow: 0), animated: false)
        let sight = try #require(
            made.view.collectionViewLayout.layoutAttributesForElements(
                in: CGRect(
                    x: 0, y: made.view.contentOffset.y + 1, width: 1, height: 1))?.first)
        #expect(wide[sight.indexPath.item].id.row == "2")
    }

    /// Text that streams is a paragraph until its next line makes it a table.
    @Test func aRowDrawnAnotherWayGetsAnotherCell() throws {
        let type = ChatType(style: ChatStyle(width: 402))
        let text = type.lay([paragraph(0, "| a | b |")], row: "t").items
        let cell = RichText(text: "a", spans: [])
        let table = type.lay(
            [block(0, .table(columns: [.leading], header: [cell], rows: []))], row: "t"
        ).items
        #expect(text.map(\.id) == table.map(\.id))
        let made = coordinator(text)
        let path = IndexPath(item: 0, section: 0)
        #expect(made.view.cellForItem(at: path) is TextCell)
        made.update(list(table), animated: false)
        made.view.layoutIfNeeded()
        #expect(made.view.cellForItem(at: path) is CardCell)
    }

    @Test func itStaysAtTheEndAsRowsCome() {
        let made = coordinator((0..<20).map { item($0) })
        #expect(made.view.contentOffset.y == end(made.view))
        made.update(list((0..<22).map { item($0) }), animated: false)
        #expect(made.view.contentOffset.y == end(made.view))
        #expect(made.view.numberOfItems(inSection: 0) == 22)
    }

    /// Scrolled up by hand, neither an earlier page above nor new text below moves it.
    @Test func whatIsReadStaysWhereItIs() {
        let made = coordinator((0..<20).map { item($0) })
        final class Hand: UIScrollView {
            override var isTracking: Bool { true }
        }
        let hand = Hand()
        hand.contentOffset.y = made.view.contentOffset.y
        made.scrollViewDidScroll(hand)
        #expect(made.following, "a hand at the end is still at the end")
        made.view.contentOffset.y = 300
        hand.contentOffset.y = 300
        made.scrollViewDidScroll(hand)
        #expect(!made.following)

        let grown = made.view.collectionViewLayout.collectionViewContentSize.height
        made.update(list((-10..<21).map { item($0) }), animated: false)
        let above = CGFloat(10) * (item(0).height + 10)
        #expect(made.view.collectionViewLayout.collectionViewContentSize.height > grown)
        #expect(abs(made.view.contentOffset.y - 300 - above) < 1)

        made.update(list((-10..<21).map { item($0) }, follow: 1), animated: false)
        #expect(made.following, "asked for, the end is gone to")
        #expect(made.view.contentOffset.y == end(made.view))
    }
}

/// A message as it is written.
struct ChatDraftTests {
    @Test func aNamedFileIsSentAsOneAndOtherTextStays() {
        var draft = ChatDraft()
        draft.text = "  see @src/app and @src/app.rs, not @src/apple or a@b.c "
        draft.named = [
            ChatDraft.Named(path: "src/app", folder: true),
            ChatDraft.Named(path: "src/app.rs", folder: false),
        ]
        draft.attached = [.file(path: "/tmp/a.txt")]
        #expect(
            draft.parts == [
                .file(path: "/tmp/a.txt"), .text(text: "see "),
                .reference(path: "src/app", folder: true), .text(text: " and "),
                .reference(path: "src/app.rs", folder: false),
                .text(text: ", not @src/apple or a@b.c"),
            ])
    }

    @Test func whatIsGivenBackComesBeforeWhatWasWrittenSince() {
        var draft = ChatDraft()
        draft.text = "see @a.rs"
        draft.named = [ChatDraft.Named(path: "a.rs", folder: false)]
        draft.attached = [.image(id: "i", mime: "image/jpeg", name: nil, bytes: 3)]
        #expect(ChatDraft().after(draft.parts) == draft)
        var next = ChatDraft()
        next.text = "and"
        #expect(next.after(draft.parts).text == "see @a.rs\nand")
        #expect(next.after(draft.parts).attached.count == 1)
    }

    @Test func aSpaceIsNoMessage() {
        var draft = ChatDraft()
        draft.text = " \n"
        #expect(draft.isEmpty)
        #expect(draft.parts.isEmpty)
    }

    @Test(arguments: [
        ("/", "/", ""), ("/rev", "/", "rev"), ("fix @", "@", ""), ("fix @src/m", "@", "src/m"),
        ("看@src", "@", "src"),
    ])
    func aSignListsWhatFollowsIt(text: String, sign: Character, query: String) {
        let completion = ChatCompletion(text, cursor: text.endIndex)
        #expect(completion?.sign == sign)
        #expect(completion?.query == query)
    }

    @Test(arguments: ["", "a/b", " /rev", "/rev now", "me@site", "a.@b", "@src done"])
    func otherTextListsNothing(text: String) {
        #expect(ChatCompletion(text, cursor: text.endIndex) == nil)
    }

    @Test func draftsAreKeptUntilTheirChatCloses() {
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let other = PaneRef(address: "tcp://other", pane: 7)
        var draft = ChatDraft()
        draft.text = "later"
        drafts[Fixture.ref] = draft
        drafts[other] = draft
        #expect(drafts[Fixture.ref].text == "later")
        drafts.keep([7], of: Fixture.address)
        #expect(drafts[Fixture.ref].text == "later")
        drafts.keep([8], of: Fixture.address)
        #expect(drafts[Fixture.ref].isEmpty)
        #expect(drafts[other].text == "later")
    }

    /// Codex takes no HEIC, and more than 2000 px is only more data (ADR 0115).
    @Test func aPhotoIsMadeASmallJPEG() throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let photo = UIGraphicsImageRenderer(size: CGSize(width: 3000, height: 1500), format: format)
            .pngData { $0.fill(CGRect(x: 0, y: 0, width: 3000, height: 1500)) }
        let small = try #require(smallPhoto(photo))
        #expect(small.prefix(3) == Data([0xFF, 0xD8, 0xFF]))
        #expect(UIImage(data: small)?.size == CGSize(width: 2000, height: 1000))
        #expect(smallPhoto(Data("text".utf8)) == nil)
    }
}

/// The answer to a question, checked before it goes.
struct ChatReplyTests {
    private func question(
        _ format: ChatQuestionFormat = .text, multiple: Bool = false, required: Bool = false
    ) -> ChatQuestion {
        ChatQuestion(
            id: "q", header: nil, text: "Which?",
            options: ["a", "b", "c"].map {
                ChatQuestionOption(id: $0, label: $0, description: nil, preview: [])
            }, multiple: multiple, ownWords: true, format: format, secret: false,
            required: required)
    }

    @Test func oneOrSeveralAreChosenInTheOrderAskedIn() {
        var reply = ChatReply()
        reply.choose("c", question())
        reply.choose("a", question())
        #expect(reply.chosen == ["a"])
        let several = question(multiple: true)
        reply.choose("c", several)
        reply.choose("b", several)
        #expect(reply.chosen == ["a", "b", "c"])
        reply.choose("a", several)
        reply.words = " mine "
        #expect(reply.answers(several)?.answers == ["b", "c", " mine "])
    }

    @Test func whatIsAskedForIsAskedForAgain() {
        #expect(ChatReply().problem(question()) == nil)
        #expect(ChatReply().answers(question()) == nil)
        #expect(ChatReply().problem(question(required: true)) != nil)
        #expect(ChatReply(words: "1.5").problem(question(.integer)) != nil)
        #expect(ChatReply(words: " 2 ").problem(question(.integer)) == nil)
        #expect(ChatReply(words: " 2 ").answers(question(.integer))?.answers == ["2"])
        #expect(ChatReply(words: "nan").problem(question(.number)) != nil)
        #expect(ChatReply(words: "1.5").problem(question(.number)) == nil)
    }
}

struct ChatWordsTests {
    @Test func aTimeIsSaidAsFarAsItMatters() {
        #expect(duration(1) == "1s")
        #expect(duration(192_000) == "3m 12s")
        #expect(duration(3_900_000) == "1h 5m")
        #expect(duration(5, 5) == nil)
        #expect(tokens(43_987) == "44K")
    }

    @Test func aLongMessageShowsItsBeginning() {
        #expect(beginning(of: "short") == nil)
        #expect(beginning(of: String(repeating: "a", count: 2000))?.count == 901)
        let lines = beginning(of: (0..<40).map(String.init).joined(separator: "\n"))
        #expect(lines?.split(separator: "\n").count == 18)
    }

    @Test func whatAProgramWroteIsShownWithoutItsColours() {
        #expect(
            withoutEscapes("\u{1b}[1;31merror\u{1b}[0m\r\n\u{1b}]0;title\u{7}done") == "error\ndone"
        )
    }

    @Test func pastConversationsStandUnderTheirDays() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "Asia/Shanghai"))
        let now = Date(timeIntervalSince1970: 1_798_200_000)
        let past = { (hours: Double) in
            PastConversation(
                agent: AgentChoice(kind: "claude", label: "Claude", chat: true),
                session: "\(hours)",
                title: "", folder: "", folderName: "", folderMissing: false, branch: nil,
                updatedAt: UInt64((now.timeIntervalSince1970 - hours * 3600) * 1000), pane: nil)
        }
        let shown = days(
            of: [past(0), past(1), past(24), past(24 * 9)], calendar: calendar, now: now)
        #expect(shown.map(\.conversations.count) == [2, 1, 1])
        #expect(shown.prefix(2).map(\.title) == ["Today", "Yesterday"])
    }
}

/// A Chat the tests hold, which can refuse.
nonisolated private final class RefusingChat: Chat, @unchecked Sendable {
    let left = Mutex(0)
    init() { super.init(noHandle: Chat.NoHandle()) }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }
    override func send(parts: [ChatPart], steer: Bool) throws -> ChatSent {
        throw MobileError.Refused(message: "not now")
    }
    override func leave() { left.withLock { $0 += 1 } }
}

/// Whose connection drops `drops` uploads before one arrives.
nonisolated private final class DroppingChat: Chat, @unchecked Sendable {
    let drops: Mutex<Int>
    init(_ drops: Int) {
        self.drops = Mutex(drops)
        super.init(noHandle: Chat.NoHandle())
    }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }
    override func take() -> ChatChanges {
        ChatChanges(
            order: nil, rows: [], grown: [], now: current(earlier: .nothing), queue: nil,
            requests: nil, offer: nil, steps: [])
    }
    override func uploadFile(path: String) throws -> ChatPart {
        try drops.withLock { drops in
            drops -= 1
            if drops >= 0 { throw MobileError.Connection(message: "dropped") }
        }
        return .file(path: path)
    }
}

nonisolated private func current(earlier: ChatEarlier) -> ChatNow {
    ChatNow(
        updating: false, ended: nil, empty: false, earlier: earlier, phase: .ready, turn: nil,
        todo: [], subagents: [], mode: nil, model: nil, effort: nil, context: nil,
        working: false, steers: false, switches: false, takesImages: true)
}

/// Whose earlier pages do not come.
nonisolated private final class ShortChat: Chat, @unchecked Sendable {
    let asked = Mutex(0)
    init() { super.init(noHandle: Chat.NoHandle()) }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }
    override func take() -> ChatChanges {
        ChatChanges(
            order: ["a"],
            rows: [ChatRow(id: "a", content: .answer(blocks: [], running: false, cut: nil))],
            grown: [], now: current(earlier: .more), queue: nil, requests: nil, offer: nil,
            steps: [])
    }
    override func loadEarlier() throws {
        asked.withLock { $0 += 1 }
        throw MobileError.Refused(message: "not now")
    }
}

/// Whose one answer has a word more each time it is looked at.
nonisolated private final class GrowingChat: Chat, @unchecked Sendable {
    private let words = Mutex(0)
    init() { super.init(noHandle: Chat.NoHandle()) }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }
    override func take() -> ChatChanges {
        let count = words.withLock { words in
            words += 1
            return words
        }
        let blocks = [
            ChatBlock(
                id: 0, insets: [], marker: nil,
                content: .paragraph(
                    text: RichText(
                        text: Array(repeating: "word", count: count).joined(separator: " "),
                        spans: [])))
        ]
        return ChatChanges(
            order: count == 1 ? ["a"] : nil,
            rows: count == 1
                ? [ChatRow(id: "a", content: .answer(blocks: blocks, running: true, cut: nil))]
                : [],
            grown: count == 1
                ? [] : [ChatGrowth(id: "a", keep: 0, blocks: blocks, running: true, cut: nil)],
            now: nil, queue: nil, requests: nil, offer: nil, steps: [])
    }
}

/// The Chat on screen, and the terminal it takes the place of.
struct ChatSessionTests {
    private func session(_ chat: Chat) -> (Session, FakeClient, Alerts) {
        var world = Fixture.world(.idle)
        world.chat = chat
        let client = FakeClient(world)
        let (session, _, alerts, _) = Fixture.session(client)
        return (session, client, alerts)
    }

    private func until(_ met: () -> Bool) async throws {
        for _ in 0..<400 where !met() { try await Task.sleep(for: .milliseconds(5)) }
        #expect(met())
    }

    /// A Pane that becomes a Chat gives its size back, and one that becomes a terminal ends
    /// the Chat's watch, whichever page comes or goes first.
    @Test func aPaneChangesFromOneToTheOther() throws {
        let chat = RefusingChat()
        let (session, client, _) = session(chat)
        session.show(Fixture.ref, rows: 40, columns: 50, cellWidth: 8, cellHeight: 16)
        let room = try #require(session.enter(Fixture.ref))
        #expect(session.shown == Fixture.ref)
        #expect(client.state.withLock { $0.shows.last?.address } == nil)
        session.hide(Fixture.ref)
        #expect(session.chat === room, "the terminal's page going does not end it")
        #expect(session.enter(Fixture.ref) === room)
        #expect(client.state.withLock { $0.opened } == [7])

        session.show(Fixture.ref, rows: 40, columns: 50, cellWidth: 8, cellHeight: 16)
        #expect(session.chat == nil)
        #expect(chat.left.withLock { $0 } == 1)
        session.leave(Fixture.ref)
        #expect(session.shown == Fixture.ref, "nor does the Chat's page going hide the terminal")
    }

    /// The question stays with the direction that was asked for, and so does its yes.
    @Test(arguments: [true, false])
    func whatElseWouldEndIsAskedAbout(toChat: Bool) async throws {
        let (session, client, _) = session(RefusingChat())
        client.update { $0.askFails = .OtherProcesses(message: "vite") }
        session.change(Fixture.ref, toChat: toChat)
        try await until { session.switches[Fixture.ref]?.stop != nil }
        #expect(
            session.switches[Fixture.ref]
                == PaneSwitch(toChat: toChat, agent: "Claude", stop: .others("vite")))
        session.change(Fixture.ref, toChat: toChat, endOthers: true)
        try await until { client.state.withLock { $0.asked.count } == 2 }
        let side = toChat ? "chat" : "terminal"
        #expect(
            client.state.withLock { $0.asked } == ["switch 7 \(side)", "switch 7 \(side) alone"])
    }

    /// Whether the Pane is on its new side tells a switch that did not begin, which is an
    /// error, from an Agent that did not start there. A Chat says that itself.
    @Test(arguments: [(true, true), (true, false), (false, true), (false, false)])
    func aSwitchThatFailsIsSaidOnce(toChat: Bool, moved: Bool) async throws {
        let (session, client, alerts) = session(RefusingChat())
        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].chat = toChat == moved
            state.changes = [.device(address: Fixture.address)]
            state.askFails = .Refused(message: "no")
        }
        session.change(Fixture.ref, toChat: toChat)
        try await until { session.pane(Fixture.ref)?.chat == (toChat == moved) }
        try await until { moved || alerts.error != nil }
        try await until { toChat || !moved || session.switches[Fixture.ref]?.stop != nil }
        #expect((alerts.error == nil) == moved)
        #expect(
            session.switches[Fixture.ref]?.stop == (!toChat && moved ? .failed("no") : nil))
    }

    @Test func aNewChatStartsWithTheAgentLastUsedThatHasOne() async throws {
        let (session, client, _) = session(RefusingChat())
        for (last, agent) in [("codex", "codex"), ("grok", "claude"), (nil, "claude")] {
            _ = try await session.createChat(Fixture.address, 1, preferring: last)
            #expect(client.state.withLock { $0.asked.last } == "chat 1 \(agent)")
        }
    }

    @Test func aMessageThatDidNotGoIsBackInTheField() async throws {
        let (session, _, alerts) = session(RefusingChat())
        let room = try #require(session.enter(Fixture.ref))
        let writer = ChatWriter(room, drafts: session.drafts, alerts: alerts)
        writer.draft = ChatDraft()
        writer.draft.text = "hello"
        writer.send()
        #expect(writer.draft.isEmpty, "it leaves the field at once")
        try await until { !writer.draft.isEmpty }
        #expect(writer.draft.text == "hello")
        #expect(alerts.error != nil)
        writer.draft = ChatDraft()
    }

    /// In the background the phone loses its connections, and a file on its way with them.
    @Test(arguments: [(1, 1), (9, 0)])
    func aDroppedUploadGoesUpAgain(drops: Int, arrive: Int) async throws {
        let (session, _, alerts) = session(DroppingChat(drops))
        let room = try #require(session.enter(Fixture.ref))
        room.lay(ChatStyle(width: 402))
        let writer = ChatWriter(room, drafts: session.drafts, alerts: alerts)
        writer.draft = ChatDraft()
        writer.attach(file: URL(filePath: "/notes.txt"))
        #expect(writer.uploads.count == 1)
        for _ in 0..<60 where !writer.uploads.isEmpty {
            try await Task.sleep(for: .milliseconds(100))
        }
        #expect(writer.uploads.isEmpty)
        #expect(writer.draft.attached.count == arrive)
        #expect((alerts.error == nil) == (arrive == 1), "not for ever, and then it is said")
        writer.draft = ChatDraft()
    }

    /// Near the top it is asked for with every scroll, so one that fails waits for a Retry.
    @Test func anEarlierPageThatDoesNotComeIsAskedForOnce() async throws {
        let chat = ShortChat()
        let (session, _, _) = session(chat)
        let room = try #require(session.enter(Fixture.ref))
        room.lay(ChatStyle(width: 402))
        try await until { room.now != nil }
        let failed = {
            guard case .line(.notLoaded("not now"))? = room.items.first?.body else { return false }
            return true
        }
        room.loadEarlier()
        try await until { failed() }
        room.loadEarlier()
        #expect(chat.asked.withLock { $0 } == 1)
        room.loadEarlier(again: true)
        try await until { chat.asked.withLock { $0 } == 2 }
        try await until { failed() }
    }

    /// The page around the list would cost several times what the list does (ADR 0115).
    @Test func textThatArrivesDrawsOnlyTheListAgain() async throws {
        let (session, _, _) = session(GrowingChat())
        let room = try #require(session.enter(Fixture.ref))
        room.lay(ChatStyle(width: 402))
        try await until { !room.isEmpty }
        let redrawn = Mutex(0)
        withObservationTracking {
            _ = (room.isEmpty, room.now, room.queue, room.requests, room.offer, room.follow)
        } onChange: {
            redrawn.withLock { $0 += 1 }
        }
        let shown = { () -> String? in
            guard case .text(let piece)? = room.items.first?.body else { return nil }
            return piece.spoken
        }
        #expect(shown() == "word")
        room.refresh()
        try await until { shown() == "word word" }
        #expect(redrawn.withLock { $0 } == 0)
    }

    /// The sample Chat through what the page reads: the Request, its answer and what follows.
    @Test func aRequestIsAnsweredAndGoes() async throws {
        let told = Mutex<(@Sendable () -> Void)?>(nil)
        let (session, _, _) = session(
            DemoChat(.edit) { _ in told.withLock { $0 }?() })
        let room = try #require(session.enter(Fixture.ref))
        told.withLock { $0 = { Task { @MainActor in room.refresh() } } }
        room.lay(ChatStyle(width: 402))
        try await until { room.requests.count == 1 }
        #expect(!room.items.isEmpty)
        #expect(room.requests[0].options.count == 3)
        room.answer("edit", .option(id: "yes"))
        #expect(room.answering == ["edit"], "it is not answered twice")
        try await until { room.requests.isEmpty }
        #expect(room.now?.turn == nil)
        #expect(room.answering.isEmpty)
    }
}
