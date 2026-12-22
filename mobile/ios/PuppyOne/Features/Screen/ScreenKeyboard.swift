import SwiftUI

/// Compose locally so picking an IME candidate never executes a command on the computer.
struct ScreenKeyboard: View {
    @Bindable var feed: ScreenFeed
    let name: String
    let close: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 0) {
            Menu {
                Button("Esc") { feed.press("escape") }
                Button("Tab") { feed.press("tab") }
                Button("Backspace") { feed.press("backspace") }
                Divider()
                Button("Left", systemImage: "arrow.left") { feed.press("left") }
                Button("Right", systemImage: "arrow.right") { feed.press("right") }
                Button("Up", systemImage: "arrow.up") { feed.press("up") }
                Button("Down", systemImage: "arrow.down") { feed.press("down") }
            } label: {
                Image(systemName: "ellipsis").frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel("Computer keys")
            TextField("Type on \(name)", text: $feed.keyboardDraft)
                .font(PO.text)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($focused)
                .onSubmit { submit() }
                .accessibilityIdentifier("screen-text")
            if feed.keyboardDraft.isEmpty {
                Button { feed.press("enter") } label: {
                    Image(systemName: "return")
                }
                .buttonStyle(ComposerButtonStyle(fill: PO.surface2))
                .accessibilityLabel("Return")
                .accessibilityIdentifier("screen-return")
            } else {
                SendCircle(enabled: true, action: submit)
                    .accessibilityLabel("Type on \(name)")
                    .accessibilityIdentifier("screen-type")
            }
            Button(action: close) {
                Image(systemName: "keyboard.chevron.compact.down")
            }
            .buttonStyle(ComposerButtonStyle())
            .accessibilityLabel("Hide keyboard")
            .accessibilityIdentifier("screen-hide-keyboard")
        }
        .foregroundStyle(PO.ink)
        .padding(3)
        .background(Capsule().fill(PO.surface))
        .overlay(Capsule().strokeBorder(PO.edge))
        .onAppear { focused = true }
    }

    private func submit() {
        feed.submitText()
        focused = true
    }
}
