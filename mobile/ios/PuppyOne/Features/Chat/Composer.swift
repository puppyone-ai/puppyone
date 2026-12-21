import SwiftUI

/// The chat's composer, the box at the bottom: + on the left, what you type in the middle (it grows up to six lines), and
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
    var pickModel: () -> Void

    var body: some View {
        let working = chat.st == .working
        ComposerBar(text: $draft, placeholder: placeholder(working), typing: typing, identifier: "composer",
                    leading: computer.isPersonalHost || store.capabilities.attachments ? leadingControls : nil,
                    canSend: !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, send: send,
                    stop: working && draft.isEmpty ? { store.chats(for: chat.id)?.stop(chat.id) } : nil) {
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

    private var leadingControls: some View {
        HStack(spacing: 0) {
            if computer.isPersonalHost {
                Button(action: pickModel) { ChatAgentMark(kind: chat.agent) }
                    .accessibilityLabel("Switch model")
                    .accessibilityValue(chat.replyModelLabel ?? chat.model ?? chat.agent.name)
                    .accessibilityIdentifier("chat-model")
            }
            if store.capabilities.attachments { attachmentButton }
        }
    }

    private var attachmentButton: some View {
        Button(action: attach) {
            Image(systemName: "plus").font(.system(size: 20, weight: .regular)).foregroundStyle(PO.ink)
        }
        .accessibilityLabel("Attach")
    }

    private func placeholder(_ working: Bool) -> String {
        if working { return String(localized: "Queue a reply…") }
        if computer.status == .asleep { return String(localized: "Sending wakes \(computer.name)") }
        if computer.isPersonalHost, let model = chat.replyModelLabel ?? chat.model {
            return String(localized: "Reply with \(chatModelHint(model))…")
        }
        if chat.turns.isEmpty { return String(localized: "Ask \(chat.agent.name)…") }
        return String(localized: "Reply…")
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        // The keyboard goes, so what you sent sits at the top with the whole screen below it for the answer.
        typing.wrappedValue = false
        guard store.send(chat.id, text: text, attachments: attachments) else { return }
        draft = ""
        attachments = []
    }
}

/// The one box at the bottom (v6): a quiet pill with a 1 pt edge. Starting a chat, replying, searching files and
/// telling the Agent on a screen what to do all use it; only the leading action, the trailing one and the content
/// above the row differ. Its icons have no fill; Send turns into an ink circle once there is something to send.
struct ComposerBar<Leading: View, Header: View>: View {
    @Binding var text: String
    var placeholder: String
    var typing: FocusState<Bool>.Binding
    var identifier: String
    var leading: Leading?
    var canSend: Bool
    var send: () -> Void
    var stop: (() -> Void)? = nil
    /// No Send button (a search box filters as you type).
    var sends = true
    /// Shown instead of Send while the box is empty (Screen: the keyboard, to type into the computer).
    var idle: AnyView?
    @ViewBuilder var header: Header
    // The vertical body TextField occupies 22 pt for one line at the default text size.
    @ScaledMetric(relativeTo: .body) private var lineHeight: CGFloat = 22

    var body: some View {
        let rowHeight = max(44, lineHeight)
        VStack(alignment: .leading, spacing: 6) {
            header
            // Bottom-align the controls with the final line as the editor grows upward.
            HStack(alignment: .bottom, spacing: 2) {
                if let leading {
                    leading.buttonStyle(ComposerButtonStyle()).frame(minHeight: rowHeight)
                }
                field
                    .font(PO.text)
                    .foregroundStyle(PO.ink)
                    .focused(typing)
                    .accessibilityIdentifier(identifier)
                    .padding(.leading, leading == nil ? 13 : 0)
                    .padding(.trailing, sends ? 0 : 13)
                    .padding(.vertical, (rowHeight - lineHeight) / 2)
                    .frame(minHeight: rowHeight)
                if let stop {
                    StopCircle(action: stop).frame(minHeight: rowHeight)
                } else if let idle, text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    idle.buttonStyle(ComposerButtonStyle()).frame(minHeight: rowHeight)
                } else if sends {
                    SendCircle(enabled: canSend, action: send).frame(minHeight: rowHeight)
                }
            }
        }
        .padding(3)
        .background(RoundedRectangle(cornerRadius: 25, style: .continuous).fill(PO.surface))
        .overlay(RoundedRectangle(cornerRadius: 25, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
        .padding(.horizontal, 18)
        .padding(.bottom, 4)
    }

    /// What you write grows up to six lines; a search is one line, and Return searches and puts the keyboard away.
    @ViewBuilder private var field: some View {
        let prompt = Text(placeholder).foregroundStyle(PO.subtle)
        if sends {
            TextField(placeholder, text: $text, prompt: prompt, axis: .vertical).lineLimit(1...6)
        } else {
            TextField(placeholder, text: $text, prompt: prompt)
                .submitLabel(.search)
                .onSubmit { typing.wrappedValue = false }
        }
    }
}

/// A button in the box: a 44 pt target; `fill` draws a 34 pt circle behind its glyph (Send, Stop), none for the
/// leading icon (+, the search glass, the sparkles).
struct ComposerButtonStyle: ButtonStyle {
    var fill: Color = .clear

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(width: 34, height: 34)
            .background(Circle().fill(fill))
            .opacity(configuration.isPressed ? 0.6 : 1)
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
            Image(systemName: "arrow.up").font(.system(size: 15, weight: .semibold))
                .foregroundStyle(enabled ? PO.canvas : PO.subtle)
        }
        .buttonStyle(ComposerButtonStyle(fill: enabled ? PO.ink : PO.surface2))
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
