import UIKit

enum Orientation {
    @MainActor static var lock: UIInterfaceOrientationMask = .portrait
    @MainActor static func set(_ mask: UIInterfaceOrientationMask) {
        lock = mask == .landscapeRight ? .landscape : .portrait
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { return }
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
        scene.windows.first?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
    }
}
