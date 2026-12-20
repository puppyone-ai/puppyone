import SwiftUI

struct FileTools: View {
    let session: FileSession
    @State private var link = ""
    @State private var linking = false
    @State private var selection = NSRange(location: 0, length: 0)

    var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 0) {
                    tool("Undo", "arrow.uturn.backward") { session.undo() }
                        .disabled(!session.canUndo).keyboardShortcut("z", modifiers: .command)
                    tool("Redo", "arrow.uturn.forward") { session.undo(true) }
                        .disabled(!session.canRedo).keyboardShortcut("z", modifiers: [.command, .shift])
                    if session.markdown != nil {
                        tool("Heading", "textformat.size") { format(.heading) }
                        tool("Bold", "bold") { format(.strong) }.keyboardShortcut("b", modifiers: .command)
                        tool("Italic", "italic") { format(.emphasis) }.keyboardShortcut("i", modifiers: .command)
                        tool("Checklist", "checklist") { format(.task) }
                        tool("List", "list.bullet") { format(.bullet) }
                        tool("Numbered list", "list.number") { format(.number) }
                        tool("Quote", "text.quote") { format(.quote) }
                        tool("Link", "link") {
                            selection = session.selection
                            guard selection.length > 0 else {
                                session.message = "Select the text for your link first."
                                return
                            }
                            link = session.markdown?.spans.first { $0.mark.kind == .link && $0.visible == selection }?.mark.value ?? "https://"
                            linking = true
                        }
                    } else if let table = session.table {
                        Button { session.change(table.addingRow()) } label: { Label("Add row", systemImage: "plus") }
                            .padding(.horizontal, 10)
                        Button { session.change(table.addingColumn()) } label: { Label("Add column", systemImage: "plus") }
                            .padding(.horizontal, 10)
                    }
                }
                .disabled(session.composing)
            }
            if session.table == nil {
                tool("Hide keyboard", "keyboard.chevron.compact.down") { session.hideKeyboard += 1 }
            }
        }
        .padding(.horizontal, 6)
        .foregroundStyle(PO.ink)
        .background(.bar)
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
        Button(action: action) {
            Image(systemName: icon).frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .accessibilityLabel(Text(name))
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
