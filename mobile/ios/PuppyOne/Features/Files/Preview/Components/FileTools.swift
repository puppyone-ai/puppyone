import SwiftUI

struct FileTools<Actions: View>: View {
    let session: FileSession
    @ViewBuilder var actions: () -> Actions
    @State private var link = ""
    @State private var linking = false
    @State private var selection = NSRange(location: 0, length: 0)

    var body: some View {
        Menu {
            if session.editing && session.conflict == nil {
                Section {
                    if session.canUndo || session.canRedo {
                        tool("Undo", "arrow.uturn.backward") { session.undo() }
                            .disabled(!session.canUndo).keyboardShortcut("z", modifiers: .command)
                        tool("Redo", "arrow.uturn.forward") { session.undo(true) }
                            .disabled(!session.canRedo).keyboardShortcut("z", modifiers: [.command, .shift])
                    }
                    if session.markdown != nil {
                        Menu("Format", systemImage: "textformat") {
                            tool("Heading", "textformat.size") { format(.heading) }
                            tool("Bold", "bold") { format(.strong) }.keyboardShortcut("b", modifiers: .command)
                            tool("Italic", "italic") { format(.emphasis) }.keyboardShortcut("i", modifiers: .command)
                            tool("Checklist", "checklist") { format(.task) }
                            tool("List", "list.bullet") { format(.bullet) }
                            tool("Numbered list", "list.number") { format(.number) }
                            tool("Quote", "text.quote") { format(.quote) }
                            tool("Link", "link") { editLink() }
                        }
                    } else if let table = session.table {
                        tool("Add row", "plus") { session.change(table.addingRow()) }
                        tool("Add column", "plus") { session.change(table.addingColumn()) }
                    }
                }
                .disabled(session.composing)
            }
            actions()
        } label: {
            Label("More", systemImage: "ellipsis")
        }
        .accessibilityIdentifier("file-more")
        .alert("Link", isPresented: $linking) {
            TextField("https://", text: $link).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
            Button("Apply") { format(.link, value: link) }.disabled(!MarkdownDocument.validLink(link))
            if session.markdown?.spans.contains(where: { $0.mark.kind == .link && $0.visible == selection }) == true {
                Button("Remove link", role: .destructive) { format(.link) }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func tool(_ name: LocalizedStringKey, _ icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Label { Text(name) } icon: { Image(systemName: icon) } }
    }

    private func editLink() {
        selection = session.selection
        guard selection.length > 0 else {
            session.message = "Select the text for your link first."
            return
        }
        link = session.markdown?.spans.first { $0.mark.kind == .link && $0.visible == selection }?.mark.value ?? "https://"
        linking = true
    }

    private func format(_ kind: MarkKind, value: String = "") {
        let range = kind == .link ? selection : session.selection
        guard let md = session.markdown, let source = md.formatting(kind, selection: range, value: value) else {
            session.message = "Select editable text in one paragraph."
            return
        }
        session.change(source, selection: range)
        if let updated = session.markdown {
            let delta = updated.display.utf16.count - md.display.utf16.count
            session.selection = NSRange(location: max(0, range.location + delta), length: range.length)
        }
    }
}
