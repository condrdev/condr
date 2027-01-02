import CondrKit
import CoreText
import UIKit

// A Chat's text, laid out off the main thread and only drawn on it (ADR 0115,
// `docs/research/chat-phone-text-layout.md`).

/// What text is laid out for: when either changes, all of it is laid out again. Dark mode is
/// no part of it, since colours are chosen as a piece is drawn.
nonisolated struct ChatStyle: Hashable, Sendable {
    /// The page's, margins included.
    var width: CGFloat
    var category: UIContentSizeCategory = .large

    /// The space at either side of the page.
    static let margin: CGFloat = 16
    var column: CGFloat { max(80, width - Self.margin * 2) }

    /// A card's own, inside it.
    static let padding: CGFloat = 12

    func scaled(_ size: CGFloat, _ style: UIFont.TextStyle) -> CGFloat {
        UIFontMetrics(forTextStyle: style).scaledValue(
            for: size, compatibleWith: UITraitCollection(preferredContentSizeCategory: category))
    }
}

/// Up to 16 lines of a block. A long block is several, so that drawing one that grows does
/// not cost more as it does.
nonisolated final class Piece: @unchecked Sendable {
    enum Tone: Int { case text, secondary, link, added, removed }
    enum Shade { case code, quote, line, added, removed, strike(Tone) }
    struct Line {
        let line: CTLine
        /// Empty when all of it is plain text.
        let runs: [(run: CTRun, tone: Tone)]
        let origin: CGPoint
    }

    /// What it was laid out from, to tell whether it still stands.
    let source: NSAttributedString
    let lines: [Line]
    let fills: [(rect: CGRect, shade: Shade)]
    /// A to-do's box, by its symbol.
    let boxes: [(rect: CGRect, symbol: String)]
    let links: [(rect: CGRect, url: URL, words: String)]
    let size: CGSize
    /// What a screen reader says.
    let spoken: String
    let heading: Bool

    init(_ draft: Draft, source: NSAttributedString, spoken: String? = nil, heading: Bool = false) {
        self.source = source
        lines = draft.lines
        fills = draft.fills
        boxes = draft.boxes
        links = draft.links
        size = CGSize(width: draft.width.rounded(.up), height: draft.y.rounded(.up))
        self.spoken = spoken ?? source.string
        self.heading = heading
    }

    /// A piece as it is put together, from the top down.
    struct Draft {
        var lines: [Line] = []
        var fills: [(rect: CGRect, shade: Shade)] = []
        var boxes: [(rect: CGRect, symbol: String)] = []
        var links: [(rect: CGRect, url: URL, words: String)] = []
        var y: CGFloat = 0
        var width: CGFloat = 0

        /// Puts a line at `x`, in a row of `pitch` whose top is `top`.
        mutating func put(_ line: CTLine, x: CGFloat, top: CGFloat, pitch: CGFloat, font: UIFont) {
            let baseline = top + (pitch - font.ascender + font.descender) / 2 + font.ascender
            let origin = CGPoint(x: x, y: baseline)
            var runs: [(run: CTRun, tone: Tone)] = []
            var plain = true
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let attributes = CTRunGetAttributes(run) as NSDictionary
                let tone =
                    (attributes[ChatType.tone] as? Int).flatMap(Tone.init(rawValue:)) ?? .text
                runs.append((run, tone))
                if tone != .text { plain = false }
                guard
                    attributes[ChatType.code] != nil || attributes[ChatType.strike] != nil
                        || attributes[ChatType.link] != nil
                else { continue }
                let start = CTLineGetOffsetForStringIndex(
                    line, CTRunGetStringRange(run).location, nil)
                let kern = attributes[NSAttributedString.Key.kern] as? CGFloat ?? 0
                let wide = CTRunGetTypographicBounds(run, CFRange(), nil, nil, nil) - kern
                let rect = CGRect(
                    x: x + start, y: baseline - font.ascender, width: wide,
                    height: font.ascender - font.descender)
                if attributes[ChatType.code] != nil {
                    let chip = rect.insetBy(dx: -3, dy: 0)
                    // A run ends where the font does, which is no end of the code.
                    if let last = fills.last, case .code = last.shade, last.rect.minY == chip.minY,
                        last.rect.maxX >= chip.minX
                    {
                        fills[fills.count - 1].rect = last.rect.union(chip)
                    } else {
                        fills.append((chip, .code))
                    }
                }
                if attributes[ChatType.strike] != nil {
                    fills.append(
                        (
                            CGRect(
                                x: rect.minX, y: baseline - font.xHeight / 2, width: rect.width,
                                height: 1), .strike(tone)
                        ))
                }
                if let url = attributes[ChatType.link] as? URL {
                    links.append((rect, url, attributes[ChatType.words] as? String ?? ""))
                }
            }
            lines.append(Line(line: line, runs: plain ? [] : runs, origin: origin))
            width = max(
                width,
                x + CTLineGetTypographicBounds(line, nil, nil, nil)
                    - CTLineGetTrailingWhitespaceWidth(line))
        }
    }
}

/// One row of the list: a piece of text, or a view SwiftUI draws.
nonisolated struct ChatItem: Sendable {
    struct ID: Hashable, Sendable {
        let row: String
        var block: UInt32 = 0
        var part = 0
    }

    /// The card a piece of code, a diff or a table stands on, which may be several pieces.
    struct Card: Sendable {
        var title: String?
        var first: Bool
        var last: Bool
        /// The widest of its pieces, which all scroll sideways as one.
        var wide: CGFloat
        /// What its Copy button takes.
        var copies: String?
        /// How tall its title is.
        var head: CGFloat
    }

    enum Body: Sendable {
        case text(Piece)
        case card(Piece, Card)
        case line(ChatLine)
    }

    /// Which kind of cell draws it.
    var kind: String {
        switch body {
        case .text: "text"
        case .card: "card"
        case .line: "line"
        }
    }

    /// It stands for what is before the conversation's first row.
    var isEarlier: Bool {
        switch body {
        case .line(.earlier), .line(.notLoaded): true
        default: false
        }
    }

    let id: ID
    /// The space above it.
    var gap: CGFloat
    /// Unknown before it is on the main thread for what SwiftUI draws.
    let height: CGFloat
    let body: Body

    init(_ id: ID, gap: CGFloat, _ line: ChatLine) {
        (self.id, self.gap, height, body) = (id, gap, 0, .line(line))
    }

    init(_ id: ID, gap: CGFloat, _ piece: Piece) {
        (self.id, self.gap, height, body) = (id, gap, piece.size.height, .text(piece))
    }

    init(_ id: ID, gap: CGFloat, _ piece: Piece, _ card: Card) {
        let head = card.first ? (card.title == nil ? ChatStyle.padding : card.head) : 0
        (self.id, self.gap, body) = (id, gap, .card(piece, card))
        height = head + piece.size.height + (card.last ? ChatStyle.padding : 0)
    }
}

/// Text of blocks as it was last laid out, which the next version of it begins from.
nonisolated struct LaidText: Sendable {
    fileprivate(set) var blocks: [ChatBlock] = []
    fileprivate var pieces: [[Piece]] = []
    fileprivate(set) var items: [ChatItem] = []
}

/// Lays text out for a style. What stays as it was keeps its very pieces, so the list can
/// tell by looking at them.
nonisolated struct ChatType: Sendable {
    static let tone = NSAttributedString.Key("condr.tone")
    static let code = NSAttributedString.Key("condr.code")
    static let strike = NSAttributedString.Key("condr.strike")
    static let link = NSAttributedString.Key("condr.link")
    /// What a link says, all of it.
    static let words = NSAttributedString.Key("condr.words")
    /// The most lines in a piece.
    static let most = 16
    /// Code that scrolls sideways still wraps here, since a piece is one image in memory.
    static let widest: CGFloat = 1200
    static let indent: CGFloat = 24

    let style: ChatStyle

    // MARK: Fonts

    private struct Face {
        let size: CGFloat
        let bold: Bool
        let mono: Bool
        let pitch: CGFloat
        func font(bold: Bool = false, italic: Bool = false, mono: Bool = false) -> UIFont {
            let weight: UIFont.Weight = bold || self.bold ? .semibold : .regular
            let font: UIFont =
                self.mono || mono
                ? .monospacedSystemFont(ofSize: self.mono ? size : size * 0.88, weight: weight)
                : .systemFont(ofSize: size, weight: weight)
            guard italic,
                let slanted = font.fontDescriptor.withSymbolicTraits(
                    font.fontDescriptor.symbolicTraits.union(.traitItalic))
            else { return font }
            return UIFont(descriptor: slanted, size: 0)
        }
    }

    private func face(
        _ size: CGFloat, _ text: UIFont.TextStyle, bold: Bool = false, mono: Bool = false,
        spread: CGFloat = 1.4
    ) -> Face {
        let scaled = style.scaled(size, text)
        return Face(size: scaled, bold: bold, mono: mono, pitch: (scaled * spread).rounded(.up))
    }

    private var body: Face { face(17, .body) }
    private var small: Face { face(15, .subheadline) }
    private var mono: Face { face(13, .footnote, mono: true, spread: 1.45) }

    private func heading(_ level: UInt8) -> Face {
        switch level {
        case 1: face(22, .title2, bold: true, spread: 1.3)
        case 2: face(20, .title3, bold: true, spread: 1.3)
        default: face(17, .body, bold: true)
        }
    }

    // MARK: Text

    /// `text` in `face`, with what it is drawn by beside the font.
    private func attributed(_ text: RichText, _ face: Face, tone: Piece.Tone = .text)
        -> NSAttributedString
    {
        let string = NSMutableAttributedString(
            string: text.text,
            attributes: [
                .font: face.font(), Self.tone: tone.rawValue,
                NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
            ])
        guard !text.spans.isEmpty else { return string }
        let end = string.length
        let bounds = Set(text.spans.flatMap { [min(Int($0.start), end), min(Int($0.end), end)] })
            .sorted()
        for (from, to) in zip(bounds, bounds.dropFirst()) {
            let spans = text.spans.filter { $0.start <= from && $0.end >= to }
            let styles = spans.map(\.style)
            guard !styles.isEmpty else { continue }
            let range = NSRange(location: from, length: to - from)
            let mono = styles.contains(.code)
            string.addAttribute(
                .font,
                value: face.font(
                    bold: styles.contains(.bold), italic: styles.contains(.italic), mono: mono),
                range: range)
            if mono {
                string.addAttribute(Self.code, value: true, range: range)
                // Room for the chip behind it.
                string.addAttribute(.kern, value: CGFloat(4), range: lastCharacter(string, to))
                if from > 0 {
                    string.addAttribute(
                        .kern, value: CGFloat(4), range: lastCharacter(string, from))
                }
            }
            if styles.contains(.strikethrough) {
                string.addAttribute(Self.strike, value: true, range: range)
            }
            for span in spans {
                // A path on the Device is nothing this phone could open.
                guard case .link(let target) = span.style, let url = webLink(target) else {
                    continue
                }
                let all = NSRange(
                    location: Int(span.start), length: min(Int(span.end), end) - Int(span.start))
                string.addAttributes(
                    [
                        Self.link: url, Self.tone: Piece.Tone.link.rawValue,
                        Self.words: string.attributedSubstring(from: all).string,
                    ], range: range)
            }
        }
        return string
    }

    private func lastCharacter(_ string: NSAttributedString, _ end: Int) -> NSRange {
        (string.string as NSString).rangeOfComposedCharacterSequence(at: end - 1)
    }

    private func plain(_ text: String, _ face: Face, tone: Piece.Tone = .text) -> NSAttributedString
    {
        attributed(RichText(text: text, spans: []), face, tone: tone)
    }

    private func line(_ string: NSAttributedString) -> CTLine {
        CTLineCreateWithAttributedString(string)
    }

    /// The lines of `string` as pieces, those at the front of `old` kept while they say the
    /// same: text grows at its end, but a style may close later. What came after the first
    /// that differs is laid out again, off its own first character.
    private func pieces(
        _ string: NSAttributedString, _ face: Face, x: CGFloat, wide: CGFloat, old: [Piece],
        heading: Bool = false, mark: String? = nil,
        dress: (inout Piece.Draft, Bool) -> Void = { _, _ in }
    ) -> [Piece] {
        var pieces: [Piece] = []
        var start = 0
        for piece in old.dropLast() {
            let length = piece.source.length
            guard start + length <= string.length,
                string.attributedSubstring(from: NSRange(location: start, length: length))
                    .isEqual(to: piece.source)
            else { break }
            pieces.append(piece)
            start += length
        }
        let rest =
            start == 0
            ? string
            : string.attributedSubstring(
                from: NSRange(location: start, length: string.length - start))
        if pieces.count == old.count - 1, let last = old.last, last.source.isEqual(to: rest) {
            return old
        }
        if rest.length == 0, !pieces.isEmpty { return pieces }
        let setter = CTTypesetterCreateWithAttributedString(rest)
        let font = face.font()
        var at = 0
        repeat {
            var draft = Piece.Draft()
            let from = at
            var count = 0
            while at < rest.length, count < Self.most {
                let taken = max(1, CTTypesetterSuggestLineBreak(setter, at, max(40, wide)))
                draft.put(
                    CTTypesetterCreateLine(setter, CFRange(location: at, length: taken)), x: x,
                    top: draft.y, pitch: face.pitch, font: font)
                draft.y += face.pitch
                at += taken
                count += 1
            }
            if count == 0 { draft.y = face.pitch }
            dress(&draft, pieces.isEmpty)
            let source = rest.attributedSubstring(
                from: NSRange(location: from, length: at - from))
            pieces.append(
                Piece(
                    draft, source: source,
                    spoken: pieces.isEmpty ? mark.map { "\($0) \(source.string)" } : nil,
                    heading: heading))
        } while at < rest.length
        return pieces
    }

    // MARK: Blocks

    /// `blocks` as rows of the row `row`, beginning from what they were. `keep` says how many
    /// at the front are surely the same.
    func lay(_ blocks: [ChatBlock], keep: Int = 0, row: String, was: LaidText = LaidText())
        -> LaidText
    {
        var laid = was
        let kept = min(keep, was.blocks.count)
        laid.blocks = blocks
        laid.pieces.removeSubrange(kept...)
        for index in kept..<blocks.count {
            let old = index < was.blocks.count && was.blocks[index].id == blocks[index].id
            laid.pieces.append(
                old && was.blocks[index] == blocks[index]
                    ? was.pieces[index]
                    : pieces(of: blocks[index], old: old ? was.pieces[index] : []))
        }
        laid.items = zip(blocks.indices, laid.pieces).flatMap { index, pieces in
            items(
                blocks[index], pieces, row: row,
                gap: index == 0 ? 0 : gap(blocks[index - 1], blocks[index]))
        }
        return laid
    }

    private func gap(_ above: ChatBlock, _ block: ChatBlock) -> CGFloat {
        if case .heading(let level, _) = block.content { return level < 3 ? 24 : 18 }
        if case .heading = above.content { return 8 }
        // One list's items stand closer than paragraphs do.
        return above.insets.contains(.list) && block.insets.contains(.list) ? 6 : 12
    }

    private func items(_ block: ChatBlock, _ pieces: [Piece], row: String, gap: CGFloat)
        -> [ChatItem]
    {
        let ids = pieces.indices.map { ChatItem.ID(row: row, block: block.id, part: $0) }
        switch block.content {
        case .code(let language, let text):
            return cards(pieces, ids, gap: gap, title: language, copies: text)
        case .table:
            return cards(pieces, ids, gap: gap, title: nil, copies: nil)
        default:
            return zip(pieces, ids).enumerated().map {
                ChatItem($1.1, gap: $0 == 0 ? gap : 0, $1.0)
            }
        }
    }

    private func cards(
        _ pieces: [Piece], _ ids: [ChatItem.ID], gap: CGFloat, title: String?, copies: String?
    ) -> [ChatItem] {
        let wide = pieces.reduce(0) { max($0, $1.size.width) }
        let head = max(38, (style.scaled(13, .footnote) * 1.3 + 21).rounded(.up))
        return zip(pieces, ids).enumerated().map { index, item in
            ChatItem(
                item.1, gap: index == 0 ? gap : 0, item.0,
                ChatItem.Card(
                    title: title, first: index == 0, last: index == pieces.count - 1, wide: wide,
                    copies: index == 0 ? copies : nil, head: head))
        }
    }

    private func pieces(of block: ChatBlock, old: [Piece]) -> [Piece] {
        let left = CGFloat(block.insets.count) * Self.indent
        let quoted = block.insets.contains(.quote)
        let dress = { (draft: inout Piece.Draft, first: Bool) in
            for (depth, inset) in block.insets.enumerated() where inset == .quote {
                draft.fills.append(
                    (
                        CGRect(
                            x: CGFloat(depth) * Self.indent + 2, y: 0, width: 3, height: draft.y),
                        .quote
                    ))
            }
            if first, let marker = block.marker { mark(marker, before: left, in: &draft) }
        }
        switch block.content {
        case .paragraph(let text):
            return pieces(
                attributed(text, body, tone: quoted ? .secondary : .text), body, x: left,
                wide: style.column - left, old: old, mark: block.marker?.spoken, dress: dress)
        case .heading(let level, let text):
            let face = heading(level)
            return pieces(
                attributed(text, face), face, x: left, wide: style.column - left, old: old,
                heading: true, mark: block.marker?.spoken, dress: dress)
        case .code(_, let text):
            return code(text, old: old)
        case .table(let columns, let header, let rows):
            return table(columns, header, rows, old: old)
        case .rule:
            guard old.isEmpty else { return old }
            var draft = Piece.Draft()
            draft.fills = [
                (CGRect(x: left, y: 6, width: style.column - left, height: 1), .line)
            ]
            draft.y = 13
            return [Piece(draft, source: NSAttributedString())]
        }
    }

    private func mark(_ marker: ChatListMarker, before left: CGFloat, in draft: inout Piece.Draft) {
        let text: String
        switch marker {
        case .bullet: text = "•"
        case .number(let number): text = "\(number)."
        case .task(let done):
            let side = body.size
            draft.boxes.append(
                (
                    CGRect(
                        x: left - side - 6, y: (body.pitch - side) / 2, width: side, height: side),
                    done ? "checkmark.square.fill" : "square"
                ))
            return
        }
        let mark = line(plain(text, body))
        let wide = CTLineGetTypographicBounds(mark, nil, nil, nil)
        draft.put(mark, x: left - wide - 7, top: 0, pitch: body.pitch, font: body.font())
    }

    // MARK: Code, tables and diffs

    private func code(_ text: String, wrap: Bool = false, old: [Piece]) -> [Piece] {
        // Its last line break would be an empty line.
        let text = text.hasSuffix("\n") ? String(text.dropLast()) : text
        return pieces(
            plain(text.replacing("\t", with: "    "), mono), mono, x: 0,
            wide: wrap ? style.column - ChatStyle.padding * 2 : Self.widest, old: old)
    }

    /// Code, a command or what it wrote, as a card of its own.
    func code(
        _ text: String, wrap: Bool, title: String? = nil, copies: Bool = false, row: String,
        gap: CGFloat, was: [ChatItem] = []
    ) -> [ChatItem] {
        let old = was.compactMap { item in
            if case .card(let piece, _) = item.body { piece } else { nil }
        }
        let pieces = code(text, wrap: wrap, old: old)
        return cards(
            pieces, pieces.indices.map { ChatItem.ID(row: row, part: $0) }, gap: gap, title: title,
            copies: copies ? text : nil)
    }

    /// One line of its own, such as why the rest is missing.
    func note(_ text: String, row: String, gap: CGFloat) -> [ChatItem] {
        pieces(plain(text, small, tone: .secondary), small, x: 0, wide: style.column, old: [])
            .enumerated().map {
                ChatItem(ChatItem.ID(row: row, part: $0), gap: $0 == 0 ? gap : 0, $1)
            }
    }

    /// Text as it was written, without Markdown.
    func text(_ text: String, row: String, gap: CGFloat) -> [ChatItem] {
        pieces(plain(text, body), body, x: 0, wide: style.column, old: []).enumerated().map {
            ChatItem(ChatItem.ID(row: row, part: $0), gap: $0 == 0 ? gap : 0, $1)
        }
    }

    /// Each row a piece, its columns as wide as their widest cell up to a limit, past which a
    /// cell wraps.
    private func table(
        _ columns: [ChatColumn], _ header: [RichText], _ rows: [[RichText]], old: [Piece]
    ) -> [Piece] {
        let head = face(15, .subheadline, bold: true)
        let most = min(240, style.column * 0.7)
        let cells =
            [header.map { attributed($0, head) }] + rows.map { $0.map { attributed($0, small) } }
        var widths = [CGFloat](repeating: 0, count: columns.count)
        for row in cells {
            for (column, cell) in row.enumerated() where column < widths.count {
                widths[column] = max(
                    widths[column],
                    min(most, CTLineGetTypographicBounds(line(cell), nil, nil, nil).rounded(.up)))
            }
        }
        let space: CGFloat = 16
        return cells.enumerated().map { index, row in
            let last = index == cells.count - 1
            let source = NSMutableAttributedString(string: "\(widths)\(last)")
            for cell in row {
                source.append(NSAttributedString(string: "\n"))
                source.append(cell)
            }
            // The first row of a table is its header, the only one with nothing above it.
            if index < old.count, old[index].source.isEqual(to: source) { return old[index] }
            var draft = Piece.Draft()
            var x: CGFloat = 0
            var bottom: CGFloat = 0
            for (column, cell) in row.enumerated() where column < widths.count {
                let setter = CTTypesetterCreateWithAttributedString(cell)
                var (at, y) = (0, CGFloat(index == 0 ? 0 : 7))
                while at < cell.length {
                    let taken = max(
                        1, CTTypesetterSuggestLineBreak(setter, at, widths[column] + 0.5))
                    let line = CTTypesetterCreateLine(setter, CFRange(location: at, length: taken))
                    let wide =
                        CTLineGetTypographicBounds(line, nil, nil, nil)
                        - CTLineGetTrailingWhitespaceWidth(line)
                    let shift: CGFloat =
                        switch columns[column] {
                        case .leading: 0
                        case .center: (widths[column] - wide) / 2
                        case .trailing: widths[column] - wide
                        }
                    draft.put(line, x: x + shift, top: y, pitch: small.pitch, font: small.font())
                    y += small.pitch
                    at += taken
                }
                bottom = max(bottom, y)
                x += widths[column] + space
            }
            draft.y = max(bottom, small.pitch) + (last ? 0 : 7)
            if index > 0 {
                draft.fills.append((CGRect(x: 0, y: 0, width: 4000, height: 0.5), .line))
            }
            draft.width = x - space
            return Piece(draft, source: source, spoken: row.map(\.string).joined(separator: ", "))
        }
    }

    /// A change to a file, its lines on the colour of what became of them.
    func diff(_ diff: ChatDiff, wrap: Bool, titled: Bool, row: String, gap: CGFloat) -> [ChatItem] {
        let gutter = mono.size
        let wide = wrap ? style.column - ChatStyle.padding * 2 - gutter : Self.widest
        let font = mono.font()
        var pieces: [Piece] = []
        var draft = Piece.Draft()
        var spoken: [String] = []
        let close = {
            pieces.append(
                Piece(draft, source: NSAttributedString(), spoken: spoken.joined(separator: "\n")))
            draft = Piece.Draft()
            spoken = []
        }
        for changed in diff.lines {
            let top = draft.y
            let (sign, shade): (String, Piece.Shade?) =
                switch changed.kind {
                case .context: ("", nil)
                case .added: ("+", .added)
                case .removed: ("−", .removed)
                case .gap: ("⋯", nil)
                }
            let text = plain(changed.text.replacing("\t", with: "    "), mono)
            if !sign.isEmpty {
                let tone: Piece.Tone =
                    switch changed.kind {
                    case .added: .added
                    case .removed: .removed
                    default: .secondary
                    }
                draft.put(
                    line(plain(sign, mono, tone: tone)), x: 0, top: top, pitch: mono.pitch,
                    font: font)
            }
            let setter = CTTypesetterCreateWithAttributedString(text)
            var at = 0
            repeat {
                let taken = max(1, CTTypesetterSuggestLineBreak(setter, at, max(40, wide)))
                if at < text.length {
                    draft.put(
                        CTTypesetterCreateLine(setter, CFRange(location: at, length: taken)),
                        x: gutter, top: draft.y, pitch: mono.pitch, font: font)
                }
                draft.y += mono.pitch
                at += taken
            } while at < text.length
            if let shade {
                draft.fills.append(
                    (
                        CGRect(
                            x: -ChatStyle.padding, y: top, width: 4000, height: draft.y - top),
                        shade
                    ))
            }
            spoken.append(sign + changed.text)
            if draft.lines.count >= Self.most { close() }
        }
        if draft.y > 0 { close() }
        if pieces.isEmpty { pieces = [Piece(Piece.Draft(), source: NSAttributedString())] }
        return cards(
            pieces, pieces.indices.map { ChatItem.ID(row: row, part: $0) }, gap: gap,
            title: titled ? diff.file.path : nil, copies: nil)
    }
}

nonisolated extension ChatListMarker {
    /// What stands before the item, for who hears it.
    fileprivate var spoken: String {
        switch self {
        case .bullet: "•"
        case .number(let number): "\(number)."
        case .task(let done): (done ? localized("Done") : localized("Pending")) + ","
        }
    }
}

/// A link's address when it is one of the web's, which the phone can open, or names a Member
/// of a group chat.
nonisolated func webLink(_ target: String) -> URL? {
    guard let url = URL(string: target), let scheme = url.scheme?.lowercased(),
        ["http", "https", "mailto", memberScheme].contains(scheme)
    else { return nil }
    return url
}
