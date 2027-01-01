import Foundation
import CoreGraphics
import Observation

/// No view owns a network handle. The app supplies a freshly authorized writer
/// when a permitted file opens or an uncertain receipt needs checking.
struct FileWriter {
    let base: String
    let maxBytes: UInt64
    let submit: @MainActor (String, String) async throws -> FileSaveResult
}

enum FileUpdate {
    case writable(FileWriter)
    case readOnly(MobileFilePreview)
}

@MainActor @Observable
final class FileSession {
    private struct Frame {
        let text: String
        var selection: NSRange
    }

    let id: FileIdentity
    let drafts: DraftStore
    private(set) var content: FileContent?
    private(set) var kind: FileEditorKind = .preview
    private(set) var readOnly: String?
    private(set) var source = ""
    private(set) var markdown: MarkdownDocument?
    private(set) var table: DelimitedFile?
    private(set) var serial = 0
    private(set) var dirty = false
    private(set) var editing = false
    private(set) var busy = false
    private(set) var saving = false
    private(set) var revoked = false
    private(set) var conflict: String?
    private(set) var uncertain = false
    private(set) var recoverable = false
    private(set) var draftError = false
    var message: String?
    var selection = NSRange(location: 0, length: 0)
    @ObservationIgnored var offset = CGPoint.zero
    var composing = false {
        didSet {
            if oldValue && !composing { autosave.changed(self) }
        }
    }
    @ObservationIgnored let autosave = FileAutosave()
    var textFocused = false
    var hideKeyboard = 0
    private var undoFrames = [Frame]()
    private var redoFrames = [Frame]()
    private var base = ""
    private var fingerprint = ""
    private var pending: String?
    private var writer: FileWriter?
    private var maxBytes: UInt64 = 0
    // A re-open after an uncertain save may shrink the budget while the
    // user has already typed more. Keep that buffer, but never enqueue it.
    private var overBudget = false
    private var recovery: FileDraft?
    @ObservationIgnored private var delayed: Task<Void, Never>?

    init(_ id: FileIdentity, drafts: DraftStore) {
        self.id = id
        self.drafts = drafts
    }

    var canUndo: Bool { !undoFrames.isEmpty && !composing }
    var canRedo: Bool { !redoFrames.isEmpty && !composing }
    var canSave: Bool { editing && dirty && !overBudget && !busy && !saving && !composing && conflict == nil && !uncertain }
    var canEdit: Bool { content != nil && kind != .preview && readOnly == nil && !revoked }
    var format: String { String(describing: kind) }
    var hasPendingChanges: Bool { dirty || saving || uncertain || conflict != nil }
    var needsWriter: Bool { canEdit && !editing && !recoverable }
    var followsChanges: Bool {
        !revoked && kind != .preview && !recoverable && conflict == nil && (editing || readOnly != nil)
    }

    /// Network reads never lock the editor. A keystroke, an undo or a new
    /// composition during the read makes this result unusable, even if the
    /// new text has already been saved by the time the read completes.
    func refresh(_ read: () async throws -> FileUpdate) async throws -> Bool {
        var available: Bool {
            followsChanges && !busy && !composing && !hasPendingChanges && !Task.isCancelled
        }
        guard available else { return false }
        let version = serial
        let update = try await read()
        guard available, serial == version else { return false }
        let text: String
        switch update {
        case .writable(let next):
            guard editing, canEdit else { return false }
            // Even identical text might have a new revision or line endings.
            adopt(next)
            text = next.base
        case .readOnly(let preview):
            guard case .text(let value, _, _) = preview.content, preview.editor == kind,
                  !editing || preview.readOnlyReason != nil else { return false }
            maxBytes = preview.maxBytes
            readOnly = preview.readOnlyReason ?? readOnly
            text = value
        }
        if !base.utf8.elementsEqual(text.utf8) {
            resetBase(text)
            message = nil
        }
        if !canEdit {
            writer = nil
            editing = false
        }
        return true
    }

    func load(_ read: () async throws -> MobileFilePreview) async throws {
        guard !revoked, !editing, !busy else { return }
        busy = true
        defer { busy = false }
        let preview = try await read()
        guard !revoked, !Task.isCancelled else { return }
        content = preview.content
        markdown = nil
        table = nil
        kind = preview.editor
        maxBytes = preview.maxBytes
        readOnly = preview.readOnlyReason
        recovery = nil
        recoverable = false
        message = nil
        guard case .text(let text, _, _) = preview.content else { return }
        resetBase(text)
        guard canEdit else { return }
        do {
            if let draft = try drafts.read(id) {
                guard draft.format == format else { throw CocoaError(.fileReadCorruptFile) }
                if draft.source.utf8.elementsEqual(text.utf8) {
                    try drafts.remove(id)
                } else {
                    recovery = draft
                    recoverable = draft.autosave != true
                }
            }
        } catch {
            readOnly = "Couldn’t verify your local draft. Reopen this file after unlocking your phone."
        }
    }

    private func adopt(_ next: FileWriter) {
        writer = next
        let limit = next.maxBytes
        if limit < maxBytes {
            undoFrames.removeAll { UInt64($0.text.utf8.count) > limit }
            redoFrames.removeAll { UInt64($0.text.utf8.count) > limit }
        }
        maxBytes = limit
        overBudget = UInt64(source.utf8.count) > limit
    }

    private func accepts(_ text: String) -> Bool {
        UInt64(text.utf8.count) <= maxBytes && !text.utf8.contains(0) && !text.utf8.contains(13)
    }

    private func resetBase(_ text: String) {
        base = text
        fingerprint = FileIdentity.digest(text)
        if case .text(_, let type, let language) = content {
            content = .text(text: text, kind: type, language: language)
        }
        let valid = project(text)
        if !valid, readOnly == nil { readOnly = "This file is too complex or has unsupported formatting. Preview only." }
        dirty = false
        undoFrames.removeAll()
        redoFrames.removeAll()
    }

    @discardableResult private func project(_ text: String, shortening: Bool = false) -> Bool {
        source = text
        serial += 1
        markdown = nil
        table = nil
        overBudget = UInt64(text.utf8.count) > maxBytes
        guard !overBudget || shortening else { return false }
        switch kind {
        case .markdown:
            let model = MarkdownDocument(text)
            guard model.safe else { return false }
            markdown = model
        case .csv, .tsv:
            table = DelimitedFile(text, tab: kind == .tsv)
            return table != nil
        default: break
        }
        return true
    }

    func start(recoverDraft: Bool = false, _ open: () async throws -> FileWriter) async {
        guard canEdit, !busy, !editing, !recoverable || recoverDraft else { return }
        busy = true
        defer {
            busy = false
            if editing { autosave.resume(self) }
        }
        do {
            let next = try await open()
            guard !revoked, !Task.isCancelled else { return }
            adopt(next)
            let changed = !base.utf8.elementsEqual(next.base.utf8)
            if changed { resetBase(next.base) }
            guard canEdit else {
                writer = nil
                return
            }
            editing = true
            message = changed ? "The file changed. You’re editing the latest version." : nil
            if let draft = recovery {
                recovery = nil
                recoverable = false
                guard !draft.source.utf8.elementsEqual(base.utf8) else {
                    try drafts.remove(id)
                    return
                }
                if fingerprint != draft.base && fingerprint != draft.pending {
                    conflict = base
                    fingerprint = draft.base
                }
                selection = NSRange(location: max(0, min(draft.cursor, draft.source.utf16.count)), length: 0)
                if !project(draft.source) || !accepts(draft.source) { conflict = base }
                dirty = true
                serial = max(serial, draft.serial + 1)
                flush()
            }
        } catch {
            guard !Task.isCancelled, !revoked else { return }
            message = Self.errorText(error)
        }
    }

    func change(_ next: String, selection after: NSRange? = nil) {
        guard editing, !revoked, conflict == nil, !composing, !source.utf8.elementsEqual(next.utf8) else { return }
        let previous = Frame(text: source, selection: selection)
        let shortening = overBudget && next.utf8.count < source.utf8.count
        guard (shortening || UInt64(next.utf8.count) <= maxBytes),
              !next.utf8.contains(0), !next.utf8.contains(13),
              project(next, shortening: shortening) else {
            if !source.utf8.elementsEqual(previous.text.utf8) { project(previous.text, shortening: shortening) }
            message = "That change would exceed the editor limits or break the file’s formatting."
            return
        }
        if !shortening { undoFrames.append(previous) }
        let count = min(80, 4_194_304 / max(1, previous.text.utf8.count))
        if undoFrames.count > count { undoFrames.removeFirst(undoFrames.count - count) }
        redoFrames.removeAll()
        if let after { selection = after }
        changed()
    }

    func undo(_ redo: Bool = false) {
        guard editing, !composing, conflict == nil, redo ? canRedo : canUndo else { return }
        let current = Frame(text: source, selection: selection)
        let frame = redo ? redoFrames.removeLast() : undoFrames.removeLast()
        if !overBudget {
            if redo { undoFrames.append(current) } else { redoFrames.append(current) }
        }
        project(frame.text)
        selection = frame.selection
        changed()
    }

    private func changed() {
        dirty = !source.utf8.elementsEqual(base.utf8)
        if !uncertain { message = budgetWarning }
        autosave.changed(self)
        delayed?.cancel()
        delayed = Task { [weak self] in
            do { try await Task.sleep(for: .milliseconds(360)) } catch { return }
            self?.flush()
        }
    }

    /// Save the draft synchronously before a navigation or lifecycle transition.
    func checkpoint() {
        flush()
        autosave.expedite(self)
    }

    func flush() {
        delayed?.cancel()
        delayed = nil
        guard editing, !revoked else { return }
        do {
            if dirty || pending != nil || conflict != nil {
                let draft = FileDraft(version: 1, identity: id, base: fingerprint, pending: pending, source: source,
                                      format: format, serial: serial, date: Date(), cursor: selection.location, autosave: true)
                try drafts.write(draft)
            } else { try drafts.remove(id) }
            draftError = false
        } catch { draftError = true }
    }

    func save() async {
        guard canSave, let writer else { return }
        let submitted = source
        saving = true
        pending = FileIdentity.digest(submitted)
        flush()
        defer {
            saving = false
            autosave.resume(self)
        }
        do {
            let result = try await writer.submit(base, submitted)
            guard !revoked else { return }
            pending = nil
            switch result {
            case .saved(let text):
                if text.utf8.elementsEqual(submitted.utf8) { acknowledge(text) }
                else { conflict = text }
            case .conflict(let current): conflict = current
            }
        } catch {
            guard !revoked else { return }
            uncertain = true
            message = Self.errorText(error)
        }
        flush()
    }

    private var budgetWarning: String? {
        overBudget ? "The file limit changed. Shorten this draft to resume saving." : nil
    }

    func reconcile(_ open: () async throws -> FileWriter) async {
        guard uncertain, !busy, !revoked, !saving else { return }
        busy = true
        defer {
            busy = false
            autosave.resume(self)
        }
        do {
            let fresh = try await open()
            guard !revoked else { return }
            adopt(fresh)
            let digest = FileIdentity.digest(fresh.base)
            let confirmed = digest == pending || fresh.base.utf8.elementsEqual(source.utf8)
            uncertain = false
            pending = nil
            message = nil
            if confirmed { acknowledge(fresh.base) }
            else if digest != fingerprint { conflict = fresh.base }
            else { dirty = !source.utf8.elementsEqual(base.utf8) }
            if conflict == nil { message = budgetWarning }
            flush()
        } catch {
            if !revoked { message = Self.errorText(error) }
        }
    }

    private func acknowledge(_ saved: String) {
        // Acknowledgement advances only the document revision. Re-projecting
        // would replace marked text, move the caret and clear undo on every pause.
        base = saved
        fingerprint = FileIdentity.digest(saved)
        if case .text(_, let type, let language) = content {
            content = .text(text: saved, kind: type, language: language)
        }
        dirty = !source.utf8.elementsEqual(saved.utf8)
        message = nil
    }

    func discard() {
        guard !revoked, !saving, !busy else { return }
        resetBase(conflict ?? base)
        finish()
    }

    private func finish() {
        autosave.cancel()
        delayed?.cancel()
        writer = nil
        conflict = nil
        recovery = nil
        recoverable = false
        uncertain = false
        pending = nil
        editing = false
        composing = false
        message = nil
        do {
            try drafts.remove(id)
            draftError = false
        } catch { draftError = true }
    }

    func revoke() {
        revoked = true
        content = nil
        kind = .preview
        resetBase("")
        finish()
    }

    static func errorText(_ error: Error) -> String {
        if case MobileError.Failed(let reason) = error { return reason }
        return error.localizedDescription
    }
}
