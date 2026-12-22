import SwiftUI
import UIKit

struct ScreenTrackpad: View {
    let feed: ScreenFeed
    let keyboard: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 20, style: .continuous).fill(PO.surface)
                RoundedRectangle(cornerRadius: 20, style: .continuous).strokeBorder(PO.edge)
                ViewThatFits(in: .vertical) {
                    VStack(spacing: 6) {
                        Text("Slide to move · Tap to click").font(PO.note)
                        Text("Scroll with two fingers · Hold to drag").font(PO.stamp)
                    }
                    Text("Slide to move · Tap to click").font(PO.stamp)
                    Color.clear
                }
                .foregroundStyle(PO.muted)
                .multilineTextAlignment(.center)
                .padding(12)
            }
            .frame(maxWidth: .infinity, minHeight: 60, maxHeight: .infinity)
            .overlay { ScreenTouchSurface(feed: feed) }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Trackpad")
            .accessibilityHint("Slide to move. Tap to click. Scroll with two fingers. Hold to drag.")
            .accessibilityAddTraits(.allowsDirectInteraction)
            .accessibilityIdentifier("screen-trackpad")
            HStack(spacing: 10) {
                Button("Left click") { feed.perform(.click) }
                    .accessibilityIdentifier("screen-left")
                Button("Right click") { feed.perform(.rightClick) }
                    .accessibilityIdentifier("screen-right")
                Button(action: keyboard) {
                    Image(systemName: "keyboard").font(.title3)
                }
                .accessibilityLabel("Keyboard")
                .accessibilityIdentifier("screen-keyboard")
            }
            .buttonStyle(QuietButtonStyle(height: 48, radius: 16, wide: true))
        }
    }
}

/// The picture and the pad use the same recognizer. No event is sent on finger-down.
struct ScreenTouchSurface: UIViewRepresentable {
    let feed: ScreenFeed

    func makeUIView(context: Context) -> TouchView {
        let view = TouchView()
        view.isMultipleTouchEnabled = true
        // Claim pans that start on the remote surface. Raw touches still drive the cursor.
        let pan = UIPanGestureRecognizer()
        pan.cancelsTouchesInView = false
        pan.delaysTouchesEnded = false
        pan.delegate = view
        view.addGestureRecognizer(pan)
        return view
    }

    func updateUIView(_ view: TouchView, context: Context) {
        if view.feed !== feed {
            view.cancel()
            view.feed = feed
        }
    }

    static func dismantleUIView(_ view: TouchView, coordinator: ()) {
        view.cancel()
    }

    final class TouchView: UIView, UIGestureRecognizerDelegate {
        weak var feed: ScreenFeed?
        private var fingers = Set<UITouch>()
        private var stroke: ScreenStroke?
        private var hold: Task<Void, Never>?

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            // Defer the iOS 26 content-wide back swipe, leaving the edge swipe alone.
            var responder: UIResponder? = self
            while let current = responder {
                if let nav = current as? UINavigationController {
                    return other === nav.interactiveContentPopGestureRecognizer
                }
                responder = current.next
            }
            return false
        }

        private func apply(_ action: ScreenPointer.Action?) {
            if let action { feed?.perform(action) }
        }

        private var centroid: CGPoint {
            let total = fingers.reduce(CGPoint.zero) { sum, touch in
                let p = touch.location(in: self)
                return CGPoint(x: sum.x + p.x, y: sum.y + p.y)
            }
            let count = CGFloat(max(1, fingers.count))
            return CGPoint(x: total.x / count, y: total.y / count)
        }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            if fingers.isEmpty, let first = touches.first {
                stroke = ScreenStroke(at: first.location(in: self), time: first.timestamp)
                hold = Task { [weak self] in
                    do { try await Task.sleep(for: .milliseconds(440)) } catch { return }
                    guard let self else { return }
                    apply(stroke?.hold())
                }
            }
            fingers.formUnion(touches)
            if fingers.count == 2 {
                hold?.cancel()
                apply(stroke?.secondFinger(at: centroid))
            } else if fingers.count > 2 {
                finish(cancelled: true)
            }
        }

        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            apply(stroke?.move(to: centroid, time: event?.timestamp ?? 0, width: bounds.width))
        }

        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            finish(cancelled: false)
            fingers.subtract(touches)
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window == nil { cancel() }
        }

        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            cancel()
        }

        private func finish(cancelled: Bool) {
            hold?.cancel()
            hold = nil
            apply(stroke?.end(cancelled: cancelled))
            stroke = nil
        }

        func cancel() {
            finish(cancelled: true)
            fingers.removeAll()
        }
    }
}
