import Observation

enum AppTab: Hashable {
    case agents, devices, settings
}

enum DeviceRoute: Hashable {
    case device(String)
    case pane(PaneRef)
}

enum SettingsRoute: Hashable {
    case phoneName
    case lostPhone
}

/// Where the app is: the tab and each tab's stack. Opening a Pane from a banner or the
/// score lands on the Agents tab, and forgetting a Device drops every route into it.
@Observable
@MainActor
final class Router {
    var tab: AppTab = .agents
    var agentsPath: [DeviceRoute] = []
    var devicesPath: [DeviceRoute] = []
    var settingsPath: [SettingsRoute] = []
    var pairingAnother = false

    /// The first screen is showing, which shows a change itself: a banner there is felt, not shown.
    var showsHome: Bool { tab == .agents && agentsPath.isEmpty }

    /// Opens a Pane from anywhere: a banner, the score.
    func open(_ ref: PaneRef) {
        tab = .agents
        agentsPath = [.pane(ref)]
    }

    /// Opens a Pane just made over the page it was made from.
    func push(_ ref: PaneRef) {
        if tab == .devices {
            devicesPath.append(.pane(ref))
        } else {
            agentsPath.append(.pane(ref))
        }
    }

    /// Opens a Pane from a notification, over its Device's Workspace list, where the app
    /// stays if the Pane is gone (ADR 0047).
    func openNotified(_ ref: PaneRef) {
        tab = .agents
        agentsPath = [.device(ref.address), .pane(ref)]
    }

    /// The stack on screen.
    private var path: [DeviceRoute] {
        switch tab {
        case .agents: agentsPath
        case .devices: devicesPath
        case .settings: []
        }
    }

    /// Its page is in the stack on screen, on top or under others.
    func holds(_ ref: PaneRef) -> Bool { path.contains(.pane(ref)) }

    /// Its page is the one on screen, or about to be.
    func shows(_ ref: PaneRef) -> Bool { path.last == .pane(ref) }

    /// The Pane whose page is over `ref`'s there.
    func over(_ ref: PaneRef) -> PaneRef? {
        guard let at = path.lastIndex(of: .pane(ref)), at + 1 < path.count,
            case .pane(let over) = path[at + 1]
        else { return nil }
        return over
    }

    /// The Pane is gone: its page leaves whichever stack shows it.
    func close(_ ref: PaneRef) {
        agentsPath.removeAll { $0 == .pane(ref) }
        devicesPath.removeAll { $0 == .pane(ref) }
    }

    func forget(_ address: String) {
        let stays = { (route: DeviceRoute) -> Bool in
            switch route {
            case .device(let routed): routed != address
            case .pane(let ref): ref.address != address
            }
        }
        agentsPath.removeAll { !stays($0) }
        devicesPath.removeAll { !stays($0) }
    }
}
