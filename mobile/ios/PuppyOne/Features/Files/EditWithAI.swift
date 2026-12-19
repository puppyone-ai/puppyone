import SwiftUI

/// The file already lives on the computer. Add its workspace reference to the draft,
/// without opening a second composer, uploading a copy or starting an Agent.
struct EditWithAI: View {
    @Environment(AppStore.self) private var store
    let cid: String
    let path: [String]

    var body: some View {
        if let computer = store.directory.computer(cid), computer.chatFile(path) != nil {
            HStack {
                Spacer(minLength: 0)
                Button {
                    store.editWithAI(on: computer, path: path)
                } label: {
                    Label("Edit with AI", systemImage: "sparkles")
                        .font(PO.label)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 44)
                        .foregroundStyle(PO.canvas)
                        .background(Capsule().fill(PO.ink))
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Adds this file to a draft in Chats")
                .accessibilityIdentifier("file-edit-ai")
            }
            .padding(.horizontal, 18).padding(.bottom, 6)
            .computerBarBackground()
        }
    }
}

struct WorkspaceFileChips: View {
    let draft: ComputerDraft

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(draft.references, id: \.self) { path in
                    Button { draft.references.removeAll { $0 == path } } label: {
                        HStack(spacing: 7) {
                            FileTile(kind: FileItem.kind(ext: (path as NSString).pathExtension.lowercased()), size: 20)
                            Text(path).lineLimit(1).truncationMode(.middle).frame(maxWidth: 200)
                            Image(systemName: "xmark.circle.fill").foregroundStyle(PO.muted)
                        }
                        .font(PO.note).foregroundStyle(PO.ink)
                        .padding(.horizontal, 10).frame(height: 34)
                        .background(Capsule().fill(PO.control))
                        .frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Remove \(path)")
                    .accessibilityIdentifier("workspace-file-\(path)")
                }
            }
            .padding(.horizontal, 10)
        }
    }
}
