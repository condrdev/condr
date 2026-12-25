import CondrKit
import SwiftUI

/// The folder a form chose, which opens the browser to choose another.
struct FolderRow: View {
    let title: LocalizedStringKey
    let address: String
    @Binding var folder: String

    var body: some View {
        NavigationLink {
            FolderBrowser(address: address, folder: $folder)
        } label: {
            LabeledContent(title) {
                (folder.isEmpty ? Text("Choose") : Text(folder))
                    .lineLimit(1)
                    .truncationMode(.head)
            }
        }
        .accessibilityIdentifier("folder")
    }
}

/// The computer's folders, one level at a time (ADR 0002). The path can be typed too: a
/// Windows drive has no folder above it to reach another from.
struct FolderBrowser: View {
    let address: String
    @Binding var folder: String
    @Environment(Session.self) private var session
    @Environment(\.dismiss) private var dismiss
    @State private var path = ""
    @State private var listing: FolderListing?
    @State private var problem: String?
    @State private var opening: Task<Void, Never>?

    var body: some View {
        List {
            Section {
                TextField("Path", text: $path)
                    .font(.callout.monospaced())
                    .typedVerbatim()
                    .submitLabel(.go)
                    .onSubmit { open(path) }
                    .accessibilityIdentifier("path")
            } footer: {
                if let problem { Text(problem).foregroundStyle(.red) }
            }
            let places = session.places(address)
            if !places.isEmpty {
                ScrollView(.horizontal) {
                    HStack {
                        ForEach(places, id: \.path) { place in
                            Button(place.name, systemImage: "folder") { open(place.path) }
                                .accessibilityValue(place.path)
                        }
                    }
                }
                .buttonStyle(.bordered)
                .scrollIndicators(.hidden)
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
            }
            if let listing {
                Section {
                    if let parent = listing.parent {
                        row(
                            Text("folder.up", comment: "Opens the folder above"),
                            "arrow.turn.left.up", parent)
                    }
                    ForEach(listing.folders, id: \.path) { row(Text($0.name), "folder", $0.path) }
                } footer: {
                    if listing.truncated {
                        Text("Only the first \(listing.folders.count) are listed.")
                    }
                }
            }
        }
        .overlay { if listing == nil, problem == nil { ProgressView() } }
        .navigationTitle("Choose Folder")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Choose") { choose() }
                    .disabled(path.isEmpty)
            }
        }
        .onAppear { if listing == nil { open(folder) } }
        .onDisappear { opening?.cancel() }
    }

    private func row(_ name: Text, _ image: String, _ path: String) -> some View {
        Button {
            open(path)
        } label: {
            Label {
                name
            } icon: {
                Image(systemName: image)
            }
            .lineLimit(1)
        }
        .foregroundStyle(.primary)
    }

    /// A typed path is looked at first, so what is chosen is a folder that is there.
    private func choose() {
        guard path != listing?.path else {
            folder = path
            return dismiss()
        }
        open(path) { opened in
            folder = opened
            dismiss()
        }
    }

    private func open(_ path: String, then: ((String) -> Void)? = nil) {
        opening?.cancel()
        opening = Task {
            do {
                let opened = try await session.browse(address, path: path)
                guard !Task.isCancelled else { return }
                problem = nil
                listing = opened
                self.path = opened.path
                then?(opened.path)
            } catch {
                if !Task.isCancelled { problem = error.words }
            }
        }
    }
}
