import SwiftUI

/// One multiline keyboard editor for the selected cell. Marked text stays
/// inside UIKit until composition finishes, including on dictation and paste.
struct CellEditor: UIViewRepresentable {
    let session: FileSession
    let index: IndexPath

    func makeCoordinator() -> Coordinator { Coordinator(session, index) }

    func makeUIView(context: Context) -> FileTextView {
        let view = FileTextView()
        view.delegate = context.coordinator
        view.font = UIFont.preferredFont(forTextStyle: .body)
        view.autocorrectionType = .no
        view.autocapitalizationType = .none
        view.smartDashesType = .no
        view.smartQuotesType = .no
        view.accessibilityIdentifier = "file-cell-value"
        view.accessibilityLabel = String(localized: "Cell value")
        view.endedComposition = { [weak view, weak coordinator = context.coordinator] in
            if let view, coordinator?.session.composing == true { coordinator?.textViewDidChange(view) }
        }
        Task { @MainActor [weak view] in
            if let view, view.window != nil { view.becomeFirstResponder() }
        }
        return view
    }

    func updateUIView(_ view: FileTextView, context: Context) {
        guard view.markedTextRange == nil else { return }
        let value = session.table?.value(index.section, index.item) ?? ""
        if !value.utf8.elementsEqual((view.text ?? "").utf8) { view.text = value }
    }

    @MainActor final class Coordinator: NSObject, UITextViewDelegate {
        let session: FileSession
        let index: IndexPath

        init(_ session: FileSession, _ index: IndexPath) {
            self.session = session
            self.index = index
        }

        func textViewDidEndEditing(_ view: UITextView) { session.checkpoint() }

        func textViewDidChange(_ view: UITextView) {
            session.composing = view.markedTextRange != nil
            guard !session.composing, let table = session.table else { return }
            let old = table.value(index.section, index.item)
            if !old.utf8.elementsEqual(view.text.utf8),
               let source = table.replacing(index.section, index.item, with: view.text) {
                session.change(source)
            }
            let accepted = session.table?.value(index.section, index.item) ?? ""
            if !accepted.utf8.elementsEqual(view.text.utf8) { view.text = accepted }
        }
    }
}
