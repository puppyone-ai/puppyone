import Foundation

struct VisibleEdit {
    let range: NSRange
    let input: String

    /// Prefer the keyboard's range. Repeated characters make a plain prefix
    /// diff ambiguous at a boundary between two differently styled runs.
    static func between(_ previous: String, _ current: String, proposed: NSRange?) -> Self {
        let before = previous as NSString
        let after = current as NSString
        if let range = proposed, range.location >= 0, range.location <= before.length,
           range.length <= before.length - range.location {
            let size = after.length - before.length + range.length
            if size >= 0, range.location + size <= after.length {
                let inserted = after.substring(with: NSRange(location: range.location, length: size))
                if before.replacingCharacters(in: range, with: inserted).utf8.elementsEqual(current.utf8) {
                    return Self(range: range, input: inserted)
                }
            }
        }
        var left = previous.startIndex
        var right = current.startIndex
        while left < previous.endIndex && right < current.endIndex &&
                String(previous[left]).utf8.elementsEqual(String(current[right]).utf8) {
            previous.formIndex(after: &left)
            current.formIndex(after: &right)
        }
        var end = previous.endIndex
        var next = current.endIndex
        while end > left && next > right {
            let a = previous.index(before: end)
            let b = current.index(before: next)
            guard String(previous[a]).utf8.elementsEqual(String(current[b]).utf8) else { break }
            end = a
            next = b
        }
        return Self(range: NSRange(left..<end, in: previous), input: String(current[right..<next]))
    }
}
