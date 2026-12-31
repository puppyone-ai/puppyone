import SwiftUI

/// The cloud computer runs the CLI and owns its sign-in. Rust tells the
/// phone when it can recheck the Server.
struct AgentSetupCard: View {
    @Environment(AppStore.self) private var store
    private let target: MachineTarget
    private let status: AgentStatusInfo

    init?(_ info: ComputerAgentsInfo?, agent: AgentKind) {
        guard let info, let status = info.status, status.cliId == agent.rawValue else { return nil }
        self.target = info.target
        self.status = status
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                switch status.tone {
                case .busy:
                    ProgressView().controlSize(.small)
                case .failed:
                    Circle().fill(Color.red).frame(width: 8, height: 8)
                case .waiting:
                    EmptyView()
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(status.text)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                    if let hint = status.hint, !hint.isEmpty {
                        Text(hint)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer(minLength: 6)
                if let secs = status.elapsedSecs {
                    Text(formatElapsed(secs))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }
            if status.canRetry {
                Button("Retry") { store.retryCli(target, cliId: status.cliId) }
                    .font(.footnote.weight(.semibold))
                    .buttonStyle(.glass)
                    .controlSize(.small)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .glassEffect(.regular, in: .rect(cornerRadius: 18))
    }

    private func formatElapsed(_ secs: UInt64) -> String {
        if secs < 60 { return "\(secs)s" }
        return String(format: "%dm %02ds", secs / 60, secs % 60)
    }
}
