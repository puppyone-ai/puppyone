import XCTest
@testable import PuppyOne

final class ScreenPointerTests: XCTestCase {
    private let display = CGSize(width: 1600, height: 900)

    @MainActor
    func testRemoteInputCannotBeEnabledByPresentationStateAlone() {
        let feed = ScreenFeed(cid: "computer")
        feed.state = .live(width: 800, height: 600)
        feed.enableInput(remote: true)
        XCTAssertFalse(feed.canControl)
        XCTAssertFalse(feed.inputEnabled)
    }

    @MainActor
    func testRevocationEndsTheDragAndClearsUnsentKeyboardText() {
        let feed = ScreenFeed(cid: "computer")
        feed.enableInput(remote: false)
        feed.perform(.beginDrag)
        feed.keyboardDraft = "keep private"
        XCTAssertTrue(feed.inputEnabled)
        XCTAssertTrue(feed.pointer.dragging)
        feed.revoke()
        feed.enableInput(remote: false)
        XCTAssertFalse(feed.inputEnabled)
        XCTAssertFalse(feed.pointer.dragging)
        XCTAssertTrue(feed.keyboardDraft.isEmpty)
    }

    func testArrowTipMatchesTheClickPixelAtAllFourCorners() {
        let view = CGSize(width: 357, height: 200.8125)
        for dx: CGFloat in [-500, 500] {
            for dy: CGFloat in [-500, 500] {
                var pointer = ScreenPointer()
                pointer.apply(.move(CGSize(width: dx, height: dy), width: view.width, speed: 800),
                              display: display) { _, _, _ in }
                let arrow = pointer.arrow(in: view, display: display)
                guard let tip = arrow.first else { return XCTFail("Missing cursor") }
                XCTAssertTrue(arrow.allSatisfy { CGRect(origin: .zero, size: view).contains($0) })
                pointer.apply(.click, display: display) { x, y, _ in
                    XCTAssertEqual(x, dx < 0 ? 0 : 1599)
                    XCTAssertEqual(y, dy < 0 ? 0 : 899)
                    XCTAssertEqual(tip.x * display.width / view.width, CGFloat(x) + 0.5, accuracy: 0.0001)
                    XCTAssertEqual(tip.y * display.height / view.height, CGFloat(y) + 0.5, accuracy: 0.0001)
                }
            }
        }
    }

    func testResizingVideoKeepsArrowAnchoredToSameRemotePixel() {
        var pointer = ScreenPointer()
        pointer.apply(.move(CGSize(width: 13.4, height: -9.7), width: 330, speed: 80),
                      display: display) { _, _, _ in }
        let portrait = pointer.arrow(in: CGSize(width: 320, height: 180), display: display)
        let landscape = pointer.arrow(in: CGSize(width: 640, height: 360), display: display)
        guard let a = portrait.first, let b = landscape.first else { return XCTFail("Missing cursor") }
        XCTAssertEqual(a.x * 2, b.x)
        XCTAssertEqual(a.y * 2, b.y)
        XCTAssertTrue(pointer.arrow(in: .zero, display: display).isEmpty)
    }

    func testTapDoesNotUseTouchLocation() {
        var pointer = ScreenPointer()
        for start in [CGPoint(x: 2, y: 9), CGPoint(x: 340, y: 182)] {
            var stroke = ScreenStroke(at: start, time: 0)
            XCTAssertNil(stroke.move(to: CGPoint(x: start.x + 2, y: start.y + 1), time: 0.1, width: 350))
            var buttons = [UInt8]()
            pointer.apply(stroke.end()!, display: display) { x, y, mask in
                XCTAssertEqual(x, 800)
                XCTAssertEqual(y, 450)
                buttons.append(mask)
            }
            XCTAssertEqual(buttons, [0, 1, 0])
        }
    }

    func testLiftReanchorAndClampAtLastPixel() {
        var pointer = ScreenPointer()
        var stroke = ScreenStroke(at: CGPoint(x: 200, y: 70), time: 1)
        let move = stroke.move(to: CGPoint(x: 235, y: 70), time: 1.1, width: 350)!
        pointer.apply(move, display: display) { _, _, mask in XCTAssertEqual(mask, 0) }
        XCTAssertNil(stroke.end())
        let previous = pointer.position
        XCTAssertGreaterThan(previous.x, 0.5)
        XCTAssertEqual(previous.y, 0.5)
        var next = ScreenStroke(at: CGPoint(x: 8, y: 2), time: 2)
        pointer.apply(next.end()!, display: display) { x, y, _ in
            XCTAssertEqual(x, UInt16((previous.x * 1600).rounded()))
            XCTAssertEqual(y, 450)
        }
        XCTAssertEqual(pointer.position, previous)
        pointer.apply(.move(CGSize(width: 500, height: -500), width: 350, speed: 800), display: display) { x, y, _ in
            XCTAssertEqual(x, 1599)
            XCTAssertEqual(y, 0)
        }
    }

    func testDragAlwaysReleasesEvenOnCancellation() {
        var stroke = ScreenStroke(at: .zero, time: 0)
        var pointer = ScreenPointer()
        var buttons = [UInt8]()
        let sequence = [stroke.hold(), stroke.move(to: CGPoint(x: 10, y: 10), time: 1, width: 320),
                        stroke.end(cancelled: true), stroke.end()]
        for action in sequence.compactMap({ $0 }) {
            pointer.apply(action, display: display) { _, _, mask in buttons.append(mask) }
        }
        XCTAssertEqual(buttons, [1, 1, 0])
        XCTAssertFalse(pointer.dragging)
    }

    func testTwoFingerScrollNeverMovesOrClicks() {
        var stroke = ScreenStroke(at: .zero, time: 0)
        XCTAssertNil(stroke.secondFinger(at: CGPoint(x: 140, y: 40)))
        XCTAssertNil(stroke.hold())
        XCTAssertNil(stroke.move(to: CGPoint(x: 140, y: 49), time: 1, width: 340))
        XCTAssertEqual(stroke.move(to: CGPoint(x: 140, y: 65), time: 2, width: 340), .scroll(2))
        XCTAssertNil(stroke.end())
        XCTAssertNil(stroke.end())
        var pointer = ScreenPointer()
        var buttons = [UInt8]()
        for action in [ScreenPointer.Action.scroll(2), .scroll(-1), .rightClick] {
            pointer.apply(action, display: display) { _, _, mask in buttons.append(mask) }
        }
        XCTAssertEqual(buttons, [8, 0, 8, 0, 16, 0, 0, 4, 0])
        XCTAssertEqual(pointer.position, CGPoint(x: 0.5, y: 0.5))
    }

    func testSecondFingerDuringDragReleasesWithoutRightClick() {
        var stroke = ScreenStroke(at: .zero, time: 0)
        XCTAssertEqual(stroke.hold(), .beginDrag)
        XCTAssertEqual(stroke.secondFinger(at: .zero), .release)
        XCTAssertNil(stroke.end())
        var right = ScreenStroke(at: .zero, time: 0)
        XCTAssertNil(right.secondFinger(at: .zero))
        XCTAssertEqual(right.end(), .rightClick)
        XCTAssertNil(right.end())
    }
}
