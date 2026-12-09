import Foundation
import UIKit

/// Receives Personal BYO CLI updates, device codes, and browser URLs from core's
/// `PersonalAgents` state machine (`mobile/bridge/src/agents.rs`).
final class CoreAgentsListener: AgentsEvents, @unchecked Sendable {
    private weak var store: Store?
    private let openUrls: Bool

    init(store: Store, openUrls: Bool = true) {
        self.store = store
        self.openUrls = openUrls
    }

    func changed(computerId: String) {
        Task { @MainActor [weak store] in store?.refreshAgents(computerId) }
    }

    func copyCode(computerId: String, code: String) {
        Task { @MainActor [weak store] in
            UIPasteboard.general.string = code
            store?.copiedDeviceCode = code
            store?.refreshAgents(computerId)
        }
    }

    func openUrl(url: String) {
        guard openUrls else { return }
        Task { @MainActor in
            if let target = URL(string: url) {
                UIApplication.shared.open(target)
            }
        }
    }
}

#if DEBUG
enum ByoDemoLaunch {
    static let computerId = "demo-studio"

    /// Parses `-PuppyOneByoDemo <menu|waking|device-code>` (or `=...`) from launch args.
    static var mode: String? {
        let args = ProcessInfo.processInfo.arguments
        if let idx = args.firstIndex(of: "-PuppyOneByoDemo"), idx + 1 < args.count {
            let value = args[idx + 1].trimmingCharacters(in: .whitespacesAndNewlines)
            if !value.isEmpty && !value.hasPrefix("-") { return value }
        }
        for arg in args where arg.hasPrefix("-PuppyOneByoDemo=") {
            let value = String(arg.dropFirst("-PuppyOneByoDemo=".count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if !value.isEmpty { return value }
        }
        return nil
    }
}
#endif

extension Store {
    /// Snapshot of a cloud computer's Personal BYO CLIs, models, and status row.
    func agentsInfo(for cid: String) -> ComputerAgentsInfo? {
        if let cached = computerAgents[cid] { return cached }
        guard let personalAgents else { return nil }
        let name = computer(cid)?.name ?? "Cloud Computer"
        return personalAgents.computerInfo(computerId: cid, computerName: name)
    }

    func refreshAgents(_ cid: String) {
        guard let personalAgents else { return }
        let name = computer(cid)?.name ?? "Cloud Computer"
        computerAgents[cid] = personalAgents.computerInfo(computerId: cid, computerName: name)
    }

    /// Reads whether the computer's Personal Agent VM is running (never wakes).
    func probeAgents(_ cid: String) {
        guard let personalAgents else { return }
        personalAgents.probeStatus(computerId: cid)
        refreshAgents(cid)
    }

    func selectPersonalAgent(_ cid: String, cliId: String?, model: String? = nil, effort: String? = nil) {
        guard let personalAgents else { return }
        personalAgents.selectAgent(computerId: cid, cliId: cliId, model: model, effort: effort)
        refreshAgents(cid)
    }

    func requestCliSignIn(_ cid: String, cliId: String) {
        guard let personalAgents else { return }
        personalAgents.requestSignIn(computerId: cid, cliId: cliId)
        refreshAgents(cid)
    }

    func reopenCliSignIn(_ cid: String) {
        guard let personalAgents else { return }
        personalAgents.reopenSignIn(computerId: cid)
        refreshAgents(cid)
    }

    func retryCli(_ cid: String, cliId: String) {
        guard let personalAgents else { return }
        personalAgents.retry(computerId: cid, cliId: cliId)
        refreshAgents(cid)
    }

    func cancelCliSignIn(_ cid: String) {
        guard let personalAgents else { return }
        personalAgents.cancelSignIn(computerId: cid)
        refreshAgents(cid)
    }

    func logoutCli(_ cid: String, cliId: String) {
        guard let personalAgents else { return }
        personalAgents.logout(computerId: cid, cliId: cliId)
        refreshAgents(cid)
    }
}
