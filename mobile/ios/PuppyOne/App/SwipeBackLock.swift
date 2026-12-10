import SwiftUI
import UIKit

extension View {
    /// The page is left only through its own buttons. No gesture that starts on it closes it: neither the
    /// stack's swipe-back (from the edge, and since iOS 26 anywhere in the content) nor, for a page that
    /// zoomed open, the zoom's own edge swipe, pull-down and pinch. So a sideways swipe that overshoots never
    /// drops the user on the page below. Pages pushed above it swipe back as usual.
    func noSwipeBack() -> some View { background(SwipeBackLock().frame(width: 0, height: 0)) }
}

private struct SwipeBackLock: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> LockController { LockController() }
    func updateUIViewController(_ controller: LockController, context: Context) {}

    /// The stack's swipe-backs belong to the whole stack, so they are switched off while this page is on top
    /// and back on when another page goes over it. The zoom's gestures belong to this page alone: they are
    /// switched off too, but that does not last (iOS 26.2 turns them back on when a page above returns,
    /// after every appearance callback), so the page also refuses them: a `DismissBlocker` on its view makes
    /// them fail whenever a touch is on it.
    final class LockController: UIViewController {
        private let blocker = DismissBlocker()

        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            attachBlocker()
            setGestures(enabled: false)
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            // A finished push or pop turns the stack's swipe-back on again after viewWillAppear, and the zoom
            // adds its gestures during the push.
            attachBlocker()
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
                for g in cur.gestureRecognizers ?? [] where DismissBlocker.isZoomDismiss(g) { g.isEnabled = enabled }
                v = cur.superview
            }
        }

        /// Onto the view of the page the stack holds (this controller sits somewhere inside it).
        private func attachBlocker() {
            guard let stack = navigationController else { return }
            var page: UIViewController = self
            while let parent = page.parent, parent !== stack { page = parent }
            guard page.parent === stack, let pageView = page.viewIfLoaded, blocker.view !== pageView else { return }
            blocker.view?.removeGestureRecognizer(blocker)
            pageView.addGestureRecognizer(blocker)
        }
    }
}

/// Holds every touch on the page from the moment it lands until the last finger lifts, and the zoom's
/// dismiss gestures must wait for it to fail, so they fail instead. It prevents nothing else and cancels no
/// touches: the pager, buttons and lists see every touch as before.
private final class DismissBlocker: UIGestureRecognizer {
    /// UIKit names the gestures a zoom transition adds to the page it opened:
    /// `…ZoomInteractiveDismissLeadingEdgePan`, `…SwipeDown` and `…Pinch`. Only these: a requirement on the
    /// stack's own swipe-back would outlive the touch on iOS 26.2 and hold it on the pages above.
    /// (The UI test `ComputerPageNavigationUITests` fails if a new iOS renames them.)
    private static let zoomDismissPrefix = "com.apple.UIKit.ZoomInteractiveDismiss"
    static func isZoomDismiss(_ g: UIGestureRecognizer) -> Bool { g.name?.hasPrefix(zoomDismissPrefix) == true }
    private var down = 0

    init() {
        super.init(target: nil, action: nil)
        name = "ai.puppyone.noSwipeBack"
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        down += touches.count
        state = state == .possible ? .began : .changed
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .changed
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        down -= touches.count
        state = down > 0 ? .changed : .ended
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        down -= touches.count
        state = down > 0 ? .changed : .cancelled
    }

    override func reset() {
        super.reset()
        down = 0
    }

    override func shouldBeRequiredToFail(by other: UIGestureRecognizer) -> Bool { Self.isZoomDismiss(other) }

    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }
    override func shouldRequireFailure(of other: UIGestureRecognizer) -> Bool { false }
}
