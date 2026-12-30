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
        let target: MachineTarget?
        let admissions: [String: String]
        let folders: [String]
        let refresh: Int
        let attempt: Int
        let active: Bool
    }

    var body: some View {
        let folders = Array(Set(computer.folders)).sorted()
        let request = Request(id: computer.id, target: computer.target, admissions: computer.agentAdmissions,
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

/// On a single grant the list itself is the only group. With multiple grants,
/// distinguish where a new chat will go from where existing chats belong.
@MainActor
struct ChatListLayout {
    let showFolderPicker: Bool
    let showGroupNames: Bool
    let groups: [ChatDirectory.Group]

    init(_ computer: Computer, groups: [ChatDirectory.Group], folder: String?) {
        showFolderPicker = computer.folders.count > 1 || (folder == nil && !computer.folders.isEmpty)
        showGroupNames = computer.isPersonalComputer && !groups.isEmpty &&
            (groups.count > 1 || groups.first?.id != folder)
        // The host may return its built-in Chats project anywhere in the list.
        // Move only that bucket. Keep grant IDs, project order and session order intact.
        var ordered = groups
        if let index = ordered.firstIndex(where: \.isChatsProject), index != 0 {
            ordered.insert(ordered.remove(at: index), at: 0)
        }
        self.groups = ordered
    }

    /// The first nonempty group owns the tab strip, including its existing folder picker.
    /// An empty default group must not leave an orphaned Chats label above a project.
    func heading(for group: ChatDirectory.Group?, on computer: Computer) -> (title: String, id: String)? {
        guard showGroupNames, let group else { return nil }
        if group.isChatsProject && group.id == groups.first?.id { return nil }
        return (group.projectName ?? computer.label(for: group.id), "chat-folder-\(group.id)")
    }

    private static let elapsed: DateComponentsFormatter = {
        let formatter = DateComponentsFormatter()
        formatter.allowedUnits = [.day, .hour, .minute]
        formatter.maximumUnitCount = 1
        formatter.unitsStyle = .abbreviated
        return formatter
    }()

    static func timestamp(_ date: Date?, fallback: String, now: Date = .now) -> String {
        guard let date else { return fallback }
        let age = now.timeIntervalSince(date)
        if age < 60 { return String(localized: "Now") }
        if age < 604_800 { return elapsed.string(from: age) ?? fallback }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}
