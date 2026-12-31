import SwiftUI

/// The Agent asks before it runs something: the ask docks where the composer was, so the chat above stays
/// readable and scrollable. Not a sheet. The command, what it will do, then Don't Allow and Allow; "Always allow"
/// for this kind of command underneath when the Agent offers it.
struct ApprovalCard: View {
    @Environment(AppStore.self) private var store
    var chat: ChatModel

    var body: some View {
        let ask = chat.activityTurn?.ask
        let request = chat.approvalId
        let actions = chat.approvalActions
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                AgentMark(kind: chat.agent, size: 20)
                Text("\(chat.agent.name) wants to run").font(PO.headline).foregroundStyle(PO.ink)
            }
            if let cmd = ask?.cmd, !cmd.isEmpty {
                Text(cmd)
                    .font(PO.mono).foregroundStyle(PO.ink)
                    .lineLimit(4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12).padding(.vertical, 10)
                    .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(PO.canvas))
                    .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
                    .padding(.top, 12)
                    .accessibilityIdentifier("approval-command")
            }
            if let d = ask?.d, !d.isEmpty, d != ask?.cmd {
                Text(d).font(PO.text).foregroundStyle(PO.muted).lineLimit(3).padding(.top, 10)
            }
            if let actions, actions.once || actions.deny {
                HStack(spacing: 10) {
                    if actions.deny {
                        Button("Don’t Allow") { store.decide(chat.id, .deny, requestId: request) }
                            .buttonStyle(QuietButtonStyle(height: 50, wide: true))
                            .accessibilityIdentifier("approval-deny")
                    }
                    if actions.once {
                        Button("Allow") { store.decide(chat.id, .once, requestId: request) }
                            .buttonStyle(InkButtonStyle(height: 50))
                            .accessibilityIdentifier("approval-allow")
                    }
                }
                .padding(.top, 16)
            }
            if actions?.resolving == true {
                Text("Waiting for confirmation…").font(PO.text).foregroundStyle(PO.muted).padding(.top, 10)
            }
            if actions?.always == true {
                Button { store.decide(chat.id, .always, requestId: request) } label: {
                    Text("Always allow \(Self.kind(of: ask?.cmd ?? "")) here")
                        .font(PO.text).foregroundStyle(PO.muted)
                        .frame(maxWidth: .infinity, minHeight: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("approval-always")
            }
        }
        .disabled(actions?.resolving != false)
        .padding(.horizontal, 16)
        .padding(.top, 16)
        .padding(.bottom, actions?.always == true ? 6 : 16)
        .background(RoundedRectangle(cornerRadius: 28, style: .continuous).fill(PO.surface))
        .overlay(RoundedRectangle(cornerRadius: 28, style: .continuous).strokeBorder(PO.edge, lineWidth: 1))
        .shadow(color: .black.opacity(0.25), radius: 24, y: -6)
        .padding(.horizontal, 12)
        .padding(.bottom, 4)
    }

    /// What "always" covers, named the way you'd say it: the program and its subcommand (`git push`).
    static func kind(of cmd: String) -> String {
        let words = cmd.split(separator: " ").prefix(2).map(String.init)
        guard let first = words.first else { return String(localized: "this") }
        if words.count == 2, !words[1].hasPrefix("-"), words[1].allSatisfy({ $0.isLetter || $0 == "-" }) {
            return "\(first) \(words[1])"
        }
        return first
    }
}
