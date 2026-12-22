import SwiftUI

/// A value column keeps its natural width. Text columns can wrap down to
/// a few characters before we fall back to horizontal scrolling.
struct ChatTable: View {
    let columns: [Column]
    let hasHead: Bool
    let count: Int

    init(align: [MdAlign], head: [MdCellInfo], rows: [MdTableRowInfo]) {
        hasHead = !head.isEmpty
        count = rows.count
        let width = max(head.count, rows.map(\.cells.count).max() ?? 0)
        columns = (0..<width).map { index in
            Column(
                alignment: index < align.count ? align[index] : .none,
                header: index < head.count ? head[index].spans : [],
                body: rows.map { index < $0.cells.count ? $0.cells[index].spans : [] }
            )
        }
    }

    var body: some View {
        if !columns.isEmpty {
            ViewThatFits(in: .horizontal) {
                grid(compact: true)
                ScrollView(.horizontal) { grid(compact: false) }
            }
            .font(.subheadline)
            .foregroundStyle(PO.ink)
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(PO.line, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 10))
        }
    }

    private func grid(compact: Bool) -> some View {
        Grid(alignment: .leading, horizontalSpacing: 0, verticalSpacing: 0) {
            if hasHead {
                row(nil, compact: compact).background(PO.control)
                Divider().gridCellUnsizedAxes(.horizontal)
            }
            ForEach(0..<count, id: \.self) { i in
                row(i, compact: compact).background(i % 2 == 1 ? PO.press : Color.clear)
                if i + 1 < count { Divider().gridCellUnsizedAxes(.horizontal) }
            }
        }
    }

    private func row(_ index: Int?, compact: Bool) -> some View {
        GridRow {
            ForEach(columns.indices, id: \.self) { col in
                let column = columns[col]
                let numeric = column.numeric && index != nil
                Text(index.map { column.values[$0] } ?? column.heading)
                    .fontWeight(index == nil ? .semibold : nil)
                    .monospacedDigit()
                    .multilineTextAlignment(column.alignment)
                    .fixedSize(horizontal: numeric, vertical: true)
                    .frame(minWidth: 64, idealWidth: compact && !numeric ? 64 : nil,
                           maxWidth: compact || numeric ? .infinity : 224,
                           maxHeight: .infinity, alignment: column.frame)
                    .padding(.horizontal, 9)
                    .padding(.vertical, index == nil ? 8 : 7)
            }
        }
    }

    struct Column {
        var heading: AttributedString
        var values: [AttributedString]
        let numeric: Bool
        let alignment: TextAlignment
        var frame: Alignment {
            switch alignment {
            case .leading: .leading
            case .center: .center
            case .trailing: .trailing
            }
        }

        init(alignment: MdAlign, header: [MdSpanInfo], body: [[MdSpanInfo]]) {
            heading = attributed(header, baseFont: .subheadline, answer: true)
            values = body.map { attributed($0, baseFont: .subheadline, answer: true) }
            let numbers = values.compactMap { Self.number($0) }
            numeric = !values.isEmpty && numbers.count == values.count
            self.alignment = switch alignment {
            case .left: .leading
            case .center: .center
            case .right: .trailing
            case .none: numeric ? .trailing : .leading
            }
            // Only move an explicit, identical unit. Never infer a unit or calculate a missing value.
            guard numeric, numbers.count > 1, let unit = numbers.first?.unit, !unit.isEmpty,
                  !heading.characters.isEmpty, numbers.allSatisfy({ $0.unit == unit }),
                  body.allSatisfy({ $0.allSatisfy { $0.kind == .text && !$0.strike } }) else { return }
            let title = String(heading.characters)
            if !title.hasSuffix("（\(unit)）") && !title.hasSuffix("(\(unit))") {
                guard !title.hasSuffix(")") && !title.hasSuffix("）") else { return }
                let chinese = title.unicodeScalars.contains(where: { $0.properties.isIdeographic })
                heading.append(AttributedString(chinese ? "（\(unit)）" : " (\(unit))"))
            }
            for i in values.indices {
                let end = values[i].characters.index(values[i].startIndex, offsetBy: numbers[i].length)
                values[i].removeSubrange(end...)
            }
        }

        private static func number(_ value: AttributedString) -> (length: Int, unit: String)? {
            let text = String(value.characters)
            let pattern = #/([+\-−]?[0-9]+(?:\.[0-9]+)?(?:[eE][+\-−]?[0-9]+|\s*×\s*10\^?[+\-−]?[0-9]+)?)(?:\s*(J|kJ|mJ|eV|Hz|kHz|MHz|GHz|THz|s|ms|kg|g|km|cm|mm|m|W|kW|V|A|K|°C|%))?\s*/#
            guard let match = text.wholeMatch(of: pattern) else { return nil }
            // An italic variable (2m) or script (2^m) is part of the expression, not a unit.
            if let suffix = match.2 {
                let i = value.characters.index(value.startIndex, offsetBy: text[..<suffix.startIndex].count)
                guard value[i...].baselineOffset == nil,
                      value[i...].inlinePresentationIntent?.contains(.emphasized) != true else { return nil }
            }
            return (match.1.count, String(match.2 ?? ""))
        }
    }
}
