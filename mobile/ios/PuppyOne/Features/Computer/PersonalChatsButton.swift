import SwiftUI

struct PersonalChatsButton: View {
    @Environment(AppStore.self) private var store
    let computer: Computer
    let folder: String
    let refreshID: Int
    @State private var loading = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { Task { await load() } } label: {
                HStack(spacing: 6) {
                    if loading { Ring() } else { Image(systemName: "arrow.clockwise") }
                    Text("Load chats from \(computer.label(for: folder))").lineLimit(1)
                }.frame(minHeight: 44)
            }
            .buttonStyle(.plain).disabled(loading)
            if let error { Text(error).foregroundStyle(PO.danger) }
        }
        .font(PO.note).foregroundStyle(PO.muted).padding(.horizontal, 22)
        .onChange(of: refreshID) { Task { await load() } }
    }

    private func load() async {
        guard !loading else { return }
        loading = true
        error = nil
        defer { loading = false }
        do { try await store.loadPersonalChats(computer, folder: folder) }
        catch { self.error = (error as? MobileError)?.text ?? error.localizedDescription }
    }
}
