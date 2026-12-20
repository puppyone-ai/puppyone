import SwiftUI

struct CoreFileView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(AppStore.self) private var store
    @Environment(\.scenePhase) private var phase
    var cid: String
    var path: [String]
    @State private var session: FileSession?
    @State private var error: String?
    @State private var confirming = false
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
                .task(id: session.needsWriter) {
                    if session.needsWriter { await prepare(session) }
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
            if next != .active { session?.flush() }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(session?.needsDecision == true)
        .toolbar { navigation }
        .confirmationDialog("Save your changes?", isPresented: $confirming) {
            if let session {
                if session.canSave { Button("Save") { save(session, leave: true) } }
                Button("Discard changes", role: .destructive) {
                    session.discard()
                    dismiss()
                }
                Button("Keep editing", role: .cancel) {}
            }
        }
        .confirmationDialog("Discard the draft on this phone?", isPresented: $discardDraft) {
            Button("Discard draft", role: .destructive) { session?.discard() }
        }
        .sheet(isPresented: $comparing) {
            if let session, !session.revoked { FileConflict(session: session) }
        }
    }

    @ToolbarContentBuilder private var navigation: some ToolbarContent {
        if let session, !session.revoked {
            if session.needsDecision {
                ToolbarItem(placement: .topBarLeading) {
                    Button { confirming = true } label: { Label("Back", systemImage: "chevron.backward") }
                        .disabled(session.busy || session.saving || session.composing)
                }
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                if session.saving || session.busy {
                    ProgressView()
                } else if session.conflict != nil {
                    Button("Compare") { comparing = true }
                } else if session.uncertain {
                    Button("Check file") { check(session) }
                } else if session.dirty {
                    Button("Save") { save(session) }.disabled(!session.canSave)
                        .accessibilityIdentifier("file-save")
                } else if session.textFocused {
                    Button { session.hideKeyboard += 1 } label: {
                        Label("Hide keyboard", systemImage: "keyboard.chevron.compact.down")
                    }
                }
                if session.conflict == nil {
                    FileTools(session: session) {
                        if session.textFocused && session.needsDecision {
                            Button("Hide keyboard", systemImage: "keyboard.chevron.compact.down") { session.hideKeyboard += 1 }
                        }
                        if !session.needsDecision {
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
                Label("Save unconfirmed. Check the file after reconnecting.", systemImage: "wifi.exclamationmark")
                if case .failed = store.filesState[cid] {
                    Button("Reconnect") { store.openFiles(cid, again: true) }
                }
            } else if let reason = session.readOnly {
                Label(reason, systemImage: "lock")
            }
            if session.draftError {
                Label("Couldn’t update your local draft.", systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
            }
            if let message = session.message {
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

    private func check(_ session: FileSession) {
        Task {
            await session.reconcile { try await store.fileWriter(cid, path: path, for: session) }
            if session.conflict != nil { comparing = true }
        }
    }

    private func save(_ session: FileSession, leave: Bool = false) {
        Task {
            await session.save()
            if session.conflict != nil { comparing = true }
            else if leave, !session.needsDecision, !session.revoked, store.navigator.path.last == .file(cid, path) {
                dismiss()
            }
        }
    }
}
