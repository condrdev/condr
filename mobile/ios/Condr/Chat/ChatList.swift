import SwiftUI
import UIKit

/// Rows whose heights are known before they are shown (ADR 0115): pieces of text laid out in
/// the background, and the few rows SwiftUI draws, measured as they come.
struct ChatList: UIViewRepresentable {
    let items: [ChatItem]
    let style: ChatStyle
    /// What the bars above and below cover, and the phone's edge beside it.
    var insets = EdgeInsets()
    /// The row from which on everything is dimmed.
    var dimmed: String?
    /// Set to bring the list to its end and keep it there.
    var follow: Int?
    /// The end is in sight, so the list stays with it.
    var following: (Bool) -> Void = { _ in }
    /// The top comes near.
    var nearTop: () -> Void = {}
    /// How tall all the rows are together.
    var tall: (CGFloat) -> Void = { _ in }
    /// What can be done with the row pressed.
    var menu: (ChatItem) -> UIMenu? = { _ in nil }
    /// Goes where a link in the text leads.
    var open: (URL) -> Void = { UIApplication.shared.open($0) }
    var line: (ChatItem.ID, ChatLine) -> AnyView = { _, _ in AnyView(EmptyView()) }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UICollectionView { context.coordinator.view }

    func updateUIView(_ view: UICollectionView, context: Context) {
        context.coordinator.update(self, animated: context.transaction.animation != nil)
    }
}

extension ChatList {
    final class Coordinator: NSObject, UICollectionViewDataSource, UICollectionViewDelegate {
        let view: UICollectionView
        private let stack = ChatStack()
        private var list: ChatList
        private var items: [ChatItem] = []
        /// Only a hand on the list, or asking for its end, changes this.
        private(set) var following: Bool
        /// How tall SwiftUI's rows are, by what they show, at the present style.
        private var heights: [AnyHashable: CGFloat] = [:]
        private var measured: ChatStyle
        /// How far each block has been scrolled sideways.
        private var sideways: [ChatItem.ID: CGFloat] = [:]
        private var told: CGFloat = 0
        /// The offset before the list last moved.
        private var stood: CGFloat = 0

        init(_ list: ChatList) {
            self.list = list
            measured = list.style
            following = list.follow != nil
            view = UICollectionView(frame: .zero, collectionViewLayout: stack)
            super.init()
            view.backgroundColor = .clear
            view.alwaysBounceVertical = true
            view.keyboardDismissMode = .interactive
            view.contentInsetAdjustmentBehavior = .never
            view.selfSizingInvalidation = .disabled
            view.allowsSelection = false
            view.dataSource = self
            view.delegate = self
            view.register(TextCell.self, forCellWithReuseIdentifier: "text")
            view.register(CardCell.self, forCellWithReuseIdentifier: "card")
            view.register(LineCell.self, forCellWithReuseIdentifier: "line")
            let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
            tap.cancelsTouchesInView = false
            view.addGestureRecognizer(tap)
        }

        // MARK: What is shown

        func update(_ next: ChatList, animated: Bool) {
            let asked = next.follow != list.follow
            let moved = next.insets != list.insets
            list = next
            if measured != next.style {
                measured = next.style
                heights = [:]
            }
            if asked {
                // A list that still runs would run away from the end.
                view.stopScrollingAndZooming()
                setFollowing(true)
            }
            let held = following ? nil : anchor()
            stack.sides = (next.insets.leading, next.insets.trailing)
            stack.dimmed = next.dimmed.flatMap { row in
                next.items.firstIndex { $0.id.row == row }
            }
            show(next.items)
            let settle = { [self] in
                // The layout would tell it only after the offset is set, and then what stands
                // under the title does not fade there.
                view.contentSize = stack.collectionViewContentSize
                if moved || view.contentInset.top != next.insets.top {
                    let insets = UIEdgeInsets(
                        top: next.insets.top, left: 0, bottom: next.insets.bottom, right: 0)
                    view.contentInset = insets
                    view.verticalScrollIndicatorInsets = insets
                }
                if following {
                    if !view.isTracking { view.contentOffset.y = end }
                } else if let held {
                    hold(held)
                }
            }
            if animated, moved || asked, view.window != nil {
                UIView.animate(withDuration: 0.25, delay: 0, options: .beginFromCurrentState) {
                    settle()
                    self.view.layoutIfNeeded()
                }
            } else {
                settle()
            }
            watchTop()
        }

        /// The offset at which the last row stands on the bar below.
        private var end: CGFloat {
            max(
                -view.contentInset.top,
                stack.height + view.contentInset.bottom - view.bounds.height)
        }

        /// The first row of the conversation in sight and where it stands, to put it back there
        /// after rows came or went above it. What stands for an earlier page stays the first
        /// row, whatever comes below it.
        private func anchor() -> (id: ChatItem.ID, top: CGFloat)? {
            let top = view.contentOffset.y + view.contentInset.top
            guard let first = stack.first(below: top), first < items.count,
                let index = items[first...].firstIndex(where: { !$0.isEarlier })
            else { return nil }
            return (items[index].id, stack.top(index) - view.contentOffset.y)
        }

        private func hold(_ held: (id: ChatItem.ID, top: CGFloat)) {
            // Laid out for another width, a text may have fewer pieces.
            guard
                let index = items.firstIndex(where: { $0.id == held.id })
                    ?? items.lastIndex(where: {
                        $0.id.row == held.id.row && $0.id.block == held.id.block
                            && $0.id.part < held.id.part
                    })
                    ?? items.firstIndex(where: { $0.id.row == held.id.row })
            else { return }
            let offset = stack.top(index) - held.top
            if abs(offset - view.contentOffset.y) > 0.5 { view.contentOffset.y = offset }
        }

        private func show(_ next: [ChatItem]) {
            let was = items
            // One that is drawn another way now needs another cell.
            let same = { (one: ChatItem, other: ChatItem) in
                one.id == other.id && one.kind == other.kind
            }
            let front = zip(was, next).prefix(while: same).count
            let back = min(
                zip(was.reversed(), next.reversed()).prefix(while: same).count,
                min(was.count, next.count) - front)
            let rows = next.map { (gap: $0.gap, height: height(of: $0)) }
            UIView.performWithoutAnimation {
                // An update of the list costs more than all else here, so it is only for rows
                // that come or go.
                if was.count == next.count, front == next.count {
                    items = next
                    stack.set(rows)
                } else {
                    view.performBatchUpdates {
                        items = next
                        stack.set(rows)
                        view.deleteItems(at: paths(front..<was.count - back))
                        view.insertItems(at: paths(front..<next.count - back))
                    }
                }
            }
            for path in view.indexPathsForVisibleItems where path.item < next.count {
                guard let cell = view.cellForItem(at: path) else { continue }
                dress(cell, next[path.item])
            }
            if told != stack.height {
                told = stack.height
                // It is asked while SwiftUI draws, which may not change what it draws.
                Task { [list, told] in list.tall(told) }
            }
        }

        private func paths(_ range: Range<Int>) -> [IndexPath] {
            range.map { IndexPath(item: $0, section: 0) }
        }

        private func height(of item: ChatItem) -> CGFloat {
            guard case .line(let line) = item.body else { return item.height }
            let key = line.sizing
            if let height = heights[key] { return height }
            let sizer = configuration(item.id, line).makeContentView()
            let height = sizer.systemLayoutSizeFitting(
                CGSize(width: measured.width, height: 0), withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            ).height.rounded(.up)
            heights[key] = height
            return height
        }

        private func configuration(_ id: ChatItem.ID, _ line: ChatLine)
            -> UIHostingConfiguration<AnyView, EmptyView>
        {
            UIHostingConfiguration { list.line(id, line) }.margins(.all, 0)
        }

        // MARK: Cells

        func collectionView(_ view: UICollectionView, numberOfItemsInSection section: Int) -> Int {
            items.count
        }

        func collectionView(_ view: UICollectionView, cellForItemAt path: IndexPath)
            -> UICollectionViewCell
        {
            let item = items[path.item]
            let cell = view.dequeueReusableCell(withReuseIdentifier: item.kind, for: path)
            let drawn = (cell as? TextCell)?.drawn ?? (cell as? CardCell)?.drawn
            drawn?.open = { [weak self] in self?.list.open($0) }
            dress(cell, item)
            return cell
        }

        private func dress(_ cell: UICollectionViewCell, _ item: ChatItem) {
            switch (item.body, cell) {
            case (.text(let piece), let cell as TextCell):
                cell.drawn.piece = piece
            case (.card(let piece, let card), let cell as CardCell):
                var block = item.id
                block.part = 0
                cell.show(piece, card, offset: sideways[block] ?? 0) { [weak self] offset in
                    self?.slide(block, to: offset)
                }
            case (.line(let line), let cell as LineCell):
                guard cell.shown != line else { return }
                cell.shown = line
                cell.contentConfiguration = configuration(item.id, line)
            default: break
            }
        }

        /// The pieces of one block move sideways as one.
        private func slide(_ block: ChatItem.ID, to offset: CGFloat) {
            sideways[block] = offset
            for path in view.indexPathsForVisibleItems where path.item < items.count {
                var id = items[path.item].id
                id.part = 0
                if id == block { (view.cellForItem(at: path) as? CardCell)?.slide(to: offset) }
            }
        }

        // MARK: The hand

        @objc private func tapped(_ tap: UITapGestureRecognizer) {
            guard let path = view.indexPathForItem(at: tap.location(in: view)),
                let cell = view.cellForItem(at: path)
            else { return }
            let drawn = (cell as? TextCell)?.drawn ?? (cell as? CardCell)?.drawn
            if let url = drawn?.link(at: tap.location(in: drawn)) { list.open(url) }
        }

        func collectionView(
            _ view: UICollectionView, contextMenuConfigurationForItemsAt paths: [IndexPath],
            point: CGPoint
        ) -> UIContextMenuConfiguration? {
            guard let path = paths.first, path.item < items.count,
                let menu = list.menu(items[path.item])
            else { return nil }
            return UIContextMenuConfiguration(actionProvider: { _ in menu })
        }

        func scrollViewDidScroll(_ view: UIScrollView) {
            let now = view.contentOffset.y
            if view.isTracking || view.isDecelerating {
                if now > stood {
                    // The last of the way down is as good as all of it.
                    if now > end - 24 { setFollowing(true) }
                } else if now < end - 1 {
                    setFollowing(false)
                }
            }
            stood = now
            watchTop()
        }

        func scrollViewShouldScrollToTop(_ view: UIScrollView) -> Bool {
            if view.contentOffset.y > -view.contentInset.top { setFollowing(false) }
            return true
        }

        private func setFollowing(_ now: Bool) {
            guard now != following else { return }
            following = now
            list.following(now)
        }

        /// Says that the top is within two screens.
        private func watchTop() {
            if !items.isEmpty, view.bounds.height > 0,
                view.contentOffset.y + view.contentInset.top < view.bounds.height * 2
            {
                list.nearTop()
            }
        }
    }
}

/// Rows of known heights, one under the other.
final class ChatStack: UICollectionViewLayout {
    private var rows: [(top: CGFloat, height: CGFloat)] = []
    private(set) var height: CGFloat = 0
    /// What stays free beside the rows, from the next ones on.
    var sides: (left: CGFloat, right: CGFloat) = (0, 0)
    /// The first of the dimmed rows, from the next ones on.
    var dimmed: Int?

    func set(_ next: [(gap: CGFloat, height: CGFloat)]) {
        height = 0
        rows = next.map { gap, tall in
            defer { height += gap + tall }
            return (height + gap, tall)
        }
        invalidateLayout()
    }

    func top(_ index: Int) -> CGFloat { rows[index].top }

    /// The first row that reaches below `y`.
    func first(below y: CGFloat) -> Int? {
        var (low, high) = (0, rows.count)
        while low < high {
            let middle = (low + high) / 2
            if rows[middle].top + rows[middle].height <= y {
                low = middle + 1
            } else {
                high = middle
            }
        }
        return low < rows.count ? low : nil
    }

    override var collectionViewContentSize: CGSize {
        CGSize(width: collectionView?.bounds.width ?? 0, height: height)
    }

    override func shouldInvalidateLayout(forBoundsChange bounds: CGRect) -> Bool {
        bounds.width != collectionView?.bounds.width
    }

    override func layoutAttributesForItem(at path: IndexPath) -> UICollectionViewLayoutAttributes? {
        guard path.item < rows.count else { return nil }
        let attributes = UICollectionViewLayoutAttributes(forCellWith: path)
        attributes.frame = CGRect(
            x: sides.left, y: rows[path.item].top,
            width: collectionViewContentSize.width - sides.left - sides.right,
            height: rows[path.item].height)
        if let dimmed, path.item >= dimmed { attributes.alpha = 0.4 }
        return attributes
    }

    override func layoutAttributesForElements(in rect: CGRect)
        -> [UICollectionViewLayoutAttributes]?
    {
        guard var index = first(below: rect.minY) else { return [] }
        var found: [UICollectionViewLayoutAttributes] = []
        while index < rows.count, rows[index].top <= rect.maxY {
            if let attributes = layoutAttributesForItem(at: IndexPath(item: index, section: 0)) {
                found.append(attributes)
            }
            index += 1
        }
        return found
    }
}

// MARK: - Cells

/// Draws a piece's lines as they were laid out.
final class PieceView: UIView {
    var piece: Piece? {
        didSet {
            guard piece !== oldValue else { return }
            setNeedsDisplay()
            speak()
        }
    }
    /// Goes where a link leads, for who hears it.
    var open: (URL) -> Void = { _ in }
    /// Where the text begins.
    private let left: CGFloat

    init(left: CGFloat) {
        self.left = left
        super.init(frame: .zero)
        isOpaque = false
        contentMode = .redraw
        isAccessibilityElement = true
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: PieceView, _) in
            view.setNeedsDisplay()
        }
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    override func draw(_ rect: CGRect) {
        guard let piece, let context = UIGraphicsGetCurrentContext() else { return }
        context.translateBy(x: left, y: 0)
        for (rect, shade) in piece.fills {
            shade.color.setFill()
            if case .code = shade {
                UIBezierPath(roundedRect: rect, cornerRadius: 5).fill()
            } else if case .quote = shade {
                UIBezierPath(roundedRect: rect, cornerRadius: 1.5).fill()
            } else {
                context.fill(rect)
            }
        }
        for (rect, symbol) in piece.boxes {
            UIImage(systemName: symbol)?.withTintColor(.secondaryLabel).draw(in: rect)
        }
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        for line in piece.lines {
            context.textPosition = line.origin
            if line.runs.isEmpty {
                UIColor.label.setFill()
                CTLineDraw(line.line, context)
            } else {
                for (run, tone) in line.runs {
                    tone.color.setFill()
                    context.textPosition = line.origin
                    CTRunDraw(run, context, CFRange())
                }
            }
        }
    }

    /// The link under a finger, which is wider than a line is tall.
    func link(at point: CGPoint) -> URL? {
        let point = CGPoint(x: point.x - left, y: point.y)
        return piece?.links.first { $0.rect.insetBy(dx: -6, dy: -8).contains(point) }?.url
    }

    private func speak() {
        accessibilityLabel = piece?.spoken
        accessibilityTraits = piece?.heading == true ? .header : .staticText
        var seen = Set<URL>()
        let links = piece?.links.filter { seen.insert($0.url).inserted } ?? []
        accessibilityCustomActions = links.map { link in
            // By its words, unless another has the same.
            let alone = links.count { $0.words == link.words } == 1
            return UIAccessibilityCustomAction(
                name: localized("Open \(alone ? link.words : link.url.absoluteString)")
            ) { [weak self] _ in
                self?.open(link.url)
                return true
            }
        }
    }
}

extension Piece.Tone {
    fileprivate var color: UIColor {
        switch self {
        case .text: .label
        case .secondary: .secondaryLabel
        case .link: .link
        case .added: .systemGreen
        case .removed: .systemRed
        }
    }
}

extension Piece.Shade {
    fileprivate var color: UIColor {
        switch self {
        case .code: .tertiarySystemFill
        case .quote: .systemFill
        case .line: .separator
        case .added: .systemGreen.withAlphaComponent(0.14)
        case .removed: .systemRed.withAlphaComponent(0.14)
        case .strike(let tone): tone.color
        }
    }
}

final class TextCell: UICollectionViewCell {
    let drawn = PieceView(left: ChatStyle.margin)

    override init(frame: CGRect) {
        super.init(frame: frame)
        drawn.frame = contentView.bounds
        drawn.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        contentView.addSubview(drawn)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    // Its height is known; asking the cell would only cost.
    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes)
        -> UICollectionViewLayoutAttributes
    { attributes }
}

/// A piece on its part of a card, which scrolls sideways where it is wider.
final class CardCell: UICollectionViewCell, UIScrollViewDelegate {
    let drawn = PieceView(left: ChatStyle.padding)
    private let plate = UIView()
    private let scroll = UIScrollView()
    private let title = UILabel()
    private let copy = UIButton(type: .system)
    private var card = ChatItem.Card(title: nil, first: true, last: true, wide: 0, head: 0)
    private var moved: (CGFloat) -> Void = { _ in }

    override init(frame: CGRect) {
        super.init(frame: frame)
        plate.backgroundColor = .secondarySystemGroupedBackground
        plate.layer.cornerRadius = 14
        plate.layer.cornerCurve = .continuous
        plate.clipsToBounds = true
        contentView.addSubview(plate)
        title.font = .preferredFont(forTextStyle: .footnote)
        title.textColor = .secondaryLabel
        title.lineBreakMode = .byTruncatingMiddle
        title.adjustsFontForContentSizeCategory = true
        plate.addSubview(title)
        copy.setPreferredSymbolConfiguration(
            UIImage.SymbolConfiguration(textStyle: .footnote), forImageIn: .normal)
        copy.setImage(UIImage(systemName: "doc.on.doc"), for: .normal)
        copy.tintColor = .secondaryLabel
        copy.accessibilityLabel = localized("Copy")
        copy.addAction(
            UIAction { [weak self] _ in self?.copied() }, for: .primaryActionTriggered)
        plate.addSubview(copy)
        scroll.showsHorizontalScrollIndicator = false
        scroll.delegate = self
        scroll.addSubview(drawn)
        plate.addSubview(scroll)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func show(
        _ piece: Piece, _ card: ChatItem.Card, offset: CGFloat, moved: @escaping (CGFloat) -> Void
    ) {
        let same =
            drawn.piece === piece && self.card.first == card.first && self.card.last == card.last
            && self.card.wide == card.wide && self.card.title == card.title
            && self.card.head == card.head
        self.card = card
        self.moved = moved
        guard !same else { return }
        drawn.piece = piece
        title.text = card.title
        title.isHidden = !card.first || card.title == nil
        copy.isHidden = !card.first || card.copies == nil || card.title == nil
        setNeedsLayout()
        layoutIfNeeded()
        slide(to: offset)
    }

    func slide(to offset: CGFloat) {
        if scroll.contentOffset.x != offset { scroll.contentOffset.x = offset }
    }

    func scrollViewDidScroll(_ scroll: UIScrollView) {
        if scroll.isTracking || scroll.isDecelerating { moved(scroll.contentOffset.x) }
    }

    private func copied() {
        UIPasteboard.general.string = card.copies
        copy.setImage(UIImage(systemName: "checkmark"), for: .normal)
        Task { [copy] in
            try? await Task.sleep(for: .seconds(1.5))
            copy.setImage(UIImage(systemName: "doc.on.doc"), for: .normal)
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        plate.frame = contentView.bounds.insetBy(dx: ChatStyle.margin, dy: 0)
        plate.layer.maskedCorners = [
            card.first ? [.layerMinXMinYCorner, .layerMaxXMinYCorner] : [],
            card.last ? [.layerMinXMaxYCorner, .layerMaxXMaxYCorner] : [],
        ]
        let wide = plate.bounds.width
        let titled = card.first && card.title != nil
        let head = card.first ? (titled ? card.head : ChatStyle.padding) : 0
        title.frame = CGRect(x: ChatStyle.padding, y: 0, width: wide - 12 - 48, height: head)
        copy.frame = CGRect(x: wide - 44, y: 0, width: 44, height: card.head)
        let tall = drawn.piece?.size.height ?? 0
        scroll.frame = CGRect(x: 0, y: head, width: wide, height: tall)
        let inner = max(wide, card.wide + ChatStyle.padding * 2)
        scroll.contentSize = CGSize(width: inner, height: tall)
        scroll.isScrollEnabled = inner > wide
        drawn.frame = CGRect(x: 0, y: 0, width: inner, height: tall)
    }

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes)
        -> UICollectionViewLayoutAttributes
    { attributes }
}

/// A row SwiftUI draws.
final class LineCell: UICollectionViewCell {
    var shown: ChatLine?

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes)
        -> UICollectionViewLayoutAttributes
    { attributes }
}
