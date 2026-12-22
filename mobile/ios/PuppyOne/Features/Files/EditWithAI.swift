import SwiftUI

/// The file already lives on the computer. Add its workspace reference to the draft,
/// without opening a second composer, uploading a copy or starting an Agent.
struct EditWithAI: View {
    @Environment(AppStore.self) private var store
    let cid: String
    let path: [String]
    var folder = false

    var body: some View {
        if let computer = store.directory.computer(cid), computer.chatFile(path, folder: folder) != nil {
            Button {
                store.editWithAI(on: computer, path: path, folder: folder)
            } label: {
                Label("Edit with AI", systemImage: "sparkles")
                    .font(PO.note.weight(.semibold))
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .foregroundStyle(PO.ink)
                    .glassEffect(.regular.tint(PO.canvas.opacity(0.45)).interactive(), in: .capsule)
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityHint(folder ? "Use this folder in a Chats draft" : "Adds this file to a draft in Chats")
            .accessibilityIdentifier(folder ? "folder-edit-ai" : "file-edit-ai")
            .padding(.trailing, 16)
            .padding(.bottom, 10)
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
                            let kind = FileItem.kind(ext: (path as NSString).pathExtension.lowercased())
                            FileTile(kind: draft.folderReferences.contains(path) ? "folder" : kind, size: 20)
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
