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
        VStack(alignment: .leading, spacing: 6) {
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
                    .padding(.horizontal, 4).padding(.top, 2)
                }
            }
            HStack(alignment: .bottom, spacing: 10) {
                if store.capabilities.attachments {
                    ComposerCircle(symbol: "plus", label: "Attach", action: attach)
                }
                TextField(placeholder(working), text: $draft, axis: .vertical)
                    .font(PO.text)
                    .foregroundStyle(PO.ink)
                    .lineLimit(1...6)
                    .focused(typing)
                    .accessibilityIdentifier("composer")
                    .padding(.leading, store.capabilities.attachments ? 0 : 8)
                    .padding(.vertical, 8)
                if working && draft.isEmpty {
                    StopCircle { store.stop(chat.id) }
                } else {
                    SendCircle(enabled: !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, action: send)
                }
            }
        }
        .padding(8)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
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

/// A round button at the start of a composer row, on the control fill.
struct ComposerCircle: View {
    var symbol: String
    var label: LocalizedStringKey
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 17, weight: .medium)).foregroundStyle(PO.ink)
                .frame(width: 36, height: 36)
                .background(Circle().fill(PO.control))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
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
                .frame(width: 36, height: 36)
                .background(Circle().fill(enabled ? PO.ink : PO.control))
        }
        .buttonStyle(.plain)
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
                .frame(width: 36, height: 36)
                .background(Circle().fill(PO.ink))
        }
        .buttonStyle(.plain)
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
