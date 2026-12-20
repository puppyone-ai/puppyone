import SwiftUI

/// One dock outside the navigation stack. The top route determines its computer, even
/// when a search result or a notification opened a chat directly from Home.
struct ComputerDock: View {
    @Environment(AppStore.self) private var store
    var fullScreen: String?
    var dismiss: (() -> Void)?

    private var target: (String, ComputerTab)? {
        if let fullScreen { return (fullScreen, .screen) }
        guard let route = store.navigator.path.last else { return nil }
        if case .chat(let id) = route { return store.directory.chat(id).map { ($0.c, .chats) } }
        guard let cid = route.computerId else { return nil }
        return (cid, route.detailTab ?? store.navigator.computerTab[cid] ?? .chats)
    }

    var body: some View {
        if let (cid, selected) = target, let computer = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: computer)
            ComputerTabBar(tabs: tabs, selection: tabs.contains(selected) ? selected : .chats) { tab in
                dismiss?()
                store.navigator.selectTab(tab, on: cid) { store.directory.chat($0)?.c == cid }
            }
            .background { ComputerBarMaterial().ignoresSafeArea(edges: [.horizontal, .bottom]) }
        }
    }
}

private struct ComputerBarMaterial: View {
    @Environment(\.accessibilityReduceTransparency) private var opaque

    var body: some View {
        if opaque {
            PO.canvas
        } else {
            Rectangle().fill(.thinMaterial).overlay(PO.canvas.opacity(0.78))
                .allowsHitTesting(false)
        }
    }
}

extension View {
    func computerBarBackground() -> some View {
        frame(maxWidth: .infinity)
            .background { ComputerBarMaterial() }
            .background(alignment: .top) {
                ComputerBarMaterial()
                    .frame(height: 20)
                    .mask(LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom))
                    .offset(y: -20)
                    .allowsHitTesting(false)
            }
            .padding(.bottom, ComputerTabBar.height)
    }
}
