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
        switch route {
        case .chat(let id): return store.directory.chat(id).map { ($0.c, .chats) }
        case .file(let cid, _), .folder(let cid, _), .history(let cid), .commit(let cid, _), .diff(let cid, _, _):
            return (cid, .files)
        default:
            guard let cid = route.computerId else { return nil }
            return (cid, store.navigator.computerTab[cid] ?? .chats)
        }
    }

    var body: some View {
        if let (cid, selected) = target, let computer = store.directory.computer(cid) {
            let tabs = ComputerTab.tabs(for: computer)
            ComputerTabBar(tabs: tabs, selection: tabs.contains(selected) ? selected : .chats) { tab in
                dismiss?()
                store.navigator.selectTab(tab, on: cid)
            }
            .background(PO.canvas, ignoresSafeAreaEdges: [.horizontal, .bottom])
        }
    }
}

extension View {
    /// Only the upper lip fades. The actions and the tabs below stay opaque.
    func computerBarBackground() -> some View {
        frame(maxWidth: .infinity)
            .background(PO.canvas, ignoresSafeAreaEdges: [.horizontal, .bottom])
            .background(alignment: .top) {
                LinearGradient(colors: [PO.canvas.opacity(0), PO.canvas], startPoint: .top, endPoint: .bottom)
                    .frame(height: 20)
                    .offset(y: -20)
                    .allowsHitTesting(false)
            }
    }
}
