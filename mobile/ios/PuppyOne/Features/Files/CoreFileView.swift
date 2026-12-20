import SwiftUI

struct CoreFileView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    var cid: String
    var path: [String]
    @State private var session: FileSession?
    @State private var error: String?
    @State private var comparing = false
    @State private var discardDraft = false
    private struct LoadKey: Hashable { let state: FilesState, cid: String, path: [String] }

    var body: some View {
        let state = store.filesState[cid] ?? .closed
        Group {
            if let session, !session.revoked, state == .ready || session.editing {
                VStack(spacing: 0) {
                    status(session)
                    if session.needsWriter && session.message == nil {
                        Ring().frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        PreviewRouter(session: session, path: path)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .id(ObjectIdentifier(session))
                .task(id: session.needsWriter) {
                    if session.needsWriter { await prepare(session) }
                }
                .task(id: phase == .active && state == .ready && session.followsChanges) {
                    if phase == .active, state == .ready, session.followsChanges {
                        await store.followFile(cid, path: path, session: session)
                    }
                }
            } else if state != .ready {
                ScrollView { FilesWaiting(cid: cid, name: store.directory.computer(cid)?.name ?? "") }
            } else if let reason = error ?? (session?.revoked == true ? "File access changed. Reopen this file." : nil) {
                ScrollView { Notice(title: "Couldn’t open this file", text: reason, retry: { Task { await load() } }) }
            } else {
                Ring().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PO.canvas)
        .task(id: LoadKey(state: state, cid: cid, path: path)) {
            switch state {
            case .ready: await load()
            case .closed: store.openFiles(cid)
            default: break
            }
        }
        .onDisappear {
            if let session { store.fileRegistry.leave(session) }
        }
        .onChange(of: phase) { _, next in
            if next != .active { session?.checkpoint() }
            else if let session, session.uncertain { session.autosave.expedite(session) }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { navigation }
        .confirmationDialog("Discard the draft on this phone?", isPresented: $discardDraft) {
            Button("Discard draft", role: .destructive) { session?.discard() }
        }
        .sheet(isPresented: $comparing) {
            if let session, !session.revoked { FileConflict(session: session) }
        }
    }

    @ToolbarContentBuilder private var navigation: some ToolbarContent {
        if let session, !session.revoked {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if session.conflict != nil {
                    Button("Compare") { comparing = true }
                } else if session.textFocused {
                    Button { session.hideKeyboard += 1 } label: {
                        Label("Hide keyboard", systemImage: "keyboard.chevron.compact.down")
                    }
                }
                if session.conflict == nil {
                    FileTools(session: session) {
                        if !session.hasPendingChanges {
                            if let computer = store.directory.computer(cid), computer.chatFile(path) != nil {
                                Button("Edit with AI", systemImage: "sparkles") { store.editWithAI(on: computer, path: path) }
                                    .accessibilityIdentifier("file-edit-ai")
                            }
                            if case .text(let text, _, _) = session.content {
                                ShareLink(item: text) { Label("Share", systemImage: "square.and.arrow.up") }
                            }
                            Button { store.navigator.path.append(.folder(cid, Array(path.dropLast()))) } label: {
                                Label("Show in Folder", systemImage: "folder")
                            }.disabled(path.count < 2)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func status(_ session: FileSession) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if session.recoverable {
                HStack {
                    Label("Unsaved draft", systemImage: "doc.badge.clock")
                    Spacer()
                    Button("Discard") { discardDraft = true }
                    Button("Recover") { Task { await prepare(session, recoverDraft: true) } }.bold()
                }.disabled(session.busy)
            }
            if session.conflict != nil {
                Label("The file changed on your computer. Compare both versions before discarding.", systemImage: "exclamationmark.triangle")
            } else if session.uncertain {
                HStack {
                    Label("Waiting to sync changes.", systemImage: "wifi.exclamationmark")
                    Spacer()
                    Button("Retry") { session.autosave.expedite(session) }.disabled(session.busy)
                }
            } else if let reason = session.readOnly {
                Label(reason, systemImage: "lock")
            }
            if session.draftError {
                Label("Couldn’t update your local draft.", systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
            }
            if let message = session.message, !session.uncertain {
                HStack {
                    if session.needsWriter {
                        Label(message, systemImage: "lock")
                        Spacer()
                        Button("Retry") { Task { await prepare(session) } }.disabled(session.busy)
                    } else {
                        Text(message)
                        Spacer()
                        Button { session.message = nil } label: { Label("Dismiss", systemImage: "xmark").labelStyle(.iconOnly) }
                    }
                }
            }
        }
        .font(.footnote).foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 18).padding(.vertical, 4)
    }

    private func load() async {
        guard store.capabilities.remoteFiles else { return }
        do {
            let next = try await store.previewSession(cid, path: path)
            guard !Task.isCancelled else { return }
            session = next
            if next.uncertain { next.autosave.expedite(next) }
            error = nil
        } catch {
            if !Task.isCancelled { self.error = FileSession.errorText(error) }
        }
    }

    private func prepare(_ session: FileSession, recoverDraft: Bool = false) async {
        await session.start(recoverDraft: recoverDraft) {
            try await store.fileWriter(cid, path: path, for: session)
        }
    }
}
