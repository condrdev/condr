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
        _ rows: [ChatRowContent], earlier: ChatEarlier = .nothing
    )
        -> [String]
    {
        let order = rows.indices.map { "\($0)" }
        let known = Dictionary(uniqueKeysWithValues: zip(order, rows))
        let type = ChatType(style: ChatStyle(width: 402))
        var texts: [String: LaidText] = [:]
        for case (let id, .answer(let blocks, _, _, _)) in known {
            texts[id] = type.lay(blocks, row: id)
        }
        let now = ChatNow(
            updating: false, ended: nil, empty: false, earlier: earlier, phase: .ready,
            running: false,
            todo: [], subagents: [], background: [], stopsSteps: false, mode: nil, model: nil,
            effort: nil, fast: false,
            ultracode: false, context: nil,
            working: false, steers: false, handsOver: false, takesImages: true,
            suggestion: [])
        return conversation(order, known, texts: texts, now: now).map { item in
            switch item.body {
            case .text(let piece), .card(let piece, _): piece.spoken
            case .line(.foot(let answer, let foot)): "foot \(answer) \(foot.endedAt ?? 0)"
            case .line(.earlier): "earlier"
            case .line(.note): "note"
            case .line(.row(.message(_, let parts, _, _, _, _, _, _), _)): parts.text
            case .line(.row(.steps, _)): "steps"
            case .line(.row(.files, _)): "files"
            case .line(.row(.outcome, _)): "outcome"
            case .line: "other"
            }
        }
    }

    private func answer(
        _ text: String, running: Bool = false, cut: UInt64? = nil, ended: UInt64? = nil
    )
        -> ChatRowContent
    {
        .answer(
            blocks: [paragraph(0, text)], running: running, cut: cut,
            foot: ended.map { ChatFoot(took: 6, endedAt: $0, forks: true) })
    }
    private func message(_ text: String, steered: Bool = false) -> ChatRowContent {
        .message(
            message: nil, parts: [.text(text: text)], sender: nil, at: nil, steered: steered,
            unconfirmed: false, sending: false, editing: .no)
    }
    private let steps = ChatRowContent.steps(
        line: .group(
            kind: .run, purpose: nil, counts: [ChatStepCount(kind: .run, tool: "", count: 2)],
            failed: 0), atWork: false, status: .completed, waits: false, now: nil, only: nil,
        images: [])
    private let files = ChatRowContent.files(turn: "t", files: [], added: 0, deleted: 0)

    @Test func aTurnEndsBelowItsFilesAndLeavesItsStepsWhereTheyWere() {
        #expect(
            lines([
                message("Hi"), answer("First"), steps, answer("Last", ended: 7), files,
                message("And"),
            ]) == ["Hi", "First", "steps", "Last", "files", "foot 3 7", "And"])
        #expect(
            lines([answer("So", cut: 9, ended: 7), message("And")])
                == ["So", "note", "foot 0 7", "And"])
        #expect(lines([answer("So", running: true)]) == ["So"])
    }

    @Test func aRowTellsHowOftenEachSortOfStepWasTaken() {
        let counts = [
            ChatStepCount(kind: .run, tool: "", count: 1),
            ChatStepCount(kind: .read, tool: "", count: 2),
            ChatStepCount(kind: .tool, tool: "navigate", count: 3),
        ]
        #expect(
            counts.words(atWork: false) == "Ran 1 command · Read 2 files · Called navigate 3 times")
        #expect(
            counts.words(atWork: true) == "Running 1 command · Reading 2 files · Calling navigate")
        #expect(ChatWork.command(text: "a\nb").words == "$ a b")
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

    private func list(_ items: [ChatItem], dimmed: String? = nil, follow: Int = 0) -> ChatList {
        ChatList(items: items, style: ChatStyle(width: 402), dimmed: dimmed, follow: follow)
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

    /// What an edited message takes with it, whether it was in sight or comes there.
    @Test func whatIsAfterAnEditedMessageIsDimmed() {
        let items = (0..<20).map { item($0) }
        let made = coordinator(items)
        let dimmed = { (index: Int) -> Bool? in
            made.view.layoutIfNeeded()
            let cell = made.view.cellForItem(at: IndexPath(item: index, section: 0))
            return cell.map { $0.alpha < 1 }
        }
        #expect(dimmed(19) == false)
        made.update(list(items, dimmed: "18"), animated: false)
        #expect([17, 18, 19].map(dimmed) == [false, true, true])
        made.update(list(items + [item(20)], dimmed: "18"), animated: false)
        #expect(dimmed(20) == true)
        made.update(list(items), animated: false)
        #expect([18, 19].map(dimmed) == [false, false])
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

    /// However little a hand moves it up, new text does not take it back, and it need not be
    /// brought down to the last point again.
    @Test func aLittleWayUpLeavesTheEnd() {
        let made = coordinator((0..<20).map { item($0) })
        final class Hand: UIScrollView {
            override var isDecelerating: Bool { true }
        }
        let hand = Hand()
        let move = { (offset: CGFloat) in
            hand.contentOffset.y = offset
            made.scrollViewDidScroll(hand)
            made.view.contentOffset.y = offset
        }
        let last = end(made.view)
        move(last - 5)
        #expect(!made.following)
        made.update(list((0..<21).map { item($0) }), animated: false)
        #expect(made.view.contentOffset.y == last - 5)

        move(end(made.view) - 40)
        #expect(!made.following)
        move(end(made.view) - 20)
        #expect(made.following)
        // What came meanwhile is no way up.
        made.update(list((0..<22).map { item($0) }), animated: false)
        #expect(made.view.contentOffset.y == end(made.view))

        #expect(made.scrollViewShouldScrollToTop(made.view))
        #expect(!made.following, "the status bar leads to the top, and it stays there")

        let short = coordinator([item(0)])
        #expect(short.scrollViewShouldScrollToTop(short.view))
        #expect(short.following, "all of it is in sight")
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

    /// Some only want to be agreed to.
    @Test func aQuestionWithoutFieldsIsAgreedTo() {
        #expect([ChatQuestion]().answer([:]) == .answers(answers: []))
        #expect([question()].answer([:]) == .deny(reason: nil), "all of it was passed over")
        #expect(
            [question()].answer(["q": ChatReply(chosen: ["a"])])
                == .answers(answers: [ChatQuestionAnswer(question: "q", answers: ["a"])]))
    }

    @Test func theTitleIsTheQuestionOnShow() {
        var second = question()
        second.header = "Panes"
        let request = ChatRequest(
            id: "r", content: .question(message: nil, questions: [question(), second]),
            blocking: true, whole: true)
        #expect(request.title("Claude") == "Which?")
        #expect(request.title("Claude", at: 1) == "Panes")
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

    /// The system does not know the word, so it does not inflect it.
    @Test func subagentsAreCounted() {
        #expect(localized("\(1) subagents") == "1 subagent")
        #expect(localized("\(2) subagents") == "2 subagents")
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

/// One the tests say what of it there is, and what becomes of what is asked of it.
nonisolated final class ScriptedChat: Chat, @unchecked Sendable {
    struct State {
        var now = current(earlier: .nothing)
        var requests: [ChatRequest] = []
        var offer: ChatOffer?
        /// What the next Calls throw, first to last; one that throws nothing is taken.
        var fails: [MobileError?] = []
        var left = 0
        var interrupted = 0
        /// What was sent in another message's place, and for which of them ending the rest.
        var edited: [(row: String, parts: [ChatPart])] = []
        var ended: [String] = []
        var sent: [[ChatPart]] = []
        var filesStay = false
        /// What is taken out of the queue.
        var queued: [ChatPart] = []
        var forked = 0
    }
    let state = Mutex(State())
    /// Holds what is sent and what goes up until it is let go.
    let gate = DispatchSemaphore(value: 0)
    let held: Bool

    init(held: Bool = false) {
        self.held = held
        super.init(noHandle: Chat.NoHandle())
    }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }

    private func call() throws {
        if held { gate.wait() }
        let failure = state.withLock { $0.fails.isEmpty ? nil : $0.fails.removeFirst() }
        if let failure { throw failure }
    }
    override func leave() { state.withLock { $0.left += 1 } }
    override func interrupt() throws { state.withLock { $0.interrupted += 1 } }
    override func take() -> ChatChanges {
        state.withLock {
            ChatChanges(
                order: [], rows: [], grown: [], now: $0.now, queue: nil, requests: $0.requests,
                offer: $0.offer, steps: false)
        }
    }
    override func send(parts: [ChatPart], steer: Bool) throws -> ChatSent {
        state.withLock { $0.sent.append(parts) }
        try call()
        return .delivered
    }
    override func sendEdited(row: String, parts: [ChatPart], endOthers: Bool) throws -> ChatSent {
        state.withLock {
            $0.edited.append((row, parts))
            if endOthers { $0.ended.append(row) }
        }
        try call()
        return .delivered
    }
    override func filesStay(row: String) -> Bool { state.withLock { $0.filesStay } }
    override func takeBack(message: String) throws -> [ChatPart] {
        try call()
        return state.withLock { $0.queued }
    }
    override func fork(row: String) throws -> UInt64 {
        state.withLock { $0.forked += 1 }
        try call()
        return 9
    }
    override func answer(request: String, answer: ChatAnswer) throws {
        try call()
    }
    override func uploadFile(path: String) throws -> ChatPart {
        try call()
        return .file(path: path)
    }
    override func uploadImage(image: Data, mime: String, name: String?) throws -> ChatPart {
        try call()
        return .image(
            image: ChatImage(id: name ?? "", mime: mime, name: name, bytes: UInt64(image.count)))
    }
}

nonisolated func current(earlier: ChatEarlier) -> ChatNow {
    ChatNow(
        updating: false, ended: nil, empty: false, earlier: earlier, phase: .ready, running: false,
        todo: [], subagents: [], background: [], stopsSteps: false, mode: nil, model: nil,
        effort: nil, fast: false,
        ultracode: false, context: nil,
        working: false, steers: false, handsOver: false, takesImages: true,
        suggestion: [])
}

/// Whose earlier pages do not come.
nonisolated private final class ShortChat: Chat, @unchecked Sendable {
    let asked = Mutex(0)
    init() { super.init(noHandle: Chat.NoHandle()) }
    @available(*, unavailable) required init(unsafeFromHandle handle: UInt64) { fatalError() }
    override func take() -> ChatChanges {
        ChatChanges(
            order: ["a"],
            rows: [
                ChatRow(
                    id: "a",
                    content: .answer(
                        blocks: [], running: false, cut: nil,
                        foot: ChatFoot(took: nil, endedAt: nil, forks: true)))
            ],
            grown: [], now: current(earlier: .more), queue: nil, requests: nil, offer: nil,
            steps: false)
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
                ? [
                    ChatRow(
                        id: "a",
                        content: .answer(blocks: blocks, running: true, cut: nil, foot: nil))
                ] : [],
            grown: count == 1
                ? []
                : [
                    ChatGrowth(
                        id: "a", keep: 0, blocks: blocks, running: true, cut: nil,
                        foot: ChatFoot(took: nil, endedAt: nil, forks: true))
                ],
            now: nil, queue: nil, requests: nil, offer: nil, steps: false)
    }
}

/// The Chat on screen, and the terminal it takes the place of.
struct ChatSessionTests {
    private func session(_ chat: Chat, drafts: ChatDrafts? = nil) -> (
        Session, FakeClient, Alerts
    ) {
        var world = Fixture.world(.idle)
        world.chat = chat
        let client = FakeClient(world)
        let (session, _, alerts, _) = Fixture.session(client, drafts: drafts)
        return (session, client, alerts)
    }

    /// Its Chat, opened and read once.
    private func open(_ session: Session) async throws -> ChatRoom {
        let room = try #require(session.enter(Fixture.ref))
        room.lay(ChatStyle(width: 402))
        try await until { room.now != nil }
        return room
    }

    /// Has the room read what `chat` became.
    private func show(
        _ room: ChatRoom, _ chat: ScriptedChat, _ change: (inout ScriptedChat.State) -> Void
    ) async throws {
        chat.state.withLock { change(&$0) }
        let ids = chat.state.withLock { Set($0.requests.map(\.id)) }
        let now = chat.state.withLock { $0.now }
        room.refresh()
        try await until { Set(room.requests.map(\.id)) == ids && room.now == now }
    }

    private func request(_ id: String, blocking: Bool = true) -> ChatRequest {
        ChatRequest(id: id, content: .unknown(summary: ""), blocking: blocking, whole: true)
    }

    private let photo = UIGraphicsImageRenderer(size: CGSize(width: 8, height: 8)).pngData {
        $0.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
    }

    private func until(_ met: () -> Bool) async throws {
        for _ in 0..<400 where !met() { try await Task.sleep(for: .milliseconds(5)) }
        #expect(met())
    }

    /// A Pane that becomes a Chat gives its size back, and one that becomes a terminal ends
    /// the Chat's watch, whichever page comes or goes first.
    @Test func aPaneChangesFromOneToTheOther() throws {
        let chat = ScriptedChat()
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
        #expect(chat.state.withLock { $0.left } == 1)
        session.leave(Fixture.ref)
        #expect(session.shown == Fixture.ref, "nor does the Chat's page going hide the terminal")
    }

    /// The question stays with the direction that was asked for, and so does its yes.
    @Test(arguments: [true, false])
    func whatElseWouldEndIsAskedAbout(toChat: Bool) async throws {
        let (session, client, _) = session(ScriptedChat())
        client.update { $0.askFails = .OtherProcesses(message: "vite") }
        session.change(Fixture.ref, toChat: toChat)
        try await until { session.handovers[Fixture.ref]?.stop != nil }
        #expect(
            session.handovers[Fixture.ref]
                == PaneHandover(toChat: toChat, agent: "Claude", stop: .others("vite")))
        session.change(Fixture.ref, toChat: toChat, endOthers: true)
        try await until { client.state.withLock { $0.asked.count } == 2 }
        let side = toChat ? "chat" : "terminal"
        #expect(
            client.state.withLock { $0.asked } == [
                "hand over 7 \(side)", "hand over 7 \(side) alone",
            ])
    }

    /// Nobody else would say that the connection ended it.
    @Test(arguments: [true, false])
    func aHandoverThatIsCutOffIsSaidUnlessItWasGivenUp(givenUp: Bool) async throws {
        let (session, client, alerts) = session(ScriptedChat())
        client.update { $0.askFails = .Interrupted(message: "cut off") }
        session.change(Fixture.ref, toChat: true)
        if givenUp { session.cancelChange(Fixture.ref) }
        try await until { client.state.withLock { $0.asked.count } == 1 }
        for _ in 0..<20 { try await Task.sleep(for: .milliseconds(5)) }
        #expect(alerts.error == (givenUp ? nil : "cut off"))
    }

    /// Whether the Pane is on its new side tells a handover that did not begin, which is an
    /// error, from an Agent that did not start there. A Chat says that itself.
    @Test(arguments: [(true, true), (true, false), (false, true), (false, false)])
    func aHandoverThatFailsIsSaidOnce(toChat: Bool, moved: Bool) async throws {
        let (session, client, alerts) = session(ScriptedChat())
        client.update { state in
            state.workspaces[Fixture.address]?[0].panes[0].chat = toChat == moved
            state.changes = [.device(address: Fixture.address)]
            state.askFails = .Refused(message: "no")
        }
        session.change(Fixture.ref, toChat: toChat)
        try await until { session.pane(Fixture.ref)?.chat == (toChat == moved) }
        try await until { moved || alerts.error != nil }
        try await until { toChat || !moved || session.handovers[Fixture.ref]?.stop != nil }
        #expect((alerts.error == nil) == moved)
        #expect(
            session.handovers[Fixture.ref]?.stop == (!toChat && moved ? .failed("no") : nil))
    }

    @Test func aNewChatStartsWithTheAgentLastUsedThatHasOne() async throws {
        let (session, client, _) = session(ScriptedChat())
        for (last, agent) in [("codex", "codex"), ("grok", "claude"), (nil, "claude")] {
            _ = try await session.createChat(Fixture.address, 1, preferring: last)
            #expect(client.state.withLock { $0.asked.last } == "chat 1 \(agent)")
        }
    }

    /// Were iOS to end the app now, the text would be nowhere else.
    @Test func aMessageIsKeptUntilItIsAnswered() async throws {
        let chat = ScriptedChat(held: true)
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let (session, _, _) = session(chat, drafts: drafts)
        let writer = try await open(session).writer
        writer.draft.text = "hello"
        writer.send()
        #expect(writer.draft.isEmpty, "it leaves the field at once")
        writer.draft.text = "and"
        #expect(drafts[Fixture.ref].text == "hello\nand")
        try await until { writer.sending.first?.late == true }
        chat.gate.signal()
        try await until { writer.sending.isEmpty }
        #expect(drafts[Fixture.ref].text == "and")
    }

    /// The page may have been left and opened again since.
    @Test func aMessageThatDidNotGoIsBackInTheField() async throws {
        let chat = ScriptedChat(held: true)
        chat.state.withLock { $0.fails = [.Refused(message: "not now")] }
        let (session, _, alerts) = session(chat)
        let left = try await open(session)
        left.writer.draft.text = "hello"
        left.writer.send()
        session.leave(Fixture.ref)
        let room = try await open(session)
        #expect(room !== left)
        #expect(room.writer.room === room, "what is asked next goes to the open one")
        #expect(room.writer.draft.isEmpty)
        chat.gate.signal()
        try await until { !room.writer.draft.isEmpty }
        #expect(room.writer.draft.text == "hello")
        #expect(alerts.error == "not now")
    }

    /// In the background the phone loses its connections, and a file on its way with them.
    @Test(arguments: [1, 3])
    func aDroppedUploadGoesUpAgain(drops: Int) async throws {
        let chat = ScriptedChat()
        chat.state.withLock {
            $0.fails = Array(repeating: .Connection(message: "dropped"), count: drops)
        }
        let (session, _, alerts) = session(chat)
        let room = try await open(session)
        let writer = room.writer
        writer.attach(file: URL(filePath: "/notes.txt"))
        #expect(!writer.isReady, "nothing leaves without it")
        let failed = { writer.uploads.values.first?.failed == "dropped" }
        for _ in 0..<60 where writer.uploads.count == 1 && !failed() {
            try await Task.sleep(for: .milliseconds(100))
        }
        #expect(failed() == (drops == 3), "not for ever, and then it is said")
        #expect((alerts.error == nil) == (drops == 1))
        // Connected once more, what was given up goes too.
        try await show(room, chat) { $0.now.updating = true }
        try await show(room, chat) { $0.now.updating = false }
        try await until { writer.uploads.isEmpty }
        #expect(writer.draft.attached == [.file(path: "/notes.txt")])
        #expect(writer.isReady)
    }

    /// Chosen while the phone catches up, it is sent once it has.
    @Test func whatIsChosenWithoutAConnectionWaitsForIt() async throws {
        let chat = ScriptedChat()
        chat.state.withLock {
            $0.now.updating = true
            $0.fails = [.Connection(message: "not connected")]
        }
        let (session, _, alerts) = session(chat)
        let room = try await open(session)
        room.writer.draft.text = String(repeating: "long ", count: 40_000)
        room.writer.typed(from: "")
        #expect(room.writer.draft.text.isEmpty)
        try await until { chat.state.withLock { $0.fails.isEmpty } }
        // Longer than it looks for a connection that is there already.
        try await Task.sleep(for: .milliseconds(1200))
        #expect(room.writer.uploads.count == 1)
        try await show(room, chat) { $0.now.updating = false }
        try await until { room.writer.uploads.isEmpty }
        #expect(room.writer.draft.attached.count == 1)
        #expect(alerts.error == nil)
    }

    /// It may be a photo just taken, which is nowhere else.
    @Test func whatDidNotGoUpStaysToGoAgain() async throws {
        let chat = ScriptedChat()
        chat.state.withLock { $0.fails = [.Refused(message: "disk full")] }
        let (session, _, alerts) = session(chat)
        let writer = try await open(session).writer
        writer.attach(photo: nil) { [photo] in photo }
        try await until { writer.uploads.values.first?.failed != nil }
        #expect(alerts.error == "disk full")
        #expect(!writer.isReady)
        let id = try #require(writer.uploads.keys.first)
        writer.attachAgain(id)
        try await until { writer.uploads.isEmpty }
        #expect(writer.draft.attached.count == 1)

        writer.attach(photo: "notes.png") { Data("text".utf8) }
        try await until { writer.uploads.isEmpty }
        #expect(writer.draft.attached.count == 1, "one that is no image is not kept")
    }

    /// One from iCloud takes its time, which is no reason to leave without it.
    @Test func photosKeepTheOrderTheyWereChosenIn() async throws {
        let (session, _, _) = session(ScriptedChat())
        let writer = try await open(session).writer
        writer.draft.text = "look"
        #expect(writer.isReady)
        writer.attach(photo: "slow") { [photo] in
            try await Task.sleep(for: .milliseconds(200))
            return photo
        }
        writer.attach(photo: "quick") { [photo] in photo }
        writer.attach(photo: "taken away") { [photo] in photo }
        #expect(!writer.isReady)
        writer.drop(writer.draft.attached[2])
        try await until { writer.uploads.count == 1 }
        #expect(!writer.isReady)
        try await until { writer.isReady }
        let names = writer.draft.parts.images.map(\.name)
        #expect(names == ["slow", "quick"])
    }

    /// An image the model cannot see waits for another model, wherever it was chosen.
    @Test func anImageTheModelDoesNotTakeIsNotSent() async throws {
        let chat = ScriptedChat()
        chat.state.withLock { $0.now.takesImages = false }
        let (session, _, _) = session(chat)
        let room = try await open(session)
        let file = URL.temporaryDirectory.appending(path: "\(UUID().uuidString).png")
        try photo.write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        room.writer.attach(file: file)
        try await until { room.writer.uploads.isEmpty }
        #expect(room.writer.draft.attached.first?.isImage == true)
        #expect(room.writer.imagesRefused)
        #expect(!room.writer.isReady)
        try await show(room, chat) { $0.now.takesImages = true }
        try await until { room.writer.isReady }
    }

    /// Ten photos on their way once held every thread Swift has.
    @Test func uploadsHoldUpNothingElse() async throws {
        let chat = ScriptedChat(held: true)
        let (session, _, _) = session(chat)
        let room = try await open(session)
        for index in 0..<60 { room.writer.attach(file: URL(filePath: "/\(index).txt")) }
        room.writer.interrupt()
        try await until { chat.state.withLock { $0.interrupted } == 1 }
        for _ in 0..<60 { chat.gate.signal() }
        try await until { room.writer.uploads.isEmpty }
    }

    /// Its second tap lands on Interrupt, which Send became.
    @Test func aDoubleTapOnSendInterruptsNothing() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let writer = try await open(session).writer
        writer.draft.text = "hello"
        writer.send()
        writer.interrupt()
        try await Task.sleep(for: .milliseconds(600))
        #expect(chat.state.withLock { $0.interrupted } == 0)
        writer.interrupt()
        try await until { chat.state.withLock { $0.interrupted } == 1 }
    }

    @Test func whatOnlyOpensAMenuIsNoMessage() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        room.writer.draft.text = "/model "
        #expect(!room.writer.opensMenu(), "there is nothing to choose")
        chat.state.withLock {
            let model = ChatModelChoice(
                id: "m", label: "M", description: nil, efforts: [], fast: nil, takesImages: true)
            let own = ["model", "fast"].map {
                ChatCommand(name: $0, description: nil, hint: nil, fromCondr: true)
            }
            $0.offer = ChatOffer(
                modes: [], models: [model], commands: own, compacts: false, ultracode: false)
        }
        room.refresh()
        try await until { room.offer != nil }
        #expect(room.writer.opensMenu())
        #expect(room.writer.draft.isEmpty)
        room.writer.draft.text = "/model opus"
        #expect(!room.writer.opensMenu())
        room.writer.draft.text = "/fast"
        #expect(!room.writer.opensMenu(), "the model has no Fast mode")
    }

    /// Its page keeps the width it told the one before.
    @Test func aChatWatchedAnewIsRead() async throws {
        let (session, _, _) = session(ScriptedChat())
        let left = try await open(session)
        session.enterAgain(Fixture.ref)
        let room = try #require(session.chat)
        #expect(room !== left)
        try await until { room.now != nil }
    }

    /// Nothing of a Device that was forgotten is stored again.
    @Test func aForgottenDevicesDraftsAreGone() async throws {
        let chat = ScriptedChat(held: true)
        chat.state.withLock { $0.fails = [.Refused(message: "no")] }
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let (session, _, alerts) = session(chat, drafts: drafts)
        let writer = try await open(session).writer
        writer.draft.text = "hello"
        writer.send()
        session.forget(Fixture.address)
        chat.gate.signal()
        try await until { alerts.error != nil }
        #expect(drafts[Fixture.ref].isEmpty)
    }

    // MARK: Editing and forking

    /// A message of the conversation, and what it is written with.
    private let message: [ChatPart] = [
        .file(path: "/tmp/log.txt"), .text(text: "Look at "),
        .reference(path: "src/main.rs", folder: false),
    ]

    /// With "later" written, and then the message in `row` edited to say "Read it" too.
    private func edit(_ writer: ChatWriter, _ row: String = "entry:1") {
        writer.draft.text = "later"
        writer.edit(row, message)
        writer.draft.text += "\nRead it"
    }

    private var edited: [ChatPart] { message + [.text(text: "\nRead it")] }

    @Test func whatIsWrittenComesBackWhenAnEditIsLeft() async throws {
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let (session, _, _) = session(ScriptedChat(), drafts: drafts)
        let writer = try await open(session).writer
        edit(writer)
        #expect(writer.editing?.row == "entry:1")
        #expect(writer.draft.parts == edited)
        #expect(drafts[Fixture.ref].text == "later", "the edited text is no draft")
        writer.edit("entry:2", [.text(text: "Another")])
        #expect(writer.editing?.row == "entry:2")
        #expect(writer.draft.text == "Another")
        writer.stopEditing()
        #expect(writer.editing == nil)
        #expect(writer.draft.text == "later")
        #expect(writer.draft.attached.isEmpty)
        #expect(drafts[Fixture.ref].text == "later")
    }

    /// The field has what was put aside at once, which the second tap of a double tap is not for.
    @Test func anEditedMessageIsSentInItsPlace() async throws {
        let chat = ScriptedChat(held: true)
        let (session, _, alerts) = session(chat)
        let writer = try await open(session).writer
        edit(writer)
        writer.send()
        #expect(writer.editing == nil)
        #expect(writer.goesBack, "what the Agent asks is not to be answered")
        #expect(writer.draft.text == "later")
        #expect(writer.sending.isEmpty, "the conversation shows it")
        writer.send()
        chat.gate.signal()
        try await until { chat.state.withLock { $0.edited.count } == 1 }
        try await Task.sleep(for: .milliseconds(50))
        let state = chat.state.withLock { $0 }
        #expect(state.edited.first?.row == "entry:1")
        #expect(state.edited.first?.parts == edited)
        #expect(state.ended.isEmpty && state.sent.isEmpty)
        #expect(!writer.goesBack)
        #expect(writer.draft.text == "later")
        #expect(alerts.error == nil)
    }

    @Test func whatAnEditWouldEndIsAskedAbout() async throws {
        let chat = ScriptedChat()
        chat.state.withLock { $0.fails = [.OtherProcesses(message: "vite")] }
        let (session, _, alerts) = session(chat)
        let writer = try await open(session).writer
        edit(writer)
        writer.send()
        try await until { writer.editing?.others == "vite" }
        #expect(writer.draft.parts == edited, "it is edited meanwhile")
        #expect(alerts.error == nil)
        writer.sendEdited(endOthers: true)
        try await until { chat.state.withLock { $0.ended } == ["entry:1"] }
        #expect(chat.state.withLock { $0.edited.last?.parts } == edited)
        #expect(writer.draft.text == "later")
    }

    /// Its place may be gone, and then it can only go at the end.
    @Test(arguments: [true, false])
    func anEditedMessageThatDidNotGoIsBack(gone: Bool) async throws {
        let chat = ScriptedChat()
        chat.state.withLock {
            $0.fails = [gone ? .MessageGone(message: "no") : .Refused(message: "no")]
        }
        let drafts = ChatDrafts(defaults: Fixture.defaults())
        let (session, _, alerts) = session(chat, drafts: drafts)
        let writer = try await open(session).writer
        edit(writer)
        writer.send()
        try await until { alerts.error == "no" }
        #expect((writer.editing == nil) == gone)
        if gone {
            #expect(writer.draft.text == "Look at @src/main.rs\nRead it\nlater")
        } else {
            #expect(writer.draft.parts == edited)
            #expect(writer.editing?.others == nil)
            #expect(drafts[Fixture.ref].text == "later")
            writer.stopEditing()
            #expect(writer.draft.text == "later")
        }
    }

    /// What comes back while a message is edited is none of that message.
    @Test func nothingIsLostToAnEdit() async throws {
        let chat = ScriptedChat(held: true)
        chat.state.withLock { $0.fails = [.Refused(message: "no")] }
        let (session, _, alerts) = session(chat)
        let writer = try await open(session).writer
        writer.draft.text = "sent"
        writer.send()
        writer.attach(photo: "aside") { [photo] in photo }
        edit(writer)
        writer.attach(photo: "of the edit") { [photo] in photo }
        #expect(writer.uploads.count == 2)
        chat.gate.signal()
        try await until { alerts.error == "no" }
        #expect(writer.draft.text.hasPrefix("Look at"))
        for _ in 0..<2 { chat.gate.signal() }
        try await until { writer.uploads.isEmpty }
        #expect(writer.draft.parts.images.map(\.name) == ["of the edit"])

        writer.attach(photo: "on its way") { [photo] in photo }
        writer.stopEditing()
        #expect(writer.uploads.isEmpty, "it goes with the edit")
        #expect(writer.draft.text == "sent\nlater")
        #expect(writer.draft.parts.images.map(\.name) == ["aside"])
        chat.gate.signal()
    }

    @Test func anEditThatWaitsIsTakenBackAsOne() async throws {
        let chat = ScriptedChat()
        chat.state.withLock { $0.queued = self.message }
        let (session, _, _) = session(chat)
        let writer = try await open(session).writer
        writer.draft.text = "later"
        writer.takeBack("q", edits: "entry:1")
        try await until { writer.editing?.row == "entry:1" }
        #expect(writer.draft.parts == message)
        writer.stopEditing()
        writer.takeBack("q")
        try await until { writer.draft.text == "Look at @src/main.rs\nlater" }
        #expect(writer.editing == nil)
    }

    /// The Agent works on while the message is edited.
    @Test func whetherFilesStayIsAskedAgain() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        edit(room.writer)
        #expect(room.writer.editing?.filesStay == false)
        chat.state.withLock { $0.filesStay = true }
        room.refresh()
        try await until { room.writer.editing?.filesStay == true }
    }

    @Test func aForkIsOpenedOnce() async throws {
        let chat = ScriptedChat(held: true)
        chat.state.withLock { $0.fails = [nil, .Refused(message: "no")] }
        var world = Fixture.world(.idle)
        world.chat = chat
        let (session, router, alerts, _) = Fixture.session(FakeClient(world))
        _ = try await open(session)
        session.fork("entry:2")
        session.fork("entry:2")
        chat.gate.signal()
        let fork = PaneRef(address: Fixture.address, pane: 9)
        try await until { router.agentsPath == [.pane(fork)] }
        #expect(chat.state.withLock { $0.forked } == 1)
        try await Task.sleep(for: .milliseconds(20))
        session.fork("entry:2")
        chat.gate.signal()
        try await until { alerts.error == "no" }
        #expect(router.agentsPath.count == 1)
    }

    /// ADR 0119: it is only written by taking it, and is there while nothing else is.
    @Test func whatTheAgentExpectsNextIsWrittenByTakingIt() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        let writer = room.writer
        #expect(writer.suggestion == nil)
        let next: [ChatPart] = [
            .text(text: "Review\n"), .reference(path: "src/a.rs", folder: false),
            .text(text: " and "), .file(path: "/tmp/b.md"),
        ]
        #expect(next.words == "Review @src/a.rs and b.md")
        try await show(room, chat) { $0.now.suggestion = next }
        #expect(writer.suggestion == next)
        writer.draft.text = " "
        #expect(writer.suggestion == nil)
        writer.takeSuggestion()
        #expect(writer.draft.text == " ")
        writer.draft.text = ""
        writer.edit("m1", [.text(text: "")])
        #expect(writer.suggestion == nil)
        writer.stopEditing()

        writer.takeSuggestion()
        #expect(writer.draft == ChatDraft().after(next))
        #expect(writer.suggestion == nil)
        #expect(chat.state.withLock { $0.sent.isEmpty })
        writer.send()
        #expect(writer.draft.isEmpty && writer.suggestion == nil, "it is on its way")
        try await until { writer.sending.isEmpty }
        #expect(chat.state.withLock { $0.sent }.count == 1)
    }

    // MARK: Requests

    @Test func whatHoldsTheAgentComesFirst() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        #expect(!room.queuesMessages)
        try await show(room, chat) { $0.requests = [self.request("q", blocking: false)] }
        #expect(!room.queuesMessages, "a message goes past this one at once")
        try await show(room, chat) { $0.now.working = true }
        #expect(room.queuesMessages, "though no Turn has begun, or a subagent outlasts it")
        try await show(room, chat) { $0.now.working = false }
        try await show(room, chat) {
            $0.requests = [
                self.request("q", blocking: false), self.request("a"), self.request("b"),
            ]
        }
        #expect(room.requests.map(\.id) == ["a", "b", "q"])
        #expect(room.queuesMessages)
        #expect(room.folded.isEmpty)
    }

    /// A reason is written for one Request when it is answered elsewhere: the next letters and
    /// taps are not for the one that comes.
    @Test func aRequestThatComesUnderAHandThatTypesWaitsOnItsBar() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        try await show(room, chat) { $0.requests = [self.request("a"), self.request("b")] }
        room.typing = true
        try await show(room, chat) { $0.requests = [self.request("b")] }
        #expect(room.folded == ["b"])
        room.typing = false
        try await show(room, chat) { $0.requests = [self.request("c")] }
        #expect(room.folded.isEmpty)

        room.typing = true
        try await show(room, chat) { $0.requests = [] }
        try await show(room, chat) { $0.requests = [self.request("d")] }
        #expect(room.folded == ["d"], "the field may be empty")
    }

    @Test func theRequestBeingWrittenInStays() async throws {
        let chat = ScriptedChat()
        let (session, _, _) = session(chat)
        let room = try await open(session)
        try await show(room, chat) { $0.requests = [self.request("q", blocking: false)] }
        room.typing = true
        room.forms["q"] = ChatForm(reason: "since")
        try await show(room, chat) {
            $0.requests = [self.request("q", blocking: false), self.request("a")]
        }
        #expect(room.requests.map(\.id) == ["q", "a"])
        #expect(room.folded.isEmpty)
        #expect(room.forms["q"]?.reason == "since")
        try await show(room, chat) { $0.requests = [self.request("a")] }
        #expect(room.forms.isEmpty)
    }

    @Test func whoAnswersSecondIsTold() async throws {
        let chat = ScriptedChat()
        chat.state.withLock {
            $0.requests = [self.request("a")]
            $0.fails = [.RequestClosed(message: "it was answered already")]
        }
        let (session, _, alerts) = session(chat)
        let room = try await open(session)
        room.answer("a", .deny(reason: nil))
        try await until { alerts.notice != nil }
        #expect(alerts.error == nil)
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
        #expect(room.forks == ["a"], "it says so as it grows")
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
        #expect(room.now?.running == false)
        #expect(room.answering.isEmpty)
    }
}
