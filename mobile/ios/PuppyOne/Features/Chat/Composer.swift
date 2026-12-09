import SwiftUI

struct Composer: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer
    @Binding var draft: String
    @Binding var attachments: [String]
    var typing: FocusState<Bool>.Binding
    var pickAgent: () -> Void
    var attach: () -> Void

    var body: some View {
        let working = chat.st == .working
        VStack(alignment: .leading, spacing: 8) {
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
                }
            }
            TextField(placeholder(working), text: $draft, axis: .vertical)
                .lineLimit(1...6)
                .focused(typing)
                .padding(.horizontal, 6)
            HStack(spacing: 8) {
                if store.capabilities.attachments {
                    Button(action: attach) { Image(systemName: "plus").font(.body.weight(.medium)).frame(width: 36, height: 36) }
                        .buttonStyle(.plain).background(Circle().fill(Color(.secondarySystemFill).opacity(0.7)))
                }
                Spacer()
                Button(action: pickAgent) {
                    HStack(spacing: 6) {
                        AgentMark(kind: chat.agent, size: 16)
                        Text(chat.agent.name)
                        Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.medium)).foregroundStyle(.secondary)
                    }
                    .font(.subheadline)
                }
                .buttonStyle(.plain)
                if working && draft.isEmpty {
                    Button { store.stop(chat.id) } label: {
                        Image(systemName: "stop.fill").font(.footnote).foregroundStyle(Color(.systemBackground))
                            .frame(width: 36, height: 36).background(Circle().fill(Color.primary))
                    }
                    .accessibilityLabel("Stop")
                } else {
                    Button(action: send) {
                        Image(systemName: "arrow.up").font(.body.weight(.semibold))
                            .foregroundStyle(draft.isEmpty ? Color.secondary : Color(.systemBackground))
                            .frame(width: 36, height: 36)
                            .background(Circle().fill(draft.isEmpty ? Color(.secondarySystemFill) : Color.primary))
                    }
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Send")
                }
            }
        }
        .padding(.leading, 12).padding(.trailing, 8).padding(.top, 12).padding(.bottom, 8)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
    }

    private func placeholder(_ working: Bool) -> String {
        if working { return "Add to the queue" }
        if chat.turns.isEmpty { return "Ask \(chat.agent.name)…" }
        return "Send follow-up"
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        store.send(chat.id, text: text, attachments: attachments)
        draft = ""
        attachments = []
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
                    Button("Wake Now") { store.backend.admin?.wake(computerId: computer.id) }.font(.footnote.weight(.semibold))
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
