import UIKit

extension MarkdownDocument {
    @MainActor func attributed(editing: Bool) -> NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 5
        paragraph.paragraphSpacing = 7
        let body = UIFont.preferredFont(forTextStyle: .body)
        let result = NSMutableAttributedString(string: display, attributes: [
            .font: body, .foregroundColor: UIColor.label, .paragraphStyle: paragraph
        ])
        for span in spans where span.visible.length > 0 {
            let range = span.visible
            let mark = span.mark
            switch mark.kind {
            case .heading:
                let styles: [String: UIFont.TextStyle] = ["1": .title1, "2": .title2, "3": .title3]
                let font = UIFont.preferredFont(forTextStyle: styles[mark.value] ?? .headline)
                result.addAttribute(.font, value: UIFont.systemFont(ofSize: font.pointSize, weight: .bold), range: range)
            case .strong, .emphasis:
                result.enumerateAttribute(.font, in: range) { attr, sub, _ in
                    let old = (attr as? UIFont) ?? body
                    let trait: UIFontDescriptor.SymbolicTraits = mark.kind == .strong ? .traitBold : .traitItalic
                    if let descriptor = old.fontDescriptor.withSymbolicTraits(old.fontDescriptor.symbolicTraits.union(trait)) {
                        result.addAttribute(.font, value: UIFont(descriptor: descriptor, size: 0), range: sub)
                    }
                }
            case .strike:
                result.addAttribute(.strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            case .link:
                result.addAttributes([.foregroundColor: UIColor.link, .underlineStyle: NSUnderlineStyle.single.rawValue], range: range)
                if !editing, Self.validLink(mark.value), let url = URL(string: mark.value) {
                    result.addAttribute(.link, value: url, range: range)
                }
            case .task:
                result.addAttributes([.font: UIFont.systemFont(ofSize: body.pointSize + 5),
                                      .foregroundColor: mark.value == " " ? UIColor.secondaryLabel : UIColor.systemGreen], range: range)
            case .table, .locked, .code:
                result.addAttributes([.font: UIFont.monospacedSystemFont(ofSize: body.pointSize * 0.83, weight: .regular),
                                      .backgroundColor: UIColor.secondarySystemBackground], range: range)
                if mark.kind == .table {
                    let layout = NSMutableParagraphStyle()
                    layout.tabStops = []
                    layout.defaultTabInterval = 100
                    layout.paragraphSpacing = 6
                    result.addAttribute(.paragraphStyle, value: layout, range: range)
                    let header = (display as NSString).lineRange(for: NSRange(location: range.location, length: 0))
                    result.addAttribute(.font, value: UIFont.preferredFont(forTextStyle: .headline),
                                        range: NSIntersectionRange(range, header))
                }
            case .quote, .rule, .number, .bullet:
                result.addAttribute(.foregroundColor, value: UIColor.secondaryLabel, range: range)
            default: break
            }
        }
        return result
    }
}
