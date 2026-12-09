import SwiftUI

struct ApprovalSheet: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel
    var computer: Computer

    var body: some View {
        let ask = chat.turns.last?.ask
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                AgentMark(kind: chat.agent, size: 26)
                Text("\(chat.agent.name) wants to run").font(.title3.weight(.semibold))
            }
            Text(ask?.cmd ?? "")
                .font(.system(.subheadline, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                .background(RoundedRectangle(cornerRadius: 16).fill(Color(.secondarySystemFill).opacity(0.7)))
                .padding(.top, 16).padding(.bottom, 10)
            Text(ask?.d ?? "").font(.subheadline).foregroundStyle(.secondary)
            Spacer(minLength: 18)
            Button { store.decide(chat.id, .once) } label: { Text("Allow Once").frame(maxWidth: .infinity) }
                .buttonStyle(.glassProminent).controlSize(.large)
            if chat.canAllowAlways {
                Button { store.decide(chat.id, .always) } label: { Text("Always Allow").frame(maxWidth: .infinity) }
                    .buttonStyle(.glass).controlSize(.large).padding(.top, 8)
            }
            Button { store.decide(chat.id, .deny) } label: { Text("Don’t Allow").frame(maxWidth: .infinity) }
                .buttonStyle(.glass).tint(.primary).controlSize(.large).padding(.top, 8)
        }
        .padding(.horizontal, 24).padding(.top, 28).padding(.bottom, 16)
    }
}
