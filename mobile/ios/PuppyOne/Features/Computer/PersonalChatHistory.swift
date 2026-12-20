import SwiftUI

/// History is computer-wide. Choosing a folder for a new chat is a separate action.
struct PersonalChatHistory: View {
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    let computer: Computer
    let refreshID: Int
    let empty: Bool
    let canStart: Bool
    let suggest: (String) -> Void
    @State private var loading = true
    @State private var failure: String?
    @State private var attempt = 0

    private struct Request: Equatable {
        let id: String
        let registration: String?
        let folders: [String]
        let refresh: Int
        let attempt: Int
        let active: Bool
    }

    var body: some View {
        let folders = Array(Set(computer.folders)).sorted()
        let request = Request(id: computer.id, registration: computer.registration,
                              folders: folders, refresh: refreshID, attempt: attempt, active: phase == .active)
        VStack(alignment: .leading, spacing: 0) {
            if loading {
                if empty { Ring().frame(maxWidth: .infinity, minHeight: 44).accessibilityLabel("Loading chats") }
            } else if let failure {
                Button { attempt &+= 1 } label: {
                    Label("\(failure) Retry", systemImage: "arrow.clockwise").frame(minHeight: 44)
                }
                .font(PO.note).foregroundStyle(PO.muted).padding(.horizontal, 22)
                .accessibilityIdentifier("history-retry")
            } else if empty {
                if canStart { ComputerGreeting(c: computer, suggest: suggest) }
                else { Notice(title: "No chats yet", text: "Choose a folder to start a chat.") }
            }
        }
        .task(id: request) {
            guard request.active else { return }
            loading = true
            failure = nil
            // Bound the number of simultaneous SSH requests. Publish each grant as it arrives.
            for folder in request.folders {
                guard !Task.isCancelled else { return }
                do { try await store.loadPersonalChats(computer, folder: folder) }
                catch {
                    guard !Task.isCancelled else { return }
                    failure = (error as? MobileError)?.text ?? error.localizedDescription
                }
            }
            if !Task.isCancelled { loading = false }
            // Reconcile an open page after a desktop edit. SwiftUI cancels
            // this wait on navigation, suspension, registration or grant changes.
            guard !request.folders.isEmpty else { return }
            do { try await Task.sleep(for: .seconds(30)) } catch { return }
            if !Task.isCancelled { attempt &+= 1 }
        }
    }
}

struct PersonalChatGroupHeader: View {
    let computer: Computer
    let group: ChatDirectory.Group

    var body: some View {
        HStack {
            Label(computer.label(for: group.id), systemImage: "folder")
            Spacer()
            Text(group.chats.count, format: .number).monospacedDigit()
        }
        .font(PO.note).foregroundStyle(PO.muted)
        .padding(.horizontal, 22).padding(.top, 14).padding(.bottom, 4)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("chat-folder-\(group.id)")
    }
}
