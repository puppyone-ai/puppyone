import SwiftUI

/// A returning tab may lay out a loading indicator before its rows arrive. Restore the
/// offset once the content is tall enough. Never reposition after the user starts scrolling.
private struct ReadingPosition: ViewModifier {
    let offset: CGPoint?
    let save: (CGPoint) -> Void
    @State private var position = ScrollPosition()
    @State private var restored = false

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height - $0.containerSize.height } action: { _, room in
                guard !restored, let offset, room > 0 else { return }
                restored = true
                position.scrollTo(point: offset)
            }
            .onScrollPhaseChange { previous, phase, context in
                if phase == .interacting { restored = true }
                // Mounting also reports idle, before asynchronous content has a scroll range.
                if previous != .idle, phase == .idle { save(context.geometry.readingPoint) }
            }
    }
}

extension ScrollGeometry {
    /// ScrollPosition counts from the start of the content, below the navigation bar.
    var readingPoint: CGPoint {
        CGPoint(x: max(0, contentOffset.x + contentInsets.leading),
                y: max(0, contentOffset.y + contentInsets.top))
    }
}

extension View {
    func rememberingScroll(_ offset: CGPoint?, save: @escaping (CGPoint) -> Void) -> some View {
        modifier(ReadingPosition(offset: offset, save: save))
    }

    func rememberingScroll(for route: Route, in files: WorkspaceFiles, navigator: Navigator) -> some View {
        rememberingScroll(files.readingOffsets[route]) { point in
            if navigator.path.last == route { files.readingOffsets[route] = point }
        }
    }
}
