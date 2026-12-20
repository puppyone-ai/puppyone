import PDFKit
import SwiftUI

/// A file: Markdown reads, web pages render, images and PDFs show, code shows its lines.
struct CoreFileView: View {
    @Environment(AppStore.self) private var store
    var cid: String
    var path: [String]
    @State private var uncachedContent: FileContent?
    @State private var error: String?
    private var files: WorkspaceFiles { store.workspace(cid).files }

    var body: some View {
        let state = files.state ?? .closed
        let visible = files.cache.file(cid, path) ?? uncachedContent
        Group {
            if state != .ready {
                ScrollView { FilesWaiting(cid: cid, name: store.directory.computer(cid)?.name ?? "") }
            } else if let visible {
                view(visible)
                    .safeAreaInset(edge: .top) {
                        if let error { CachedReadWarning(error: error) { await load() } }
                    }
            } else if let error {
                ScrollView { Notice(title: "Couldn’t open this file", text: error, retry: { Task { await load() } }) }
            } else {
                Ring().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PO.canvas)
        .overlay(alignment: .bottomTrailing) {
            if state == .ready, visible != nil { EditWithAI(cid: cid, path: path) }
        }
        .task(id: state) {
            switch state {
            case .ready: await load()
            case .closed: files.open()
            default: break
            }
        }
        .navigationTitle(path.last ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if state == .ready, case .text(let text, _, _) = visible {
                        ShareLink(item: text) { Label("Share", systemImage: "square.and.arrow.up") }
                    }
                    Button { store.navigator.path.append(.folder(cid, Array(path.dropLast()))) } label: { Label("Show in Folder", systemImage: "folder") }
                        .disabled(path.count < 2)
                } label: { Image(systemName: "ellipsis") }
            }
        }
    }

    @ViewBuilder private func view(_ content: FileContent) -> some View {
        switch content {
        case .text(let text, let kind, _):
            switch kind {
            case "markdown":
                // Reading width and air: desktop's document look.
                ScrollView {
                    MarkdownView(blocks: parseMarkdown(text: text))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 24)
                }
                .rememberingScroll(for: .file(cid, path), in: files, navigator: store.navigator)
            case "html":
                WebPage(html: text).id(text)
            default:
                CodeLines(text: text)
                    .rememberingScroll(for: .file(cid, path), in: files, navigator: store.navigator)
            }
        case .bytes(let bytes, _, let kind):
            if kind == "pdf" {
                PDFPage(data: bytes).id(bytes)
            } else if let image = UIImage(data: bytes) {
                ScrollView([.vertical, .horizontal]) { Image(uiImage: image).resizable().scaledToFit().containerRelativeFrame(.horizontal) }
            } else {
                noPreview(kind)
            }
        case .noPreview(let kind):
            noPreview(kind)
        }
    }

    private func noPreview(_ kind: String) -> some View {
        NoPreview(name: path.last ?? "", kind: kind)
    }

    private func load() async {
        guard store.capabilities.remoteFiles else { return }
        let cache = files.cache
        do {
            let fresh = try await files.preview(path)
            guard !Task.isCancelled, cache === files.cache else { return }
            uncachedContent = fresh.fitsTabCache ? nil : fresh
            error = nil
        } catch {
            guard !Task.isCancelled, cache === files.cache else { return }
            self.error = (error as? MobileError).map(\.text) ?? error.localizedDescription
        }
    }
}

/// Code and plain text, numbered; long files draw lazily.
private struct CodeLines: View {
    var text: String
    var body: some View {
        let lines = text.components(separatedBy: "\n")
        let width = CGFloat(String(lines.count).count) * 9 + 6
        ScrollView([.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: 3) {
                ForEach(Array(lines.enumerated()), id: \.offset) { i, l in
                    HStack(alignment: .firstTextBaseline, spacing: 14) {
                        Text("\(i + 1)").foregroundStyle(.tertiary).frame(width: width, alignment: .trailing)
                        Text(l.isEmpty ? " " : l).textSelection(.enabled).fixedSize()
                    }
                }
            }
            .font(.system(.footnote, design: .monospaced))
            .padding(16)
        }
    }
}

private struct PDFPage: UIViewRepresentable {
    var data: Data
    func makeUIView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.document = PDFDocument(data: data)
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {}
}
