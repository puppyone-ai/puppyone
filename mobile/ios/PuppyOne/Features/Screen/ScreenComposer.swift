import SwiftUI

struct ScreenComposer: View {
    @Environment(AppStore.self) private var store
    let c: Computer
    @Bindable var draft: ComputerDraft
    var focus: FocusState<Bool>.Binding
    var keyboard: () -> Void

    var body: some View {
        let recipients = store.recipients(on: c.id)
        let target = recipients.first { $0.id == draft.recipient }
        let canType = store.inputEnabled(c.id)
        ComposerBar(text: $draft.instruction,
                    placeholder: target.map { String(localized: "Tell \($0.agent.name) what to do…") } ?? String(localized: "Choose a chat…"),
                    typing: focus, identifier: "screen-box", leading: menu(recipients, target),
                    canSend: target != nil && !draft.instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                    send: {
                        store.queueInstruction(draft, on: c.id)
                        if draft.instruction.isEmpty { focus.wrappedValue = false }
                    }, idle: canType ? AnyView(Button(action: keyboard) {
                        Image(systemName: "keyboard").font(.system(size: 18)).foregroundStyle(PO.ink)
                    }.accessibilityLabel("Type on \(c.name)").accessibilityIdentifier("screen-keyboard")) : nil) {
            if let target {
                Text("\(target.agent.name) · \(target.t)").lineLimit(1).font(PO.stamp).foregroundStyle(PO.muted)
                    .padding(.leading, 14).padding(.top, 6)
            } else if !draft.instruction.isEmpty {
                Text("Choose a running chat or start a new one").font(PO.stamp).foregroundStyle(PO.muted)
                    .padding(.leading, 14).padding(.top, 6)
            }
        }
    }

    private func menu(_ recipients: [ChatModel], _ target: ChatModel?) -> some View {
        Menu {
            ForEach(recipients) { chat in
                Button("\(chat.agent.name) · \(chat.t)") { draft.choose(chat.id) }
                    .accessibilityIdentifier("recipient-\(chat.id)")
            }
            if c.canStartChat {
                Button("New Chat") {
                    store.navigator.startNewChat(c.id, folder: c.validFolder(store.navigator.chatFolder[c.id]), text: draft.instruction)
                }
            }
        } label: {
            if let target { AgentMark(kind: target.agent, size: 22) }
            else { Image(systemName: "bubble.left").font(.system(size: 18)).foregroundStyle(PO.ink) }
        }
        .disabled(!c.canStartChat && recipients.isEmpty)
        .accessibilityLabel("Choose a chat")
        .accessibilityIdentifier("screen-recipient")
    }
}
