import SwiftUI
import UIKit

/// Displays core's `CloudStatusRow` (`AgentStatusInfo`) for a selected Personal
/// BYO CLI: device-code sign-in card, wake/install elapsed timer, or retry row.
struct AgentSetupCard: View {
    @Environment(AppStore.self) private var store
    var computerId: String
    var status: AgentStatusInfo
    @State private var copied = false

    var body: some View {
        if let code = status.code, !code.isEmpty {
            deviceCodeCard(code: code)
        } else {
            statusRow
        }
    }

    private func deviceCodeCard(code: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(status.text)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(.primary)
                Spacer()
                Button("Cancel") { store.backend.agents?.cancelCliSignIn(computerId: computerId) }
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
            HStack(spacing: 10) {
                Text(code)
                    .font(.system(.title3, design: .monospaced).weight(.semibold))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemFill)))
            }
            HStack(spacing: 8) {
                Button {
                    UIPasteboard.general.string = code
                    copied = true
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        copied = false
                    }
                } label: {
                    Label(copied ? "Copied" : "Copy Code", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.subheadline.weight(.medium))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass)

                if status.authUrl != nil || status.actions.contains(.reopen) {
                    Button { store.backend.agents?.reopenCliSignIn(computerId: computerId) } label: {
                        Label("Open Page", systemImage: "safari")
                            .font(.subheadline.weight(.medium))
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                }
            }
            if let hint = status.hint, !hint.isEmpty {
                Text(hint).font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .glassEffect(.regular, in: .rect(cornerRadius: 20))
    }

    private var statusRow: some View {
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
            if !status.actions.isEmpty || status.tone == .busy {
                HStack(spacing: 8) {
                    ForEach(Array(status.actions.enumerated()), id: \.offset) { _, action in
                        actionButton(action)
                    }
                    if status.tone == .busy && status.actions.contains(.reopen) {
                        Button("Cancel") { store.backend.agents?.cancelCliSignIn(computerId: computerId) }
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .glassEffect(.regular, in: .rect(cornerRadius: 18))
    }

    @ViewBuilder
    private func actionButton(_ action: AgentStatusAction) -> some View {
        switch action {
        case .signIn(let label):
            Button(label) { store.backend.agents?.requestCliSignIn(computerId: computerId, cliId: status.cliId) }
                .font(.footnote.weight(.semibold))
                .buttonStyle(.glassProminent)
                .controlSize(.small)
        case .copy:
            Button("Copy") {
                if let code = status.code { UIPasteboard.general.string = code }
            }
            .font(.footnote.weight(.semibold))
            .buttonStyle(.glass)
            .controlSize(.small)
        case .reopen:
            Button("Open Page") { store.backend.agents?.reopenCliSignIn(computerId: computerId) }
                .font(.footnote.weight(.semibold))
                .buttonStyle(.glass)
                .controlSize(.small)
        case .retry:
            Button("Retry") { store.backend.agents?.retryCli(computerId: computerId, cliId: status.cliId) }
                .font(.footnote.weight(.semibold))
                .buttonStyle(.glass)
                .controlSize(.small)
        }
    }

    private func formatElapsed(_ secs: UInt64) -> String {
        if secs < 60 { return "\(secs)s" }
        return String(format: "%dm %02ds", secs / 60, secs % 60)
    }
}
