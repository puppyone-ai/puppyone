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

/// On a single grant the list itself is the only group. With multiple grants,
/// distinguish where a new chat will go from where existing chats belong.
@MainActor
struct ChatListLayout {
    let showFolderPicker: Bool
    let showGroupNames: Bool

    init(_ computer: Computer, groups: [ChatDirectory.Group], folder: String?) {
        showFolderPicker = computer.folders.count > 1 || (folder == nil && !computer.folders.isEmpty)
        showGroupNames = computer.isPersonalHost && !groups.isEmpty &&
            (groups.count > 1 || groups.first?.id != folder)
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

struct PersonalChatGroupHeader: View {
    let computer: Computer
    let group: ChatDirectory.Group

    var body: some View {
        HStack(spacing: ComputerListGrid.gap) {
            Image(systemName: "folder")
                .frame(width: ComputerListGrid.iconWidth)
                .accessibilityHidden(true)
            Text(group.projectName ?? computer.label(for: group.id))
                .lineLimit(1).truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(PO.note.weight(.medium)).foregroundStyle(PO.muted)
        .padding(.horizontal, ComputerListGrid.margin).padding(.top, 12).padding(.bottom, 4)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("chat-folder-\(group.id)")
    }
}
