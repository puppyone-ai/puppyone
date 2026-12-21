import PDFKit
import SwiftUI

struct PreviewRouter: View {
    let session: FileSession
    let path: [String]

    @ViewBuilder var body: some View {
        switch session.content {
        case nil: ProgressView()
        case .text(let text, let kind, _):
            if session.markdown != nil || (session.kind == .text && session.editing) {
                FileTextSurface(session: session)
            } else if let table = session.table {
                DelimitedTableSurface(session: session, table: table)
            } else {
                switch kind {
                case "markdown":
                    ScrollView {
                        MarkdownView(blocks: parseMarkdown(text: text))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 24)
                    }
                    .rememberingScroll(session.offset) { session.offset = $0 }
                case "html":
                    WebPage(html: text).id(text)
                default:
                    CodeLines(text: text, session: session)
                }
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
}

/// Code and plain text, numbered; long files draw lazily.
private struct CodeLines: View {
    var text: String
    let session: FileSession
    @State private var position = ScrollPosition(edge: .top)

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
        .scrollPosition($position)
        .onAppear { position.scrollTo(point: session.offset) }
        .onScrollGeometryChange(for: CGPoint.self) { $0.visibleRect.origin } action: { _, point in
            session.offset = point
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
