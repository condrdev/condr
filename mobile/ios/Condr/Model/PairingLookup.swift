import CondrKit
import Foundation

/// Condr Cloud's `GET /api/pairing/<slot>` (ADR 0098): the Device id showing a pairing code
/// with that slot. Unsigned, so Condr Cloud does not learn which phone pairs with which.
nonisolated enum PairingLookup {
    typealias Send = @Sendable (URLRequest) async throws -> (Data, URLResponse)

    static func device(
        slot: String, cloud: String = cloudUrl(),
        send: Send = { try await URLSession.shared.data(for: $0) }
    ) async throws -> String {
        guard let base = URL(string: cloud) else { preconditionFailure("Bad Condr Cloud URL") }
        var request = URLRequest(url: base.appending(path: "api/pairing/\(slot)"))
        request.timeoutInterval = 15
        request.setValue("1", forHTTPHeaderField: "API-Version")
        let reply: Reply
        do {
            let (data, _) = try await send(request)
            reply = try JSONDecoder().decode(Reply.self, from: data)
        } catch {
            throw MobileError.Connection(
                message: "Condr Cloud could not be reached: \(error.localizedDescription)")
        }
        switch (reply.code, reply.device) {
        case ("200", let device?): return device
        case ("404", _): throw MobileError.CodeUnknown(message: "no device holds this slot")
        case ("429", _):
            throw MobileError.Connection(
                message: "Too many codes were looked up from this network; try again in a minute.")
        default: throw MobileError.Connection(message: "Condr Cloud answered \(reply.code).")
        }
    }

    /// Condr Cloud answers HTTP 200 with the outcome in `code`, and the Device id with it.
    struct Reply: Decodable {
        let code: String
        let device: String?
    }
}
