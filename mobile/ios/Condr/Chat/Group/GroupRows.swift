import CondrKit
import SwiftUI

/// A group chat's rows that SwiftUI draws (ADR 0120); the text a Member said is the list's own.
struct GroupLineView: View {
    let id: String
    let line: GroupLine
    let room: GroupRoom
    /// Opens a Member's page; all of them for none.
    let member: (UInt64?) -> Void
    /// Opens the whole of a long message.
    let all: () -> Void

    var body: some View {
        switch line {
        case .mine(let sender, let parts, let reply, let undelivered, let allImages):
            VStack(alignment: .trailing, spacing: 6) {
                MessageRow(
                    id: id, parts: parts, sender: sender, reply: reply?.title,
                    allImages: allImages, room: room, all: all)
                if !undelivered.isEmpty { Undelivered(names: undelivered) }
            }
            .environment(\.openURL, OpenURLAction { follow($0) ? .handled : .systemAction })
        case .head(let by, let at, let reply): head(by, at, reply?.title)
        case .changed(let changed, let pane):
            Button {
                member(pane)
            } label: {
                FilesHead(
                    count: Int(changed.files), added: changed.added, deleted: changed.deleted,
                    leads: true)
            }
            .buttonStyle(.plain)
            .background(Color.card, in: .rect(cornerRadius: 16, style: .continuous))
            .accessibilityIdentifier("memberFiles")
        case .undelivered(let names): Undelivered(names: names)
        case .failed(let detail, let retries):
            Notice(
                title: localized("This turn failed"), detail: detail, tint: .red,
                action: retries ? "Retry" : nil
            ) { room.act { [id] in try $0.retry(row: UInt64(id) ?? 0) } }
        case .event(let what):
            Text(verbatim: what.line ?? "")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .lineLimit(3)
                .frame(maxWidth: .infinity)
                .accessibilityIdentifier("groupEvent")
        case .awaited(let member): awaited(member)
        case .others(let members): others(members)
        }
    }

    /// As high as the head of what was said, which takes its place.
    private func awaited(_ one: GroupMember) -> some View {
        Button {
            member(one.pane)
        } label: {
            HStack(spacing: 7) {
                AgentMark(kind: one.kind).frame(width: 16, height: 16)
                Text(verbatim: one.name).font(.subheadline.weight(.semibold)).layoutPriority(1)
                StatusGlyph(status: one.status, size: 6).accessibilityHidden(true)
                Text(verbatim: one.doing ?? "")
                    .font(.caption)
                    .foregroundStyle(
                        one.status.needsYou
                            ? AnyShapeStyle(one.status.tint) : AnyShapeStyle(.secondary))
            }
            .lineLimit(1)
            .reaches(8)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("awaited")
    }

    private func others(_ members: [GroupMember]) -> some View {
        Button {
            member(nil)
        } label: {
            HStack(spacing: 7) {
                Faces(kinds: members.map(\.kind), side: 18)
                StatusGlyph(status: .working, size: 6)
                Text(verbatim: atWork(members.map(\.name)) ?? "")
                Image(systemName: "chevron.right").imageScale(.small).accessibilityHidden(true)
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .reaches(8)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("atWork")
    }

    private func follow(_ url: URL) -> Bool {
        room.follow(url, member)
    }

    private func head(_ by: GroupSpeaker, _ at: UInt64, _ reply: String?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
            Button {
                if let pane = by.member { member(pane) }
            } label: {
                HStack(spacing: 7) {
                    Group {
                        if by.kind == nil {
                            Image(systemName: "sparkles").foregroundStyle(.secondary)
                        } else {
                            AgentMark(kind: by.kind)
                        }
                    }
                    .frame(width: 16, height: 16)
                    Text(verbatim: by.title).font(.subheadline.weight(.semibold))
                }
                .reaches(8)
            }
            .buttonStyle(.plain)
            .disabled(by.member == nil)
            .accessibilityIdentifier("speaker")
            Group {
                if let pane = by.pane { Text(verbatim: "Pane \(pane)") }
                if let reply { Text("Reply to \(reply)") }
                Text(verbatim: moment(at))
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        .lineLimit(1)
    }
}

extension GroupRoom {
    /// Goes to the Member a link names, by its name; false where it leads elsewhere.
    func follow(_ url: URL, _ member: (UInt64?) -> Void) -> Bool {
        guard url.scheme == memberScheme else { return false }
        let name =
            url.absoluteString.dropFirst(memberScheme.count + 1).removingPercentEncoding ?? ""
        if name.isEmpty {
            member(nil)
        } else if let named = members.first(where: {
            $0.name.caseInsensitiveCompare(name) == .orderedSame
        }) {
            member(named.pane)
        } else if everyone.contains(where: { $0.caseInsensitiveCompare(name) == .orderedSame }) {
            member(nil)
        }
        return true
    }
}

/// Those a message does not reach any more.
private struct Undelivered: View {
    let names: [String]

    var body: some View {
        Label("Not delivered to \(list(names))", systemImage: "exclamationmark.triangle")
            .font(.caption)
            .foregroundStyle(.orange)
    }
}
