import SwiftUI

/// History is computer-wide. Choosing a folder for a new chat is a separate action.
struct PersonalChatHistory: View {
    @Environment(AppStore.self) private var store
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
    }

    var body: some View {
        let folders = Array(Set(computer.folders)).sorted()
        let request = Request(id: computer.id, registration: computer.registration,
                              folders: folders, refresh: refreshID, attempt: attempt)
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
        }
    }
}
