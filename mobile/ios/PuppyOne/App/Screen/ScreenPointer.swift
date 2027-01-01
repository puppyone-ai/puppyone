import Foundation

/// Keep sub-pixel movement between strokes. The controls, full screen and preview all share this
/// position, independent of the view size or video resolution. Only quantize at the wire boundary.
struct ScreenPointer {
    private(set) var position = CGPoint(x: 0.5, y: 0.5)
    private(set) var dragging = false

    enum Action: Equatable {
        case move(CGSize, width: CGFloat, speed: CGFloat)
        case click, rightClick, beginDrag, release
        case scroll(Int)
    }

    private func pixel(in display: CGSize) -> CGPoint {
        CGPoint(x: min(65535, display.width - 1, (position.x * display.width).rounded()),
                y: min(65535, display.height - 1, (position.y * display.height).rounded()))
    }

    /// The tip sits at the center of the exact pixel sent to the host. Only the tail flips at an edge.
    func arrow(in view: CGSize, display: CGSize) -> [CGPoint] {
        guard display.width >= 1, display.height >= 1, view.width > 0, view.height > 0 else { return [] }
        let target = pixel(in: display)
        let x = (target.x + 0.5) * view.width / display.width
        let y = (target.y + 0.5) * view.height / display.height
        let dx: CGFloat = x + 12 > view.width ? -1 : 1
        let dy: CGFloat = y + 17 > view.height ? -1 : 1
        func vertex(_ u: CGFloat, _ v: CGFloat) -> CGPoint {
            CGPoint(x: x + dx * u, y: y + dy * v)
        }
        return [vertex(0, 0), vertex(0, 13), vertex(3.4, 10), vertex(6.2, 15.6),
                vertex(8.8, 14.3), vertex(6, 8.8), vertex(10.8, 8.8)]
    }

    mutating func apply(_ action: Action, display: CGSize, send: (UInt16, UInt16, UInt8) -> Void) {
        guard display.width >= 1, display.height >= 1 else { return }
        if case let .move(delta, width, speed) = action {
            guard width > 0 else { return }
            // Slow strokes reach small targets. A quick swipe can cross the desktop in one go.
            let gain = 0.58 + min(1.6, max(0, speed) / 460)
            position.x = min(1, max(0, position.x + delta.width * gain / width))
            position.y = min(1, max(0, position.y + delta.height * gain / width * display.width / display.height))
        }
        let target = pixel(in: display)
        let x = UInt16(target.x)
        let y = UInt16(target.y)
        switch action {
        case .move:
            send(x, y, dragging ? 1 : 0)
        case .beginDrag:
            guard !dragging else { return }
            dragging = true
            send(x, y, 1)
        case .release:
            guard dragging else { return }
            dragging = false
            send(x, y, 0)
        case .click, .rightClick:
            guard !dragging else { return }
            send(x, y, 0)
            send(x, y, action == .click ? 1 : 4)
            send(x, y, 0)
        case .scroll(let lines):
            guard !dragging else { return }
            for _ in 0..<abs(lines) {
                send(x, y, lines > 0 ? 8 : 16)
                send(x, y, 0)
            }
        }
    }
}

/// One stroke owns its entire sequence, including the last finger lifting after a two-finger gesture.
struct ScreenStroke {
    private enum Phase { case pending, moving, dragging, twoFingers, scrolling, finished }
    private var phase = Phase.pending
    private var last: CGPoint
    private var time: TimeInterval
    private var remainder: CGFloat = 0

    init(at point: CGPoint, time: TimeInterval) {
        last = point
        self.time = time
    }

    mutating func hold() -> ScreenPointer.Action? {
        guard phase == .pending else { return nil }
        phase = .dragging
        return .beginDrag
    }

    mutating func secondFinger(at center: CGPoint) -> ScreenPointer.Action? {
        let release = phase == .dragging
        phase = phase == .pending ? .twoFingers : .scrolling
        last = center
        return release ? .release : nil
    }

    mutating func move(to point: CGPoint, time now: TimeInterval, width: CGFloat) -> ScreenPointer.Action? {
        let delta = CGSize(width: point.x - last.x, height: point.y - last.y)
        let distance = hypot(delta.width, delta.height)
        if phase == .pending || phase == .twoFingers {
            guard distance >= 4 else { return nil }
            phase = phase == .pending ? .moving : .scrolling
        }
        let elapsed = max(1.0 / 120, now - time)
        last = point
        time = now
        switch phase {
        case .moving, .dragging:
            return .move(delta, width: width, speed: distance / elapsed)
        case .scrolling:
            remainder += delta.height
            let lines = Int(remainder / 12)
            remainder -= CGFloat(lines) * 12
            return lines == 0 ? nil : .scroll(lines)
        default:
            return nil
        }
    }

    mutating func end(cancelled: Bool = false) -> ScreenPointer.Action? {
        defer { phase = .finished }
        if phase == .dragging { return .release }
        guard !cancelled else { return nil }
        if phase == .pending { return .click }
        return phase == .twoFingers ? .rightClick : nil
    }
}
