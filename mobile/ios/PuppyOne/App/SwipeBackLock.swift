import SwiftUI
import UIKit

extension View {
    /// The page is left only through its own buttons. While it is on top, none of the gestures that would
    /// close it run: the stack's swipe-back (from the edge, and since iOS 26 anywhere in the content) and, for
    /// a page that zoomed open, the zoom's own edge swipe, pull-down and pinch. So a sideways swipe that
    /// overshoots never drops the user on the page below. Pages pushed above it swipe back as usual.
    func noSwipeBack() -> some View { background(SwipeBackLock().frame(width: 0, height: 0)) }
}

private struct SwipeBackLock: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> LockController { LockController() }
    func updateUIViewController(_ controller: LockController, context: Context) {}

    final class LockController: UIViewController {
        /// UIKit names the gestures a zoom transition adds to the page it opened:
        /// `…ZoomInteractiveDismissLeadingEdgePan`, `…SwipeDown` and `…Pinch`.
        /// (The UI test `ComputerPageNavigationUITests` fails if a new iOS renames them.)
        private static let zoomDismissPrefix = "com.apple.UIKit.ZoomInteractiveDismiss"

        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            setGestures(enabled: false)
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            // A finished push or pop turns the stack's gestures back on after viewWillAppear, and the zoom
            // adds its gestures during the push.
            setGestures(enabled: false)
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            setGestures(enabled: true)
        }

        private func setGestures(enabled: Bool) {
            guard let stack = navigationController else { return }
            stack.interactivePopGestureRecognizer?.isEnabled = enabled
            stack.interactiveContentPopGestureRecognizer?.isEnabled = enabled
            var v = view.superview
            while let cur = v, cur !== stack.view {
                for g in cur.gestureRecognizers ?? [] where g.name?.hasPrefix(Self.zoomDismissPrefix) == true {
                    g.isEnabled = enabled
                }
                v = cur.superview
            }
        }
    }
}
