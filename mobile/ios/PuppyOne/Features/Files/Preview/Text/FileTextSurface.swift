import SwiftUI
import UIKit

/// UIKit owns marked text. Do not replace it or publish intermediate phonetic
/// spellings. FileSession owns undo for both typed edits and format commands.
final class FileTextView: UITextView {
    override var undoManager: UndoManager? { nil }
    var endedComposition: (() -> Void)?

    override func unmarkText() {
        super.unmarkText()
        endedComposition?()
    }
}

struct FileTextSurface: UIViewRepresentable {
    let session: FileSession

    func makeCoordinator() -> Coordinator { Coordinator(session) }

    func makeUIView(context: Context) -> FileTextView {
        let view = FileTextView()
        view.delegate = context.coordinator
        view.backgroundColor = .clear
        view.isSelectable = true
        view.adjustsFontForContentSizeCategory = true
        view.keyboardDismissMode = .interactive
        view.alwaysBounceVertical = true
        view.textContainerInset = UIEdgeInsets(top: 12, left: 17, bottom: 44, right: 17)
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.autocorrectionType = .no
        view.spellCheckingType = .no
        view.accessibilityIdentifier = "file-text"
        view.endedComposition = { [weak view, weak coordinator = context.coordinator] in
            guard let view, coordinator?.session.composing == true else { return }
            coordinator?.textViewDidChange(view)
        }
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tap(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        view.addGestureRecognizer(tap)
        return view
    }

    func updateUIView(_ view: FileTextView, context: Context) {
        let serial = session.serial
        let editable = session.editing && session.conflict == nil
        let coordinator = context.coordinator
        if coordinator.hideKeyboard != session.hideKeyboard {
            coordinator.hideKeyboard = session.hideKeyboard
            view.resignFirstResponder()
        }
        guard view.markedTextRange == nil, !coordinator.updating else { return }
        if coordinator.serial != serial || view.isEditable != editable {
            let initial = coordinator.serial == nil
            let offset = initial ? session.offset : view.contentOffset
            coordinator.updating = true
            view.isEditable = editable
            coordinator.draw(view)
            view.layoutIfNeeded()
            view.setContentOffset(offset, animated: false)
            if !initial && view.isFirstResponder { view.scrollRangeToVisible(view.selectedRange) }
            coordinator.updating = false
        }
    }

    @MainActor final class Coordinator: NSObject, UITextViewDelegate, UIGestureRecognizerDelegate {
        let session: FileSession
        var serial: Int?
        var hideKeyboard = 0
        var updating = false
        private var proposed: NSRange?

        init(_ session: FileSession) { self.session = session }

        func draw(_ view: UITextView) {
            let attributed = session.markdown?.attributed(editing: view.isEditable) ??
                NSAttributedString(string: session.source, attributes: [
                    .font: UIFont.monospacedSystemFont(ofSize: 15, weight: .regular),
                    .foregroundColor: UIColor.label
                ])
            let selection = session.selection
            let start = min(attributed.length, max(0, selection.location))
            view.textStorage.setAttributedString(attributed)
            view.selectedRange = NSRange(location: start, length: min(selection.length, attributed.length - start))
            if attributed.length == 0 {
                view.typingAttributes = [.font: UIFont.preferredFont(forTextStyle: .body), .foregroundColor: UIColor.label]
            }
            serial = session.serial
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            if !updating { session.offset = scrollView.contentOffset }
        }

        func textViewDidBeginEditing(_ view: UITextView) { session.textFocused = true }
        func textViewDidEndEditing(_ view: UITextView) {
            session.textFocused = false
            session.checkpoint()
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool { true }

        @objc func tap(_ tap: UITapGestureRecognizer) {
            guard let view = tap.view as? UITextView, view.isEditable, view.markedTextRange == nil,
                  let pos = view.closestPosition(to: tap.location(in: view)) else { return }
            let index = view.offset(from: view.beginningOfDocument, to: pos)
            if let updated = session.markdown?.task(at: index) { session.change(updated) }
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            guard !updating, view.markedTextRange == nil, !session.composing, serial == session.serial else { return }
            session.selection = view.selectedRange
        }

        func textView(_ view: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard !updating, view.isEditable else { return false }
            if view.markedTextRange != nil { return true }
            if let markdown = session.markdown, markdown.sourceRange(range, deleting: text.isEmpty) == nil {
                session.message = "Keep read-only blocks and formatting boundaries intact."
                return false
            }
            proposed = range
            return true
        }

        func textViewDidChange(_ view: UITextView) {
            guard !updating, session.editing, !session.revoked else { return }
            if view.markedTextRange != nil {
                session.composing = true
                return
            }
            updating = true
            defer {
                proposed = nil
                updating = false
            }
            session.composing = false
            let text = view.text ?? ""
            let selected = view.selectedRange
            if let md = session.markdown {
                if md.display.utf8.elementsEqual(text.utf8) { return }
                let edit = VisibleEdit.between(md.display, text, proposed: proposed)
                if let next = md.replacing(edit.range, with: edit.input) {
                    session.change(next, selection: selected)
                    if edit.input == "\n", let display = session.markdown?.display {
                        let extra = max(0, display.utf16.count - text.utf16.count)
                        session.selection = NSRange(location: selected.location + extra, length: 0)
                    }
                } else {
                    session.message = "This part of the document is read-only."
                }
                draw(view)
            } else {
                let normalized = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
                session.change(normalized, selection: selected)
                if !session.source.utf8.elementsEqual(text.utf8) { draw(view) }
                serial = session.serial
            }
            view.scrollRangeToVisible(view.selectedRange)
        }
    }
}
