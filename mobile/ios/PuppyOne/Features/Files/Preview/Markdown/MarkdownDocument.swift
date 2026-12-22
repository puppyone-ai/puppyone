import Foundation

extension FileMark {
    var raw: NSRange { NSRange(location: Int(start), length: Int(end - start)) }
    var inner: NSRange { NSRange(location: Int(bodyStart), length: Int(bodyEnd - bodyStart)) }
    var inline: Bool { [.strong, .emphasis, .strike, .link].contains(kind) }
    var prefix: Bool { [.bullet, .number, .task, .quote].contains(kind) }
    var locked: Bool { [.locked, .table, .rule, .code, .unsafe].contains(kind) }
}

/// The indices in a UITextView are UTF-16, including during dictation and IME composition.
/// Adjacent runs can share a visible caret while source delimiters lie between them.
struct MarkdownDocument {
    struct Span {
        var mark: FileMark
        var visible: NSRange
    }

    private struct Cut {
        let raw: NSRange
        let replacement: String
        init(_ range: NSRange, _ replacement: String = "") {
            raw = range
            self.replacement = replacement
        }
    }

    let source: String
    let display: String
    let spans: [Span]
    let safe: Bool
    private let left: [Int]
    private let right: [Int]

    init(_ text: String) {
        source = text
        let original = text as NSString
        var cuts = [Cut]()
        let marks = fileMarkup(text: text)
        var valid = true
        for mark in marks {
            let raw = mark.raw
            switch mark.kind {
            case .unsafe: valid = false
            case .bullet: cuts.append(Cut(raw, "• "))
            case .number: cuts.append(Cut(raw, mark.value + ". "))
            case .quote: cuts.append(Cut(raw, "┃ "))
            case .task: cuts.append(Cut(raw, mark.value == " " ? "☐ " : "☑ "))
            case .table:
                let value = Self.table(original.substring(with: raw))
                cuts.append(Cut(raw, value))
            case .code, .literal, .rule:
                if !mark.value.isEmpty { cuts.append(Cut(raw, mark.value)) }
                else if mark.kind == .code {
                    let block = original.substring(with: raw).components(separatedBy: "\n")
                    if let first = block.first, first.hasPrefix("```") || first.hasPrefix("~~~") {
                        let closed = block.count > 1 && block.last!.hasPrefix(first.prefix(3))
                        let lines = block.dropFirst().dropLast(closed ? 1 : 0)
                        cuts.append(Cut(raw, lines.isEmpty ? " " : lines.joined(separator: "\n")))
                    }
                }
            case .locked: break
            default:
                let inner = mark.inner
                if inner.location > raw.location {
                    cuts.append(Cut(NSRange(location: raw.location, length: inner.location - raw.location)))
                }
                if inner.upperBound < raw.upperBound {
                    cuts.append(Cut(NSRange(location: inner.upperBound, length: raw.upperBound - inner.upperBound)))
                }
            }
        }
        var a = [0]
        var b = [0]
        var mapped = Array(repeating: 0, count: original.length + 1)
        let result = NSMutableString(capacity: original.length)
        var index = 0
        func copy(until end: Int) {
            if index == end { return }
            result.append(original.substring(with: NSRange(location: index, length: end - index)))
            while index < end {
                index += 1
                a.append(index)
                b.append(index)
                mapped[index] = a.count - 1
            }
        }
        for cut in cuts.sorted(by: { $0.raw.location < $1.raw.location }) {
            guard cut.raw.location >= index, cut.raw.upperBound <= original.length else {
                valid = false
                break
            }
            copy(until: cut.raw.location)
            let end = cut.raw.upperBound
            if cut.replacement.isEmpty {
                b[b.count - 1] = end
            } else {
                result.append(cut.replacement)
                for _ in cut.replacement.utf16 {
                    a.append(end)
                    b.append(end)
                }
            }
            while index < end {
                index += 1
                mapped[index] = a.count - 1
            }
        }
        copy(until: original.length)
        display = result as String
        left = a
        right = b
        safe = valid
        spans = marks.map { mark in
            let range = mark.inline || mark.kind == .heading ? mark.inner : mark.raw
            let start = mapped[range.location]
            return Span(mark: mark, visible: NSRange(location: start, length: mapped[range.upperBound] - start))
        }
    }

    private static func table(_ text: String) -> String {
        guard case .table(_, let head, let rows, _, _) = parseMarkdown(text: text).first else { return text }
        return ([head] + rows.map(\.cells)).map { cells in
            cells.map { $0.spans.map(\.text).joined() }.joined(separator: "\t")
        }.joined(separator: "\n")
    }

    func task(at index: Int) -> String? {
        guard safe, let span = spans.first(where: { $0.mark.kind == .task && $0.visible.contains(index) }) else { return nil }
        let raw = source as NSString
        let bracket = raw.range(of: "[", options: [], range: span.mark.raw)
        guard bracket.location != NSNotFound else { return nil }
        return raw.replacingCharacters(in: NSRange(location: bracket.location + 1, length: 1),
                                       with: span.mark.value == " " ? "x" : " ")
    }

    // A bridged NSString can accept a half-surrogate range as a Swift range.
    // TextKit offsets still have to land between complete grapheme clusters.
    private func isBoundary(_ offset: Int) -> Bool {
        let string = display as NSString
        return offset == string.length || string.rangeOfComposedCharacterSequence(at: offset).location == offset
    }

    func sourceRange(_ range: NSRange, deleting: Bool = false) -> NSRange? {
        guard safe, range.location >= 0, range.location < right.count,
              range.length >= 0, range.length <= right.count - 1 - range.location,
              isBoundary(range.location), isBoundary(range.upperBound) else { return nil }
        var lo = right[range.location]
        var hi = left[range.upperBound]
        if range.length == 0 {
            // Prefer the styled side when typing at its end, including empty headings.
            if spans.contains(where: { $0.mark.inline && $0.visible.upperBound == range.location }) {
                lo = hi
            }
            hi = lo
        }
        for span in spans {
            let visible = span.visible
            let mark = span.mark
            let intersects = NSIntersectionRange(visible, range).length > 0
            let inside = range.location > visible.location && range.location < visible.upperBound
            if mark.locked {
                if intersects || inside { return nil }
                if range.length > 0 && (range.upperBound == visible.location || range.location == visible.upperBound)
                    && (display as NSString).substring(with: range).contains("\n") { return nil }
            } else if mark.prefix || mark.kind == .literal {
                if intersects && !NSLocationInRange(visible.location, range) { return nil }
                if intersects && range.upperBound < visible.upperBound { return nil }
                if range.length == 0 && inside { return nil }
            } else if mark.inline && intersects {
                let full = range.location <= visible.location && range.upperBound >= visible.upperBound
                let within = range.location >= visible.location && range.upperBound <= visible.upperBound
                if !full && !within { return nil }
                if full && (deleting || !within) {
                    lo = min(lo, mark.raw.location)
                    hi = max(hi, mark.raw.upperBound)
                }
            }
        }
        guard lo <= hi else { return nil }
        return NSRange(location: lo, length: hi - lo)
    }

    func replacing(_ range: NSRange, with input: String) -> String? {
        guard var raw = sourceRange(range, deleting: input.isEmpty) else { return nil }
        let normalized = input.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        var replacement = normalized
        // Whitespace inside a closing emphasis delimiter turns both markers
        // into literal asterisks. Put that space outside the styled run.
        if normalized.first?.isWhitespace == true, let span = spans.last(where: {
            $0.mark.inline && $0.visible.upperBound == range.location && range.length == 0
        }) {
            raw.location = max(Int(span.mark.end), right[range.location])
        }
        if range.length == 0, normalized.last?.isWhitespace == true,
           let leading = spans.first(where: { $0.mark.inline && $0.visible.location == range.location }),
           raw.location == leading.mark.inner.location {
            raw.location = leading.mark.raw.location
        }
        if normalized == "\n", range.length == 0 {
            let line = (display as NSString).lineRange(for: range)
            if let prefix = spans.first(where: { $0.mark.prefix && $0.visible.location == line.location }),
               range.location >= prefix.visible.upperBound {
                switch prefix.mark.kind {
                case .task: replacement += "- [ ] "
                case .number: replacement += "\((Int(prefix.mark.value) ?? 0) + 1). "
                case .quote: replacement += "> "
                default: replacement += "- "
                }
            }
        }
        let next = (source as NSString).replacingCharacters(in: raw, with: replacement)
        return preservesLocked(in: next) ? next : nil
    }

    private func preservesLocked(in next: String) -> Bool {
        let protected = spans.filter { $0.mark.locked }
        guard !protected.isEmpty else { return true }
        let new = next as NSString
        let original = source as NSString
        var remaining = fileMarkup(text: next).filter(\.locked).makeIterator()
        for span in protected {
            let old = original.substring(with: span.mark.raw)
            var found = false
            while let candidate = remaining.next() {
                if candidate.kind == span.mark.kind, new.substring(with: candidate.raw).utf8.elementsEqual(old.utf8) {
                    found = true
                    break
                }
            }
            if !found { return false }
        }
        return true
    }

    func formatting(_ kind: MarkKind, selection: NSRange, value: String = "") -> String? {
        guard let raw = sourceRange(selection) else { return nil }
        let original = source as NSString
        let selected = original.substring(with: raw)
        let target: NSRange
        let replacement: String
        switch kind {
        case .strong, .emphasis, .link:
            guard !selected.isEmpty, !selected.contains("\n"),
                  selected.first?.isWhitespace != true, selected.last?.isWhitespace != true,
                  !spans.contains(where: { $0.mark.prefix && NSIntersectionRange($0.visible, selection).length > 0 })
            else { return nil }
            let existing = spans.first { $0.mark.kind == kind && $0.visible == selection }
            target = existing?.mark.raw ?? raw
            if kind == .link && !value.isEmpty {
                guard Self.validLink(value), !selected.contains("]") else { return nil }
                replacement = "[\(selected)](\(value))"
            } else if existing != nil {
                replacement = selected
            } else {
                guard kind != .link else { return nil }
                let token = kind == .strong ? "**" : "*"
                replacement = token + selected + token
            }
        case .heading, .bullet, .number, .task, .quote:
            let line = (display as NSString).lineRange(for: NSRange(location: selection.location, length: 0))
            guard line.upperBound >= selection.upperBound,
                  !spans.contains(where: { $0.mark.locked && NSIntersectionRange($0.visible, line).length > 0 })
            else { return nil }
            let start = original.lineRange(for: NSRange(location: raw.location, length: 0)).location
            let old = spans.first { ($0.mark.prefix || $0.mark.kind == .heading) && $0.mark.raw.location == start }
            target = NSRange(location: start, length: (old?.mark.inner.location ?? start) - start)
            let prefixes: [MarkKind: String] = [.heading: "## ", .bullet: "- ", .number: "1. ", .task: "- [ ] ", .quote: "> "]
            replacement = old?.mark.kind == kind ? "" : prefixes[kind]!
        default: return nil
        }
        let next = original.replacingCharacters(in: target, with: replacement)
        return preservesLocked(in: next) ? next : nil
    }

    static func validLink(_ href: String) -> Bool {
        guard let url = URL(string: href), ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
              url.host != nil, !href.contains(where: { $0.isWhitespace || "()<>\\".contains($0) }) else { return false }
        return true
    }
}
