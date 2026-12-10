import SwiftUI

/// The chat's composer, one rounded row: attach on the left, what you type in the middle (it grows up to six
/// lines), send on the right (stop while the Agent works and nothing is typed). The Agent is chosen from the
/// title at the top, so the row stays this simple.
struct Composer: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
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
                            HStack(spacing: 4) {
                                Image(systemName: "paperclip")
                                Text(a)
                                Button { attachments.removeAll { $0 == a } } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain).foregroundStyle(.secondary)
                            }
                            .font(.footnote).padding(.horizontal, 10).padding(.vertical, 6)
                            .background(Capsule().fill(Color(.secondarySystemFill)))
                        }
                    }
                    .padding(.horizontal, 6).padding(.top, 4)
                }
            }
            HStack(alignment: .bottom, spacing: 6) {
                if store.capabilities.attachments {
                    ComposerCircle(symbol: "plus", label: "Attach", action: attach)
                }
                TextField(placeholder(working), text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .focused(typing)
                    .padding(.horizontal, store.capabilities.attachments ? 2 : 10)
                    .padding(.vertical, 8)
                if working && draft.isEmpty {
                    Button { store.stop(chat.id) } label: {
                        Image(systemName: "stop.fill").font(.footnote).foregroundStyle(Color(.systemBackground))
                            .frame(width: 36, height: 36).background(Circle().fill(Color.primary))
                    }
                    .accessibilityLabel("Stop")
                } else {
                    SendCircle(enabled: !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, action: send)
                }
            }
        }
        .padding(5)
        .glassEffect(.regular, in: .rect(cornerRadius: 23))
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
    }

    private func placeholder(_ working: Bool) -> String {
        if working { return String(localized: "Add to the queue") }
        if chat.turns.isEmpty { return String(localized: "Ask \(chat.agent.name)…") }
        return String(localized: "Send a message")
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        store.send(chat.id, text: text, attachments: attachments)
        draft = ""
        attachments = []
    }
}

/// A round button at the start of a composer row.
struct ComposerCircle: View {
    var symbol: String
    var label: LocalizedStringKey
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.body.weight(.medium))
                .frame(width: 36, height: 36)
                .background(Circle().fill(Color(.secondarySystemFill).opacity(0.7)))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

/// The send button: dim until there is something to send.
struct SendCircle: View {
    var enabled: Bool
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "arrow.up").font(.body.weight(.semibold))
                .foregroundStyle(enabled ? Color(.systemBackground) : Color.secondary)
                .frame(width: 36, height: 36)
                .background(Circle().fill(enabled ? Color.primary : Color(.secondarySystemFill)))
        }
        .disabled(!enabled)
        .accessibilityLabel("Send")
    }
}

/// One line above the composer when the computer is asleep, waking or offline.
struct StatusBanner: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer

    var body: some View {
        switch computer.status {
        case .asleep:
            HStack {
                Image(systemName: "moon.zzz").foregroundStyle(.secondary)
                Text("\(computer.name) is asleep. Sending wakes it (about 10 s).").font(.footnote).foregroundStyle(.secondary)
                Spacer()
                if store.capabilities.computerActions {
                    Button("Wake Now") { store.wakeComputer(computer.id) }.font(.footnote.weight(.semibold))
                }
            }
            .padding(.horizontal, 20)
        case .waking, .restarting:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("\(computer.name) is \(computer.status == .waking ? "waking up" : "restarting")…").font(.footnote).foregroundStyle(.secondary)
                Spacer()
            }
            .padding(.horizontal, 20)
        case .offline:
            HStack {
                Image(systemName: "wifi.slash").foregroundStyle(.secondary)
                Text("\(computer.name) is offline. Messages wait and send when it’s back.").font(.footnote).foregroundStyle(.secondary)
                Spacer()
            }
            .padding(.horizontal, 20)
        default:
            EmptyView()
        }
    }
}
