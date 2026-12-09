import SwiftUI

/// Renders core's parsed Markdown AST (`[MdBlockInfo]` from `mobile/bridge/src/markdown.rs`)
/// natively in SwiftUI — headings, paragraphs, nested/task lists, fenced code blocks,
/// aligned GFM tables, blockquotes, horizontal rules, footnotes, and inline styles, links,
/// inline code, and file references. No Markdown parsing happens in Swift.
struct MarkdownView: View {
    var blocks: [MdBlockInfo]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func blockView(_ block: MdBlockInfo) -> some View {
        switch block {
        case .heading(let level, let spans, let quoteDepth):
            quoted(depth: quoteDepth, indent: 0) {
                Text(attributed(spans, baseFont: headingFont(level)))
                    .font(headingFont(level))
                    .textSelection(.enabled)
                    .padding(.top, level <= 2 ? 6 : 2)
            }

        case .paragraph(let spans, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                Text(attributed(spans, baseFont: .body))
                    .font(.body)
                    .foregroundStyle(quoteDepth > 0 ? .secondary : .primary)
                    .textSelection(.enabled)
            }

        case .listItem(let orderedIndex, let depth, let task, let spans, let quoteDepth):
            quoted(depth: quoteDepth, indent: depth) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    listMarker(orderedIndex: orderedIndex, depth: depth, task: task)
                    Text(attributed(spans, baseFont: .body))
                        .font(.body)
                        .foregroundStyle(quoteDepth > 0 ? .secondary : .primary)
                        .textSelection(.enabled)
                }
            }

        case .code(let language, let text, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                VStack(alignment: .leading, spacing: 0) {
                    if !language.isEmpty {
                        Text(language)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 12)
                            .padding(.top, 8)
                            .padding(.bottom, 4)
                    }
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(text)
                            .font(.system(.subheadline, design: .monospaced))
                            .textSelection(.enabled)
                            .padding(.horizontal, 14)
                            .padding(.vertical, language.isEmpty ? 12 : 8)
                            .padding(.bottom, language.isEmpty ? 0 : 4)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemFill).opacity(0.7)))
            }

        case .table(let align, let head, let rows, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                MarkdownTableView(align: align, head: head, rows: rows)
            }

        case .rule(let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                Divider().padding(.vertical, 4)
            }

        case .footnote(let number, let spans):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("\(number).").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                Text(attributed(spans, baseFont: .footnote))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
        }
    }

    @ViewBuilder
    private func quoted<Content: View>(depth: UInt32, indent: UInt32, @ViewBuilder content: () -> Content) -> some View {
        let leadingPad = CGFloat(indent) * 18
        if depth > 0 {
            HStack(alignment: .top, spacing: 10) {
                ForEach(0..<Int(depth), id: \.self) { _ in
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(Color.secondary.opacity(0.35))
                        .frame(width: 3)
                }
                content()
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.leading, leadingPad)
        } else {
            content()
                .padding(.leading, leadingPad)
        }
    }

    @ViewBuilder
    private func listMarker(orderedIndex: UInt64?, depth: UInt32, task: Bool?) -> some View {
        if let done = task {
            Image(systemName: done ? "checkmark.square.fill" : "square")
                .font(.subheadline)
                .foregroundStyle(done ? Color.accentColor : .secondary)
        } else if let idx = orderedIndex {
            Text("\(idx).")
                .font(.body.monospacedDigit())
                .foregroundStyle(.secondary)
        } else {
            Text(depth == 0 ? "•" : depth == 1 ? "◦" : "▪")
                .foregroundStyle(.secondary)
        }
    }

    private func headingFont(_ level: UInt8) -> Font {
        switch level {
        case 1: .title2.weight(.bold)
        case 2: .title3.weight(.semibold)
        case 3: .headline
        default: .subheadline.weight(.semibold)
        }
    }
}

private struct MarkdownTableView: View {
    var align: [MdAlign]
    var head: [MdCellInfo]
    var rows: [MdTableRowInfo]

    var body: some View {
        let colCount = max(head.count, rows.map(\.cells.count).max() ?? 0)
        if colCount > 0 {
            ScrollView(.horizontal, showsIndicators: true) {
                Grid(alignment: .leading, horizontalSpacing: 0, verticalSpacing: 0) {
                    if !head.isEmpty {
                        GridRow {
                            ForEach(0..<colCount, id: \.self) { col in
                                let cell = col < head.count ? head[col] : MdCellInfo(spans: [])
                                Text(attributed(cell.spans, baseFont: .subheadline.weight(.semibold), forceBold: true))
                                    .font(.subheadline.weight(.semibold))
                                    .multilineTextAlignment(textAlignment(col))
                                    .frame(minWidth: 72, maxWidth: 240, alignment: frameAlignment(col))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 8)
                            }
                        }
                        .background(Color(.secondarySystemFill).opacity(0.8))
                        Divider()
                    }
                    ForEach(Array(rows.enumerated()), id: \.offset) { rIdx, row in
                        GridRow {
                            ForEach(0..<colCount, id: \.self) { col in
                                let cell = col < row.cells.count ? row.cells[col] : MdCellInfo(spans: [])
                                Text(attributed(cell.spans, baseFont: .subheadline))
                                    .font(.subheadline)
                                    .multilineTextAlignment(textAlignment(col))
                                    .frame(minWidth: 72, maxWidth: 240, alignment: frameAlignment(col))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                            }
                        }
                        .background(rIdx % 2 == 1 ? Color(.secondarySystemFill).opacity(0.25) : Color.clear)
                        if rIdx + 1 < rows.count { Divider() }
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color(.separator).opacity(0.5), lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10))
            }
        }
    }

    private func alignAt(_ col: Int) -> MdAlign {
        col < align.count ? align[col] : .none
    }

    private func textAlignment(_ col: Int) -> TextAlignment {
        switch alignAt(col) {
        case .center: .center
        case .right: .trailing
        case .left, .none: .leading
        }
    }

    private func frameAlignment(_ col: Int) -> Alignment {
        switch alignAt(col) {
        case .center: .center
        case .right: .trailing
        case .left, .none: .leading
        }
    }
}

/// Converts core's flattened `[MdSpanInfo]` into a SwiftUI `AttributedString`.
func attributed(_ spans: [MdSpanInfo], baseFont: Font, forceBold: Bool = false) -> AttributedString {
    var result = AttributedString()
    for span in spans {
        switch span.kind {
        case .softBreak:
            result.append(AttributedString(" "))
        case .hardBreak:
            result.append(AttributedString("\n"))
        case .text:
            var chunk = AttributedString(span.text)
            applyStyle(&chunk, span: span, forceBold: forceBold)
            result.append(chunk)
        case .code:
            var chunk = AttributedString(" \(span.text) ")
            chunk.font = .system(.callout, design: .monospaced)
            chunk.backgroundColor = Color(.secondarySystemFill)
            if span.strike { chunk.strikethroughStyle = .single }
            result.append(chunk)
        case .link(let url):
            var chunk = AttributedString(span.text)
            applyStyle(&chunk, span: span, forceBold: forceBold)
            if let parsed = URL(string: url) {
                chunk.link = parsed
            }
            chunk.foregroundColor = Color.accentColor
            chunk.underlineStyle = .single
            result.append(chunk)
        case .fileRef(_, _, _):
            var chunk = AttributedString(" \(span.text) ")
            chunk.font = .system(.callout, design: .monospaced)
            chunk.foregroundColor = Color.accentColor
            chunk.backgroundColor = Color.accentColor.opacity(0.12)
            result.append(chunk)
        case .footnoteRef:
            var chunk = AttributedString("[\(span.text)]")
            chunk.font = .caption2.weight(.semibold)
            chunk.foregroundColor = Color.accentColor
            chunk.baselineOffset = 4
            result.append(chunk)
        }
    }
    return result
}

private func applyStyle(_ chunk: inout AttributedString, span: MdSpanInfo, forceBold: Bool) {
    let bold = span.bold || forceBold
    if bold && span.italic {
        chunk.inlinePresentationIntent = [.stronglyEmphasized, .emphasized]
    } else if bold {
        chunk.inlinePresentationIntent = .stronglyEmphasized
    } else if span.italic {
        chunk.inlinePresentationIntent = .emphasized
    }
    if span.strike {
        chunk.strikethroughStyle = .single
    }
}

#if DEBUG
/// Debug-only verification screen rendering a shared Markdown document through
/// core's `parseMarkdown` for simulator comparison.
struct MarkdownSampleSheet: View {
    static let sample = """
    # PuppyOne Core Architecture

    Desktop and mobile share **one** Rust parser (*pulldown-cmark*), `inline code`, file chips like `core/session/src/lib.rs:15`, and links like [puppyone.ai](https://puppyone.ai).

    > Read-only browsing never wakes a sleeping Cloud Computer.

    ## Crate Layers

    | Crate | Role | Mobile |
    | :--- | :---: | ---: |
    | `po-contracts` | Shared DTOs | Yes |
    | `po-workspace` | Cloud & files | Yes |
    | `po-agent` | CLI adapters | Yes |
    | `po-session` | Chat & Markdown | Yes |

    ## Verification Checklist

    - [x] GFM tables with column alignment
    - [x] Nested & task lists
      - Second-level bullet with `safe_href`
        1. Third-level numbered item
        2. ~~Hand-written parser~~ removed
    - [ ] Physical-device OAuth loopback

    ```rust
    let blocks = parse_markdown(source);
    ```

    ---

    Rendered directly from core AST[^1].

    [^1]: Zero Markdown parsing in Swift or Kotlin.
    """

    var body: some View {
        NavigationStack {
            ScrollView {
                MarkdownView(blocks: parseMarkdown(text: Self.sample))
                    .padding(20)
            }
            .navigationTitle("Core Markdown")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
#endif
