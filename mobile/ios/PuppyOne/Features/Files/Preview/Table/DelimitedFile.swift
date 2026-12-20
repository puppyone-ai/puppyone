import Foundation

/// Byte ranges include the original quoting. Only touched fields are encoded.
struct DelimitedFile {
    struct Cell {
        let bytes: Range<Int>
        let value: String
        let quoted: Bool
    }

    private let bytes: [UInt8]
    let separator: UInt8
    private(set) var rows: [[Cell]] = []
    private(set) var columns = 1
    private var eol: [UInt8] = []
    private var terminated = false

    init?(_ source: String, tab: Bool) {
        bytes = Array(source.utf8)
        separator = tab ? 9 : 44
        var index = bytes.starts(with: [239, 187, 191]) ? 3 : 0
        var row: [Cell] = []
        var count = 0
        repeat {
            let start = index
            let quoted = index < bytes.count && bytes[index] == 34
            var value: String
            if quoted {
                index += 1
                while true {
                    guard index < bytes.count else { return nil }
                    index += 1
                    if bytes[index - 1] == 34 {
                        if index == bytes.count || bytes[index] != 34 { break }
                        index += 1
                    }
                }
                value = String(decoding: bytes[(start + 1)..<(index - 1)], as: UTF8.self)
                    .replacingOccurrences(of: "\"\"", with: "\"")
            } else {
                while index < bytes.count && bytes[index] != separator && bytes[index] != 10 && bytes[index] != 13 {
                    guard bytes[index] != 34 else { return nil }
                    index += 1
                }
                value = String(decoding: bytes[start..<index], as: UTF8.self)
            }
            count += 1
            guard count <= 60_000, row.count < 256, rows.count < 20_000 else { return nil }
            row.append(Cell(bytes: start..<index, value: value, quoted: quoted))
            if index < bytes.count && bytes[index] == separator {
                index += 1
                continue
            }
            columns = max(columns, row.count)
            rows.append(row)
            row = []
            if index == bytes.count { break }
            guard bytes[index] == 10 || bytes[index] == 13 else { return nil }
            let next = index + (bytes[index] == 13 && index + 1 < bytes.count && bytes[index + 1] == 10 ? 2 : 1)
            if eol.isEmpty { eol = Array(bytes[index..<next]) }
            index = next
            if index == bytes.count {
                terminated = true
                break
            }
        } while true
    }

    func value(_ row: Int, _ col: Int) -> String {
        guard rows.indices.contains(row), rows[row].indices.contains(col) else { return "" }
        return rows[row][col].value
    }

    func replacing(_ row: Int, _ col: Int, with value: String) -> String? {
        guard rows.indices.contains(row), (0..<columns).contains(col) else { return nil }
        let fields = rows[row]
        let cell = col < fields.count ? fields[col] : nil
        let end = fields.last!.bytes.upperBound
        var output = bytes
        let text = value.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let quoted = cell?.quoted == true || text.utf8.contains { $0 == separator || $0 == 34 || $0 == 10 }
            || (col == 0 && fields.count == 1 && text.isEmpty)
        let raw = quoted ? "\"" + text.replacingOccurrences(of: "\"", with: "\"\"") + "\"" : text
        let padding = Array(repeating: separator, count: max(0, col + 1 - fields.count))
        output.replaceSubrange(cell?.bytes ?? end..<end, with: padding + raw.utf8)
        return String(decoding: output, as: UTF8.self)
    }

    func addingColumn() -> String {
        var output = [UInt8]()
        var start = 0
        for row in rows {
            let end = row.last!.bytes.upperBound
            output.append(contentsOf: bytes[start..<end])
            output.append(contentsOf: repeatElement(separator, count: columns + 1 - row.count))
            start = end
        }
        output.append(contentsOf: bytes[start...])
        return String(decoding: output, as: UTF8.self)
    }

    func addingRow() -> String {
        var output = bytes
        let line = eol.isEmpty ? [UInt8(10)] : eol
        if !terminated { output += line }
        output += columns == 1 ? [34, 34] : Array(repeating: separator, count: columns - 1)
        if terminated { output += line }
        return String(decoding: output, as: UTF8.self)
    }
}
