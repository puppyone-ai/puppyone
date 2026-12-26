import SwiftUI
import UIKit

/// Renders core's parsed Markdown AST (`[MdBlockInfo]` from `mobile/bridge/src/markdown.rs`)
/// natively in SwiftUI — headings, paragraphs, nested/task lists, fenced code blocks,
/// aligned GFM tables, blockquotes, horizontal rules, footnotes, and inline styles, links,
/// inline code, and file references. No Markdown parsing happens in Swift.
struct MarkdownView: View {
    var blocks: [MdBlockInfo]
    /// Text can be selected in place. A chat answer says no: long-press opens its menu (with Select Text).
    var selectable = true
    @Environment(\.chatAnswer) private var answer

    var body: some View {
        let title = answer ? ChatTypesetting.title(in: blocks) : nil
        VStack(alignment: .leading, spacing: answer ? 0 : 12) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                blockView(block, title: index == 0 ? title : nil, story: title != nil)
                    .padding(.top, answer ? ChatTypesetting.gap(before: index, in: blocks, story: title != nil) : 0)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func blockView(_ block: MdBlockInfo, title: String?, story: Bool) -> some View {
        switch block {
        case .heading(let level, let spans, let quoteDepth):
            quoted(depth: quoteDepth, indent: 0) {
                Text(attributed(spans, baseFont: headingFont(level), answer: answer))
                    .font(headingFont(level))
                    .foregroundStyle(PO.ink)
                    .selectable(selectable)
                    .padding(.top, answer ? 0 : (level <= 2 ? 6 : 2))
            }

        case .paragraph(let spans, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                prose(spans, title: title, story: story)
                    .foregroundStyle(quoteDepth > 0 ? PO.muted : PO.ink)
            }

        case .listItem(let orderedIndex, let depth, let task, let spans, let quoteDepth):
            quoted(depth: quoteDepth, indent: depth) {
                HStack(alignment: .firstTextBaseline, spacing: answer ? 6 : 8) {
                    listMarker(orderedIndex: orderedIndex, depth: depth, task: task)
                    prose(spans, title: nil, story: false)
                        .foregroundStyle(quoteDepth > 0 ? PO.muted : PO.ink)
                }
            }

        case .code(let language, let text, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                CodeBlock(language: language, text: text, selectable: selectable)
            }

        case .table(let align, let head, let rows, let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                if answer {
                    ChatTable(align: align, head: head, rows: rows)
                } else {
                    MarkdownTableView(align: align, head: head, rows: rows)
                }
            }

        case .rule(let indentDepth, let quoteDepth):
            quoted(depth: quoteDepth, indent: indentDepth) {
                Divider().padding(.vertical, 4)
            }

        case .footnote(let number, let spans):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("\(number).").font(.caption.monospacedDigit()).foregroundStyle(PO.subtle)
                Text(attributed(spans, baseFont: .footnote, answer: answer))
                    .font(.footnote)
                    .foregroundStyle(PO.muted)
                    .selectable(selectable)
            }
        }
    }

    @ViewBuilder
    private func prose(_ spans: [MdSpanInfo], title: String?, story: Bool) -> some View {
        if answer {
            ChatProse(spans: spans, title: title, story: story)
        } else {
            Text(attributed(spans, baseFont: PO.text))
                .font(PO.text).lineSpacing(5)
                .selectable(selectable)
        }
    }

    @ViewBuilder
    private func quoted<Content: View>(depth: UInt32, indent: UInt32, @ViewBuilder content: () -> Content) -> some View {
        let leadingPad = CGFloat(indent) * (answer ? 12 : 18)
        if depth > 0 {
            HStack(alignment: .top, spacing: 10) {
                ForEach(0..<Int(depth), id: \.self) { _ in
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(PO.line)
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
                .font(.system(size: 15))
                .foregroundStyle(done ? PO.ink : PO.subtle)
        } else if let idx = orderedIndex {
            Text("\(idx).")
                .font(PO.text.monospacedDigit())
                .foregroundStyle(PO.subtle)
        } else {
            Text(depth == 0 ? "•" : depth == 1 ? "◦" : "▪")
                .font(PO.text)
                .foregroundStyle(PO.subtle)
        }
    }

    private func headingFont(_ level: UInt8) -> Font {
        if answer { return level == 1 ? .title2.weight(.semibold) : PO.title }
        return switch level {
        case 1: .system(size: 20, weight: .semibold)
        case 2: .system(size: 18, weight: .semibold)
        default: .system(size: 16, weight: .semibold)
        }
    }
}

/// A fenced code block on the control fill, its language above and Copy in the corner.
private struct CodeBlock: View {
    var language: String
    var text: String
    var selectable: Bool
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !language.isEmpty {
                Text(language).font(.system(size: 13)).foregroundStyle(PO.subtle)
                    .padding(.horizontal, 14).padding(.top, 9)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                Text(text)
                    .font(.system(size: 13.5, design: .monospaced)).foregroundStyle(PO.ink)
                    .lineSpacing(4)
                    .selectable(selectable)
                    .padding(.horizontal, 14)
                    .padding(.top, language.isEmpty ? 11 : 6)
                    .padding(.bottom, 11)
                    .padding(.trailing, 30)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PO.control))
        .overlay(alignment: .topTrailing) {
            Button {
                UIPasteboard.general.string = text
                copied = true
                Task {
                    try? await Task.sleep(for: .seconds(1.5))
                    copied = false
                }
            } label: {
                Image(systemName: copied ? "checkmark" : "doc.on.doc").font(.system(size: 14)).foregroundStyle(PO.subtle)
                    .frame(width: 36, height: 36).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(copied ? "Copied" : "Copy Code")
        }
    }
}

extension View {
    /// `textSelection(.enabled)` or `.disabled`, chosen at run time.
    @ViewBuilder func selectable(_ on: Bool) -> some View {
        if on { textSelection(.enabled) } else { textSelection(.disabled) }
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
                        .background(PO.control)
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
                        .background(rIdx % 2 == 1 ? PO.press : Color.clear)
                        if rIdx + 1 < rows.count { Divider() }
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(PO.line, lineWidth: 1))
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
func attributed(_ spans: [MdSpanInfo], baseFont: Font, forceBold: Bool = false, answer: Bool = false) -> AttributedString {
    var result = AttributedString()
    for span in spans {
        switch span.kind {
        case .softBreak:
            result.append(AttributedString(" "))
        case .hardBreak:
            result.append(AttributedString("\n"))
        case .text:
            var chunk = (answer ? ChatMath.render(span) : nil) ?? AttributedString(span.text)
            if answer && span.bold && !forceBold && span.text.count > 24 && span.mathDisplay == nil {
                chunk.font = baseFont.weight(.medium)
                if span.italic { chunk.inlinePresentationIntent = .emphasized }
                if span.strike { chunk.strikethroughStyle = .single }
            } else {
                applyStyle(&chunk, span: span, forceBold: forceBold)
            }
            result.append(chunk)
        case .code:
            let code = answer && span.text.count <= 18 ? ChatTypesetting.joined(span.text) : span.text
            var chunk = AttributedString("\u{2009}\(code)\u{2009}")
            chunk.font = PO.mono
            chunk.backgroundColor = PO.control
            if span.strike { chunk.strikethroughStyle = .single }
            result.append(chunk)
        case .link(let url):
            var chunk = AttributedString(span.text)
            applyStyle(&chunk, span: span, forceBold: forceBold)
            if let parsed = URL(string: url) {
                chunk.link = parsed
            }
            chunk.foregroundColor = PO.ink
            chunk.underlineStyle = Text.LineStyle(pattern: .solid, color: PO.subtle)
            result.append(chunk)
        case .fileRef(_, _, _):
            var chunk = AttributedString("\u{2009}\(span.text)\u{2009}")
            chunk.font = PO.mono
            chunk.foregroundColor = PO.ink
            chunk.backgroundColor = PO.control
            result.append(chunk)
        case .footnoteRef:
            var chunk = AttributedString("[\(span.text)]")
            chunk.font = .caption2.weight(.semibold)
            chunk.foregroundColor = PO.muted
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

    Desktop and mobile share **one** Rust parser (*pulldown-cmark*), `inline code`, file chips like `client/src/lib.rs:15`, and links like [puppyone.ai](https://puppyone.ai).

    > Read-only browsing never wakes a sleeping Cloud Computer.

    ## Crate Layers

    | Crate | Role | Mobile |
    | :--- | :---: | ---: |
    | `po-contracts` | Shared DTOs | Yes |
    | `po-transport` | Auth & protocols | Yes |
    | `po-agent` | CLI adapters | Yes |
    | `po-client` | Chat, Cloud & files | Yes |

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
