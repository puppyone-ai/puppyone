import UIKit

/// Centralizes `UIApplication.shared` access inside `App/`.
@MainActor
enum HostApp {
    static var keyWindow: UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first { $0.isKeyWindow }
    }

    static var isActive: Bool {
        UIApplication.shared.applicationState == .active
    }

    static func open(_ url: URL) {
        UIApplication.shared.open(url)
    }
}
