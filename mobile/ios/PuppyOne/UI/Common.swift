import SwiftUI
import UIKit

// MARK: marks

/// A computer's mark: the shape in its colour, its screen in white, and a blinking light while an Agent works.
struct ComputerMark: View {
    var shape: String
    var color: String
    var size: CGFloat = 22
    var busy = false
    var off = false

    init(_ c: Computer, size: CGFloat = 22, busy: Bool = false) {
        shape = c.shape; color = c.color; self.size = size; self.busy = busy; off = c.status == .offline
    }
    init(shape: String, color: String, size: CGFloat = 22) { self.shape = shape; self.color = color; self.size = size }

    var body: some View {
        ZStack(alignment: .topLeading) {
            Image("mark-\(shape)-body").resizable().renderingMode(.template).foregroundStyle(Color(hex: color))
            Image("mark-\(shape)-white").resizable().renderingMode(.template).foregroundStyle(.white.opacity(0.95))
            if busy { BusyLight(shape: shape, color: color, size: size) }
        }
        .frame(width: size, height: size)
        .opacity(off ? 0.45 : 1)
        .saturation(off ? 0.4 : 1)
    }
}

private struct BusyLight: View {
    var shape: String
    var color: String
    var size: CGFloat
    var body: some View {
        let k = size / 24
        let info = Store.shared.shape(shape)
        TimelineView(.periodic(from: .now, by: 0.55)) { ctx in
            let on = Int(ctx.date.timeIntervalSinceReferenceDate / 0.55) % 2 == 0
            Group {
                if let s = info?.screen {
                    RoundedRectangle(cornerRadius: 0.4 * k).fill(Color(hex: color))
                        .frame(width: 2.4 * k, height: 1.6 * k)
                        .offset(x: (s[0] + 1.5) * k, y: (s[1] + s[3] - 3.4) * k)
                } else if let l = info?.led {
                    Circle().fill(Color(hex: "#8EF0A8")).frame(width: 2.3 * k, height: 2.3 * k)
                        .offset(x: (l[0] - 1.15) * k, y: (l[1] - 1.15) * k)
                }
            }
            .opacity(on ? 1 : 0)
        }
    }
}

struct AgentMark: View {
    var kind: AgentKind
    var size: CGFloat = 20
    var body: some View {
        if kind.hasAsset {
            Image(kind.asset).resizable().scaledToFit().frame(width: size, height: size)
        } else {
            Image(systemName: "terminal").font(.system(size: size * 0.8, weight: .medium)).frame(width: size, height: size)
        }
    }
}

struct Avatar: View {
    var name: String
    var size: CGFloat = 32
    var body: some View {
        Text(String(name.prefix(1)).uppercased())
            .font(.system(size: size * 0.42, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(Circle().fill(Color(hex: "#8E5A5A")))
    }
}

// MARK: chat pieces

/// Where an Agent's time went: one coloured run per kind of work.
struct Ribbon: View {
    var spans: [Span]
    var live = false
    static let colors: [String: Color] = ["think": Color(hex: "#B9B7B2"), "explore": Color(hex: "#2a78d6"), "run": Color(hex: "#eb6834"), "edit": Color(hex: "#1baf7a")]

    var body: some View {
        let runs = Self.runs(spans)
        let total = max(spans.last?.end ?? 1, 1)
        GeometryReader { geo in
            let weights = runs.map { max($0.end - $0.start, total / 80) } + (live ? [total * 0.3] : [])
            let sum = weights.reduce(0, +)
            let gaps = CGFloat(max(weights.count - 1, 0)) * 2
            HStack(spacing: 2) {
                ForEach(Array(runs.enumerated()), id: \.offset) { i, r in
                    RoundedRectangle(cornerRadius: 1).fill(Self.colors[r.kind] ?? .gray)
                        .frame(width: max(1, (geo.size.width - gaps) * weights[i] / sum))
                }
                if live {
                    RoundedRectangle(cornerRadius: 1).fill(Color.secondary.opacity(0.25))
                        .frame(width: max(1, (geo.size.width - gaps) * weights.last! / sum))
                }
            }
        }
        .frame(width: 84, height: 5)
    }

    static func runs(_ spans: [Span]) -> [Span] {
        var out: [Span] = []
        for s in spans {
            if var last = out.last, last.kind == s.kind { last.end = s.end; out[out.count - 1] = last } else { out.append(s) }
        }
        return out
    }
}

/// The answer's blocks: paragraphs with **bold** and `code`, code blocks, headings, notes, list items.
struct BlocksView: View {
    var blocks: [Block]
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, b in
                switch b.t {
                case "code":
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(b.text).font(.system(.subheadline, design: .monospaced)).textSelection(.enabled).padding(14)
                    }
                    .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemFill).opacity(0.6)))
                case "h":
                    Text(inline(b.text)).font(.headline)
                case "note":
                    Text(inline(b.text)).font(.footnote).foregroundStyle(.secondary)
                case "li":
                    HStack(alignment: .firstTextBaseline, spacing: 8) { Text("•"); Text(inline(b.text)) }
                default:
                    Text(inline(b.text)).textSelection(.enabled)
                }
            }
        }
    }
}

func inline(_ s: String) -> AttributedString {
    (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
}

// MARK: files

func fileSymbol(_ n: FileNode) -> String {
    if n.isFolder { return "folder.fill" }
    switch n.ext {
    case "md": return "doc.text"
    case "html": return "globe"
    case "js", "py", "rs", "css", "toml", "json": return "curlybraces"
    case "csv": return "tablecells"
    case "png", "jpg": return "photo"
    case "mov": return "film"
    case "pdf": return "doc.richtext"
    default: return "doc"
    }
}

struct FileIcon: View {
    var node: FileNode
    var body: some View {
        Image(systemName: fileSymbol(node))
            .font(.system(size: node.isFolder ? 19 : 17))
            .foregroundStyle(node.isFolder ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.secondary))
            .frame(width: 26)
    }
}

// MARK: status

struct StatusDot: View {
    var status: ComputerStatus
    var body: some View {
        Circle().fill(status.isUp ? Color.green : status == .offline ? Color.secondary.opacity(0.4) : Color.orange)
            .frame(width: 7, height: 7)
    }
}

// MARK: island geometry

/// Where the Dynamic Island sits (Apple gives no API for it; these are the island iPhones' values).
enum Island {
    static var window: UIWindow? {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow }
    }
    static var screenWidth: CGFloat { window?.bounds.width ?? 402 }
    static var safeTop: CGFloat { window?.safeAreaInsets.top ?? 62 }
    static var exists: Bool { safeTop >= 59 }
    static var top: CGFloat { exists ? (safeTop >= 62 ? 14 : 11.5) : max(safeTop - 2, 4) }
    static let height: CGFloat = 37
    static let width: CGFloat = 126
}
