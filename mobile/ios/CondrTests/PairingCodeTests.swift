import CondrKit
import Foundation
import Synchronization
import Testing

@testable import Condr

/// A pairing code (ADR 0098): Condr Cloud's lookup, and the code redeemed for its link.
@MainActor
struct PairingCodeTests {
    /// Condr Cloud answering one body to every request, and the requests it got.
    nonisolated final class Lookups: Sendable {
        let body: String
        let requests = Mutex<[URLRequest]>([])

        init(_ body: String) {
            self.body = body
        }

        func send(_ request: URLRequest) async throws -> (Data, URLResponse) {
            requests.withLock { $0.append(request) }
            guard let url = request.url,
                let response = HTTPURLResponse(
                    url: url, statusCode: 200, httpVersion: nil, headerFields: nil)
            else { throw URLError(.badURL) }
            return (Data(body.utf8), response)
        }
    }

    @Test func aSlotNamesTheDeviceShowingItWithoutSigning() async throws {
        let cloud = Lookups(#"{"code":"200","device":"desk-id"}"#)
        let device = try await PairingLookup.device(
            slot: "K7QF", cloud: "https://cloud.test", send: cloud.send)
        #expect(device == "desk-id")
        let request = try #require(cloud.requests.withLock { $0.first })
        #expect(request.httpMethod == "GET")
        #expect(request.url?.absoluteString == "https://cloud.test/api/pairing/K7QF")
        #expect(request.value(forHTTPHeaderField: "API-Version") == "1")
        #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
    }

    @Test func aSlotNobodyHoldsIsAnUnknownCode() async {
        let cloud = Lookups(#"{"code":"404"}"#)
        await #expect {
            try await PairingLookup.device(
                slot: "K7QF", cloud: "https://cloud.test", send: cloud.send)
        } throws: { error in
            guard case .CodeUnknown = error as? MobileError else { return false }
            return EnterCode.failure(error, direct: false)
                == (false, "No device is showing this code.")
        }
    }

    @Test func aCodeWithoutAnAddressIsRedeemedAtTheDeviceCondrCloudNames() async throws {
        let client = FakeClient()
        let slots = Mutex<[String]>([])
        let session = Session(
            client: client, fingerprint: "fp",
            saved: SavedDeviceStore(defaults: Fixture.defaults()),
            alerts: Alerts(), router: Router(),
            findDevice: { slot in
                slots.withLock { $0.append(slot) }
                return "desk-id"
            })
        let link = try await session.redeem(code: "k7qf-2m9x", address: nil)
        #expect(link == "p2p://desk.secret")
        #expect(slots.withLock { $0 } == ["K7QF"], "the slot is the code's first four")
        let redeemed = try #require(client.state.withLock { $0.redeemed.first })
        #expect(redeemed.device == "desk-id" && redeemed.address == nil)

        // With an address Condr Cloud takes no part.
        _ = try await session.redeem(code: "K7QF2M9X", address: "desk.lan")
        #expect(slots.withLock { $0.count } == 1)
        let direct = try #require(client.state.withLock { $0.redeemed.last })
        #expect(direct.address == "desk.lan" && direct.device == nil)
    }

    @Test func eachRefusalIsWordedUnderItsField() {
        let unreachable = MobileError.Connection(message: "connection refused")
        #expect(EnterCode.failure(unreachable, direct: true) == (true, "connection refused"))
        #expect(EnterCode.failure(unreachable, direct: false) == (false, "connection refused"))
        #expect(
            EnterCode.failure(MobileError.CodeRetired(message: ""), direct: true)
                == (false, "This code was entered wrong too many times; show a new one."))
        #expect(
            EnterCode.failure(MobileError.CodeOutdated(message: ""), direct: false)
                == (false, "That device's Condr is too old for pairing codes; paste its link."))
    }

    @Test func theCellsTakeACodeInCapitalsAndHandALinkOn() {
        #expect(EnterCode.typed("k7qf-2m9x") == .code("K7QF2M9X"))
        #expect(EnterCode.typed(" K7QF 2M9X ") == .code("K7QF2M9X"))
        #expect(EnterCode.typed("K7QF2M9XAB") == .code("K7QF2M9X"), "eight cells, no more")
        #expect(EnterCode.typed("ｋ7é") == .code("7"), "only the code's own letters and digits")
        #expect(EnterCode.typed("K7OF-2M9X") == .code("K7F2M9X"), "never 0, 1, I or O")
        #expect(EnterCode.typed(" p2p://key.secret\n") == .link("p2p://key.secret"))
    }
}
