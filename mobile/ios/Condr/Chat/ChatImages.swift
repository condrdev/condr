import CondrKit
import SwiftUI

/// Images of a message or of steps, each of which opens: one line of them, or `all`.
struct Pictures: View {
    /// How large they are, the widest of a line having room beside one another on the narrowest
    /// phone.
    enum Size {
        case step, message
        /// On a step's own page.
        case large

        var height: CGFloat { self == .large ? 200 : 80 }
        var widest: CGFloat {
            switch self {
            case .step: 110
            case .message: 94
            case .large: 343
            }
        }
        var most: Int { self == .large ? 1 : 3 }
    }

    let images: [ChatImage]
    let room: ChatRoom
    let size: Size
    var all = true
    /// Shows all of them, or one line again.
    var spread: () -> Void = {}

    private enum Tile: Hashable {
        /// `more` is how many are not shown.
        case image(Int, more: Int)
        case less
    }

    private var lines: [[Tile]] {
        let shown = all ? images.count : min(images.count, size.most)
        var tiles = (0..<shown).map { index in
            Tile.image(index, more: index == shown - 1 ? images.count - shown : 0)
        }
        if all, size != .large, images.count > size.most { tiles.append(.less) }
        return stride(from: 0, to: tiles.count, by: size.most).map {
            Array(tiles[$0..<min($0 + size.most, tiles.count)])
        }
    }

    var body: some View {
        VStack(alignment: size == .message ? .trailing : .leading, spacing: 6) {
            ForEach(lines, id: \.self) { line in
                HStack(spacing: 6) {
                    ForEach(line, id: \.self) { tile in
                        switch tile {
                        case .image(let index, let more): picture(index, more)
                        case .less: less
                        }
                    }
                }
            }
        }
    }

    private func picture(_ index: Int, _ more: Int) -> some View {
        Picture(
            image: images[index], room: room, height: size.height, widest: size.widest, more: more
        ) {
            if more > 0 {
                spread()
            } else {
                ImageViewer.open(images, at: index, room: room)
            }
        }
    }

    private var less: some View {
        Button(action: spread) {
            RoundedRectangle(cornerRadius: Picture.corner, style: .continuous)
                .fill(Color.bubble)
                .frame(width: 44, height: size.height)
                .overlay { Image(systemName: "chevron.up").foregroundStyle(.secondary) }
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Show Less")
        .accessibilityIdentifier("fewerImages")
    }
}

/// One of them, its place kept while it comes: as wide as its shape asks for, up to `widest`.
struct Picture: View {
    static let corner: CGFloat = 14
    let image: ChatImage
    let room: ChatRoom
    let height: CGFloat
    let widest: CGFloat
    /// How many more there are than are shown, which it says and a tap asks for.
    var more = 0
    var tap: (() -> Void)?
    /// Let go of with the row it is in.
    @State private var fetched: UIImage?
    @State private var failed = false

    var body: some View {
        let shown = fetched ?? room.known(image)
        Group {
            if let tap, more > 0 || !failed {
                Button(action: tap) { tile(shown) }.buttonStyle(.plain)
            } else {
                tile(shown)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            more > 0 ? localized("And \(more) more") : image.name ?? localized("Image")
        )
        .accessibilityAddTraits(tap != nil && (more > 0 || !failed) ? .isButton : [])
        .accessibilityIdentifier(more > 0 ? "moreImages" : "image")
        // Again once the phone has caught up: it may have been offline.
        .task(id: room.updating) {
            guard fetched == nil else { return }
            failed = false
            fetched = await room.image(image)
            failed = fetched == nil && !Task.isCancelled
        }
    }

    private func tile(_ shown: UIImage?) -> some View {
        RoundedRectangle(cornerRadius: Self.corner, style: .continuous)
            .fill(Color.bubble)
            .frame(width: width(shown?.size), height: height)
            .overlay {
                if let shown {
                    Image(uiImage: shown).resizable().scaledToFill()
                } else if !failed {
                    ProgressView()
                } else if more == 0 {
                    Image(systemName: "photo.badge.exclamationmark").foregroundStyle(.secondary)
                }
            }
            .overlay {
                if more > 0 {
                    Color.black.opacity(0.55)
                    Text(verbatim: "+\(more)").font(.title3.weight(.semibold))
                        .foregroundStyle(.white)
                }
            }
            .clipShape(.rect(cornerRadius: Self.corner, style: .continuous))
            .contentShape(.rect)
    }

    private func width(_ size: CGSize?) -> CGFloat {
        guard let size, size.height > 0 else { return min(height, widest) }
        return min(widest, max(44, height * size.width / size.height))
    }
}

// MARK: - Large

/// An image over the whole screen, as it came: two fingers or a double tap bring it nearer, and
/// a swipe leads to those beside it.
struct ImageViewer: View {
    let images: [ChatImage]
    let room: ChatRoom
    let close: () -> Void
    @State private var at: Int
    /// Those that came, by their place.
    @State private var files: [Int: URL] = [:]

    private init(_ images: [ChatImage], at index: Int, room: ChatRoom, close: @escaping () -> Void)
    {
        self.images = images
        self.room = room
        self.close = close
        _at = State(initialValue: index)
    }

    /// Opens over whatever is on screen, a sheet too. The row it was opened from may go
    /// meanwhile.
    static func open(_ images: [ChatImage], at index: Int, room: ChatRoom) {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        var top = scenes.first?.keyWindow?.rootViewController
        while let over = top?.presentedViewController { top = over }
        let viewer = UIHostingController(rootView: AnyView(EmptyView()))
        viewer.rootView = AnyView(
            ImageViewer(images, at: index, room: room) { [weak viewer] in
                viewer?.dismiss(animated: true)
            }
            .inAppLanguage())
        viewer.modalPresentationStyle = .fullScreen
        // It is black in the light appearance too.
        viewer.overrideUserInterfaceStyle = .dark
        // It comes with the way back that Photos has: a pull downwards.
        viewer.preferredTransition = .zoom(sourceViewProvider: { _ in nil })
        top?.present(viewer, animated: true)
    }

    var body: some View {
        NavigationStack {
            TabView(selection: $at) {
                ForEach(images.indices, id: \.self) { index in
                    LargeImage(
                        image: images[index], room: room, onShow: index == at, file: $files[index]
                    )
                    .ignoresSafeArea()
                    .tag(index)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            .ignoresSafeArea()
            .background(.black)
            .navigationTitle(images[at].name ?? localized("Image"))
            .navigationSubtitle(
                Text(verbatim: images.count > 1 ? "\(at + 1) / \(images.count)" : "")
            )
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Close", systemImage: "xmark", action: close)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if let file = files[at] { ShareLink(item: file) }
                }
            }
        }
        .accessibilityAction(.escape, close)
        .onDisappear {
            for file in files.values {
                try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
            }
        }
    }
}

private struct LargeImage: View {
    let image: ChatImage
    let room: ChatRoom
    let onShow: Bool
    @Binding var file: URL?
    @State private var picture: UIImage?
    @State private var problem: String?

    var body: some View {
        ZStack {
            if let picture {
                Zoomed(picture: picture, whole: !onShow)
                    .accessibilityElement()
                    .accessibilityLabel(image.name ?? localized("Image"))
                    .accessibilityAddTraits(.isImage)
                    .accessibilityIdentifier("largeImage")
            } else if let problem {
                Text("The image could not be opened: \(problem)")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(32)
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Again once the phone has caught up: it may have been offline.
        .task(id: room.updating) {
            guard picture == nil else { return }
            do {
                let came = try await room.file(of: image)
                file = came
                picture = await Self.read(came)
                problem = picture == nil ? image.name ?? localized("Image") : nil
            } catch {
                problem = error.words
            }
        }
    }

    /// In full, up to what a screen can still be brought near to.
    @concurrent
    private static func read(_ file: URL) async -> UIImage? {
        let whole = UIImage(contentsOfFile: file.path)
        return whole?.preparingThumbnail(of: fitting(whole?.size ?? .zero, within: 4096))
    }
}

/// `whole` again once it is out of sight.
private struct Zoomed: UIViewRepresentable {
    let picture: UIImage
    let whole: Bool

    func makeUIView(context: Context) -> ZoomView { ZoomView(picture) }

    func updateUIView(_ view: ZoomView, context: Context) {
        if whole { view.zoomScale = 1 }
    }
}

private final class ZoomView: UIScrollView, UIScrollViewDelegate {
    private let shown: UIImageView
    private var laid = CGSize.zero

    init(_ picture: UIImage) {
        shown = UIImageView(image: picture)
        super.init(frame: .zero)
        shown.contentMode = .scaleAspectFit
        addSubview(shown)
        delegate = self
        maximumZoomScale = 8
        contentInsetAdjustmentBehavior = .never
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        let twice = UITapGestureRecognizer(target: self, action: #selector(tappedTwice))
        twice.numberOfTapsRequired = 2
        addGestureRecognizer(twice)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard laid != bounds.size else { return }
        laid = bounds.size
        zoomScale = 1
        shown.frame = CGRect(origin: .zero, size: laid)
        contentSize = laid
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { shown }

    @objc private func tappedTwice(_ tap: UITapGestureRecognizer) {
        guard zoomScale == 1 else { return setZoomScale(1, animated: true) }
        let (at, near) = (
            tap.location(in: shown), CGSize(width: laid.width / 3, height: laid.height / 3)
        )
        let origin = CGPoint(x: at.x - near.width / 2, y: at.y - near.height / 2)
        zoom(to: CGRect(origin: origin, size: near), animated: true)
    }
}
