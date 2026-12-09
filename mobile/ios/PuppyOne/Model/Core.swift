import Foundation
import SafariServices
import SwiftUI

/// The shared Rust core (`mobile/bridge`, po-mobile): the same account, computers and Agent sessions as the
/// desktop app, through the same backend. The views only draw what it hands the store.
enum Core {
    /// The endpoints desktop ships (`desktop-cloud.json`, copied in by `mobile/tools/build_bridge_ios.sh`).
    static func start(_ events: MobileEvents) -> Mobile? {
        guard let url = Bundle.main.url(forResource: "desktop-cloud", withExtension: "json"),
              let config = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return try? Mobile(cloudConfig: config, dataDir: nil, proxy: nil, events: events)
    }
}

/// Hands the core's changes to the store on the main actor.
final class CoreEvents: MobileEvents, @unchecked Sendable {
    @MainActor weak var store: Store?
    func changed(change: Change) {
        Task { @MainActor in self.store?.apply(change) }
    }
}

extension Computer {
    init(_ v: ComputerInfo) {
        self.init(id: v.id, name: v.name, shape: v.shape, color: v.color, kind: v.kind == .cloud ? "cloud" : "local",
                  status: .online, size: nil, region: nil, hw: nil, seen: nil, folders: [])
        space = v.spaceName
        updated = v.updatedMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }
}

extension Chat {
    init(_ v: SessionInfo) {
        let updated = Chat.parseDate(v.updatedAt)
        self.init(id: v.id, c: v.computerId, f: nil, a: AgentKind(agentId: v.agentId).rawValue, model: nil,
                  t: v.title, tm: updated.map(Chat.compactTime) ?? "", st: .done, turns: [])
        self.updated = updated
        owner = v.ownerName
        shared = v.shared
    }

    private static let iso: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()
    private static let isoPlain = ISO8601DateFormatter()
    static func parseDate(_ s: String) -> Date? { iso.date(from: s) ?? isoPlain.date(from: s) }

    /// As the desktop sidebar says it: "Now", "5m ago", "4h ago", "Yesterday", "3d ago", then a date.
    static func compactTime(_ date: Date) -> String {
        let secs = max(0, Date.now.timeIntervalSince(date))
        if secs < 60 { return String(localized: "Now") }
        if secs < 604_800 {
            if Calendar.current.isDateInYesterday(date) { return String(localized: "Yesterday") }
            let f = RelativeDateTimeFormatter()
            f.unitsStyle = .abbreviated
            return f.localizedString(for: date, relativeTo: .now)
        }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}

extension AgentKind {
    /// The Agent a session runs (`cloud_pi` sessions run the built-in PuppyOne Agent).
    init(agentId: String) {
        let id = agentId.lowercased()
        if id.contains("claude") { self = .claude }
        else if id.contains("codex") { self = .codex }
        else if id.contains("copilot") { self = .copilot }
        else { self = .puppy }
    }
}

/// The sign-in page, in the app (Safari's own view: the core answers the page's loopback callback).
struct SignInPage: UIViewControllerRepresentable {
    var url: URL
    var onClose: () -> Void

    func makeUIViewController(context: Context) -> SFSafariViewController {
        let vc = SFSafariViewController(url: url)
        vc.dismissButtonStyle = .cancel
        vc.delegate = context.coordinator
        return vc
    }
    func updateUIViewController(_ vc: SFSafariViewController, context: Context) {}
    func makeCoordinator() -> Coordinator { Coordinator(onClose) }

    final class Coordinator: NSObject, SFSafariViewControllerDelegate {
        let onClose: () -> Void
        init(_ onClose: @escaping () -> Void) { self.onClose = onClose }
        func safariViewControllerDidFinish(_ controller: SFSafariViewController) { onClose() }
    }
}

extension URL: @retroactive Identifiable { public var id: String { absoluteString } }
