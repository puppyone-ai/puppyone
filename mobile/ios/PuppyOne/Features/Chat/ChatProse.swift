import SwiftUI

extension EnvironmentValues {
    /// Opt in only below TurnView.answer. Files and Markdown previews share MarkdownView.
    @Entry var chatAnswer = false
}

enum ChatTypesetting {
    static func title(in blocks: [MdBlockInfo]) -> String? {
        guard case .paragraph(let spans, 0, 0) = blocks.first, let first = spans.first,
              first.kind == .text, !first.strike, !first.italic, first.text.hasPrefix("《"), first.text.hasSuffix("》"),
              (3...40).contains(first.text.count), !first.text.dropLast().contains("》"),
              spans.count == 1 || spans[1].isBreak else { return nil }
        return first.text
    }

    static func gap(before i: Int, in blocks: [MdBlockInfo], story: Bool) -> CGFloat {
        guard i > 0 else { return 0 }
        if case .heading = blocks[i] {
            if case .rule = blocks[i - 1] { return 14 }
            return 24
        }
        if case .heading = blocks[i - 1] { return 8 }
        if case .listItem = blocks[i], case .listItem = blocks[i - 1] { return 8 }
        if story { return i == 1 ? 10 : 15 }
        return 12
    }

    /// Keep a short result after inline code together across emphasis boundaries.
    /// Limit this to a closing clause, leaving long explanations free to wrap.
    static func keepingResultTogether(_ spans: [MdSpanInfo]) -> [MdSpanInfo] {
        guard let code = spans.lastIndex(where: { $0.kind == .code }) else { return spans }
        let tail = spans.suffix(from: code + 1)
        guard let start = tail.first?.text.first, "，：".contains(start),
              tail.count <= 5, tail.allSatisfy({ $0.kind == .text && $0.mathDisplay == nil && $0.text.utf8.count <= 48 }),
              (2...10).contains(tail.map(\.text).joined().dropFirst().count) else { return spans }
        var result = spans
        for i in tail.indices {
            let first = i == code + 1
            let text = first ? spans[i].text.dropFirst() : spans[i].text[...]
            result[i].text = (first ? String(start) : "\u{2060}") + joined(text)
        }
        return result
    }

    static func joined(_ text: some StringProtocol) -> String {
        text.map { $0 == " " ? "\u{00a0}" : String($0) }.joined(separator: "\u{2060}")
    }
}

private extension MdSpanInfo {
    var isBreak: Bool { kind == .softBreak || kind == .hardBreak }
}

struct ChatProse: View {
    let spans: [MdSpanInfo]
    var title: String?
    var story = false

    var body: some View {
        let lines = Self.lines(in: spans, afterTitle: title != nil)
        VStack(alignment: .leading, spacing: 10) {
            if let title {
                Text(title).font(PO.title).padding(.leading, -9)
            }
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                switch line {
                case .text(let content):
                    Text(attributed(ChatTypesetting.keepingResultTogether(content), baseFont: PO.text, answer: true))
                        .font(PO.text)
                        .lineSpacing(story ? 6 : 5)
                case .formula(let math):
                    ViewThatFits(in: .horizontal) {
                        Text(math).fixedSize()
                        ScrollView(.horizontal) { Text(math).fixedSize() }
                    }
                    .font(.system(.title3, design: .serif))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 4)
                }
            }
        }
        .textSelection(.disabled)
    }

    enum Line {
        case text([MdSpanInfo])
        case formula(AttributedString)
    }

    /// A display can sit between soft breaks inside one paragraph or list item.
    static func lines(in spans: [MdSpanInfo], afterTitle: Bool) -> [Line] {
        var result: [Line] = []
        var prose: [MdSpanInfo] = []
        for span in spans.dropFirst(afterTitle ? 1 : 0) {
            if span.mathDisplay == true, let math = ChatMath.render(span) {
                if prose.last?.isBreak == true { prose.removeLast() }
                if !prose.isEmpty { result.append(.text(prose)) }
                result.append(.formula(math))
                prose.removeAll(keepingCapacity: true)
            } else if !prose.isEmpty || !span.isBreak {
                prose.append(span)
            }
        }
        if !prose.isEmpty { result.append(.text(prose)) }
        return result
    }
}
