import SwiftUI

struct PersonalChatsButton: View {
    @Environment(AppStore.self) private var store
    let computer: Computer
    let folder: String
    @State private var loading = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                loading = true
                error = nil
                Task {
                    defer { loading = false }
                    do { try await store.loadPersonalChats(computer, folder: folder) }
                    catch { self.error = (error as? MobileError)?.text ?? error.localizedDescription }
                }
            } label: {
                HStack(spacing: 6) {
                    if loading { Ring() } else { Image(systemName: "arrow.clockwise") }
                    Text("Load chats from \(computer.label(for: folder))").lineLimit(1)
                }.frame(minHeight: 44)
            }
            .buttonStyle(.plain).disabled(loading)
            if let error { Text(error).foregroundStyle(PO.danger) }
        }
        .font(PO.note).foregroundStyle(PO.muted).padding(.horizontal, 22)
    }
}
