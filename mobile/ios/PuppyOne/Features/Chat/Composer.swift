import SwiftUI

/// The chat's composer, one glass row: + on the left, what you type in the middle (it grows up to six lines), and
/// on the right Send, or Stop while the Agent works and nothing is typed. While it works you can still type: what
/// you send waits its turn.
struct Composer: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    @Binding var draft: String
    @Binding var attachments: [String]
    var typing: FocusState<Bool>.Binding
    var attach: () -> Void

    var body: some View {
        let working = chat.st == .working
        ComposerBar(text: $draft, placeholder: placeholder(working), typing: typing, identifier: "composer",
                    leading: store.capabilities.attachments ? attachmentButton : nil,
                    canSend: !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, send: send,
                    stop: working && draft.isEmpty ? { store.stop(chat.id) } : nil) {
            if !attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(attachments, id: \.self) { a in
                            HStack(spacing: 6) {
                                Image(systemName: "paperclip").foregroundStyle(PO.subtle)
                                Text(a).foregroundStyle(PO.ink)
                                Button { attachments.removeAll { $0 == a } } label: {
                                    Image(systemName: "xmark.circle.fill").foregroundStyle(PO.subtle)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Remove \(a)")
                            }
                            .font(PO.text).padding(.horizontal, 12).frame(height: 32)
                            .background(Capsule().fill(PO.control))
                        }
                    }
                    .padding(.horizontal, 8).padding(.top, 6)
                }
            }
        }
    }

    private var attachmentButton: some View {
        Button(action: attach) {
            Image(systemName: "plus").font(.system(size: 17, weight: .medium)).foregroundStyle(PO.ink)
        }
        .accessibilityLabel("Attach")
    }

    private func placeholder(_ working: Bool) -> String {
        if working { return String(localized: "Queue a reply…") }
        if computer.status == .asleep { return String(localized: "Sending wakes \(computer.name)") }
        if chat.turns.isEmpty { return String(localized: "Ask \(chat.agent.name)…") }
        return String(localized: "Reply…")
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        // The keyboard goes, so what you sent sits at the top with the whole screen below it for the answer.
        typing.wrappedValue = false
        store.send(chat.id, text: text, attachments: attachments)
        draft = ""
        attachments = []
    }
}

/// Starting a chat and replying use the same glass, text metrics and action slots.
/// Only the leading action (Agent, attachment or none) and the content above the row differ.
struct ComposerBar<Leading: View, Header: View>: View {
    @Binding var text: String
    var placeholder: String
    var typing: FocusState<Bool>.Binding
    var identifier: String
    var leading: Leading?
    var canSend: Bool
    var send: () -> Void
    var stop: (() -> Void)? = nil
    @ViewBuilder var header: Header
    // The vertical callout TextField occupies 21 pt for one line at the default text size.
    @ScaledMetric(relativeTo: .callout) private var lineHeight: CGFloat = 21

    var body: some View {
        let rowHeight = max(44, lineHeight)
        VStack(alignment: .leading, spacing: 6) {
            header
            // Bottom-align the controls with the final line as the editor grows upward.
            HStack(alignment: .bottom, spacing: 6) {
                if let leading {
                    leading.buttonStyle(ComposerButtonStyle()).frame(minHeight: rowHeight)
                }
                TextField(placeholder, text: $text, prompt: Text(placeholder).foregroundStyle(PO.subtle), axis: .vertical)
                    .font(.callout)
                    .foregroundStyle(PO.ink)
                    .lineLimit(1...6)
                    .focused(typing)
                    .accessibilityIdentifier(identifier)
                    .padding(.leading, leading == nil ? 12 : 0)
                    .padding(.vertical, (rowHeight - lineHeight) / 2)
                    .frame(minHeight: rowHeight)
                Group {
                    if let stop {
                        StopCircle(action: stop)
                    } else {
                        SendCircle(enabled: canSend, action: send)
                    }
                }
                .frame(minHeight: rowHeight)
            }
        }
        .padding(4)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
    }
}

/// A 36 pt visible circle inside a 44 pt hit target. With the bar's 4 pt padding this
/// leaves 8 pt to the glass edge and 10 pt between the visible circle and the text.
private struct ComposerButtonStyle: ButtonStyle {
    var fill: Color = PO.control

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(width: 36, height: 36)
            .background(Circle().fill(fill))
            .opacity(configuration.isPressed ? 0.65 : 1)
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
    }
}

/// The send button: ink once there is something to send.
struct SendCircle: View {
    var enabled: Bool
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "arrow.up").font(.system(size: 16, weight: .semibold))
                .foregroundStyle(enabled ? PO.canvas : PO.muted)
        }
        .buttonStyle(ComposerButtonStyle(fill: enabled ? PO.ink : PO.control))
        .disabled(!enabled)
        .sensoryFeedback(.impact(weight: .light), trigger: enabled) { was, now in !was && now }
        .accessibilityLabel("Send")
    }
}

/// Stop: an ink circle with a square in it.
struct StopCircle: View {
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            RoundedRectangle(cornerRadius: 2.5, style: .continuous).fill(PO.canvas).frame(width: 11, height: 11)
        }
        .buttonStyle(ComposerButtonStyle(fill: PO.ink))
        .accessibilityLabel("Stop")
    }
}

/// One quiet line above the composer while the computer is waking, restarting or offline. (Asleep needs none:
/// the composer says sending wakes it.)
struct StatusBanner: View {
    var computer: Computer

    var body: some View {
        switch computer.status {
        case .waking, .restarting:
            line {
                Ring(size: 13)
            } text: {
                Text(computer.status == .waking ? "Waking \(computer.name)…" : "Restarting \(computer.name)…")
            }
        case .offline:
            line {
                Image(systemName: "wifi.slash").font(.system(size: 14))
            } text: {
                Text("\(computer.name) is offline. What you send waits for it.")
            }
        default:
            EmptyView()
        }
    }

    private func line<M: View, T: View>(@ViewBuilder mark: () -> M, @ViewBuilder text: () -> T) -> some View {
        HStack(spacing: 10) {
            mark().foregroundStyle(PO.subtle).frame(width: 20)
            text().foregroundStyle(PO.muted).lineLimit(2)
            Spacer(minLength: 0)
        }
        .font(PO.text)
        .padding(.horizontal, 24)
    }
}
