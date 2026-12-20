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
            let bar = ComputerTabBar(tabs: tabs, selection: tabs.contains(selected) ? selected : .chats) { tab in
                dismiss?()
                store.navigator.selectTab(tab, on: cid) { store.directory.chat($0)?.c == cid }
            }
            .background { ComputerBarMaterial().ignoresSafeArea(edges: [.horizontal, .bottom]) }
            if fullScreen == nil, case .file = store.navigator.path.last {
                bar.modifier(FileKeyboardDock())
            } else {
                bar
            }
        }
    }
}

/// The dock sits outside NavigationStack. Remove its layout space before the
/// keyboard rises, keeping it hidden through interactive dismissal.
private struct FileKeyboardDock: ViewModifier {
    @State private var keyboardVisible = false
    @State private var editor: ObjectIdentifier?

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            if !keyboardVisible && editor == nil { content }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            keyboardVisible = true
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidHideNotification)) { _ in
            keyboardVisible = false
        }
        .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidBeginEditingNotification)) { note in
            if let view = note.object as? FileTextView { editor = ObjectIdentifier(view) }
        }
        .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidEndEditingNotification)) { note in
            if let view = note.object as? FileTextView, editor == ObjectIdentifier(view) { editor = nil }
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
