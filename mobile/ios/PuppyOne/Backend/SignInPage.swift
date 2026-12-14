import SafariServices
import SwiftUI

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
