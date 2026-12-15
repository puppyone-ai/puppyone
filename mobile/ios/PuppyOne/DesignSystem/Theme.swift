import SwiftUI
import UIKit

// PuppyOne's look on the phone, learnt from Codex (artifact/ade-mobile/computer-page-own-style/system-v6.html, ★):
// black in dark mode and white in light, panels one step up with a 1 pt edge, ink and greys only, amber the one
// colour (something needs you). Quiet chrome: two round buttons at the top, one box at the bottom, icon-only tabs.

/// The colours. Each one has a light and a dark value.
enum PO {
    static let canvas = Color(light: 0xFFFFFF, dark: 0x000000)
    static let ink = Color(light: 0x0D0D0D, dark: 0xFFFFFF)
    static let muted = Color(light: 0x5D5D5D, dark: 0xB4B4B4)
    static let subtle = Color(light: 0x8F8F8F, dark: 0x8E8E8E)
    static let line = Color(light: (0x000000, 0.10), dark: (0xFFFFFF, 0.12))
    static let divider = Color(light: (0x000000, 0.06), dark: (0xFFFFFF, 0.07))
    /// Chips and quiet controls.
    static let control = Color(light: 0xF2F2F2, dark: 0x1C1C1C)
    /// A row under the finger.
    static let press = Color(light: (0x000000, 0.05), dark: (0xFFFFFF, 0.06))
    /// Panels on the page: the box at the bottom, cards, groups.
    static let surface = Color(light: 0xF4F4F4, dark: 0x121212)
    /// One step further: a tile inside a card, a quiet button.
    static let surface2 = Color(light: 0xE9E9E9, dark: 0x1E1E1E)
    /// The 1 pt edge around a panel.
    static let edge = Color(light: (0x000000, 0.07), dark: (0xFFFFFF, 0.10))
    /// The tab you're on.
    static let selected = Color(light: 0xE4E4E4, dark: 0x474747)
    /// Something waits for you: the one colour.
    static let amber = Color(light: 0xD98A00, dark: 0xF5A524)
    static let ok = Color(light: 0x2F9E5B, dark: 0x34D399)
    static let danger = Color(light: 0xDC2626, dark: 0xF87171)
    /// Your own words in a chat.
    static let bubble = Color(light: 0xF1F1F1, dark: 0x262626)
    /// A sheet over the page.
    static let sheet = Color(light: 0xFFFFFF, dark: 0x141414)
    /// The chosen part of a segmented row.
    static let segment = Color(light: 0xFFFFFF, dark: 0x3A3A3C)

    /// Layers by weight and grey, all following the system text size.
    /// A greeting, an empty page: two lines, the second grey.
    static let hero = Font.title.weight(.semibold)
    static let title = Font.title3.weight(.semibold)
    /// What a bar or a row is: the computer in the top bar, a card's first line.
    static let headline = Font.headline
    static let text = Font.body
    static let label = Font.body.weight(.medium)
    /// A row's second line, notes.
    static let note = Font.subheadline
    /// Commands, paths and code in a chat.
    static let mono = Font.system(size: 14.5, design: .monospaced)
    /// Terminal output and diffs: small enough to keep a compiler's lines whole.
    static let monoSmall = Font.system(size: 12.5, design: .monospaced)
    /// The time between turns.
    static let stamp = Font.footnote.weight(.medium)
}

extension Color {
    init(light: UInt32, dark: UInt32) {
        self.init(light: (light, 1), dark: (dark, 1))
    }

    init(light: (UInt32, Double), dark: (UInt32, Double)) {
        func ui(_ v: (UInt32, Double)) -> UIColor {
            UIColor(red: CGFloat((v.0 >> 16) & 0xFF) / 255, green: CGFloat((v.0 >> 8) & 0xFF) / 255,
                    blue: CGFloat(v.0 & 0xFF) / 255, alpha: v.1)
        }
        let l = ui(light), d = ui(dark)
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? d : l })
    }
}

// MARK: buttons and rows

/// The one thing to do on a page: ink, full width.
struct InkButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    var height: CGFloat = 52

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 17, weight: .semibold))
            .foregroundStyle(PO.canvas)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(Capsule().fill(PO.ink))
            .opacity(enabled ? (configuration.isPressed ? 0.82 : 1) : 0.35)
            .contentShape(Capsule())
    }
}

/// Everything else you can press: a quiet capsule (or `radius` corners), no glass.
struct QuietButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    var height: CGFloat = 40
    var radius: CGFloat?
    var wide = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(PO.label)
            .foregroundStyle(PO.ink)
            .padding(.horizontal, wide ? 0 : 14)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: height)
            .background(RoundedRectangle(cornerRadius: radius ?? height / 2, style: .continuous)
                .fill(configuration.isPressed ? PO.line : PO.surface2))
            .opacity(enabled ? 1 : 0.4)
            .contentShape(RoundedRectangle(cornerRadius: radius ?? height / 2, style: .continuous))
    }
}

/// A flat row: nothing behind it until your finger is on it.
struct FlatRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(configuration.isPressed ? PO.press : .clear))
            .padding(.horizontal, 8)
    }
}

/// A full-width row (between hairlines): the press fills the whole row.
struct PressRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.background(configuration.isPressed ? PO.press : .clear)
    }
}

// MARK: status

/// Working: a thin ring turning (still, with Reduce Motion).
struct Ring: View {
    @Environment(\.accessibilityReduceMotion) private var still
    var size: CGFloat = 14
    var color: Color = PO.ink

    var body: some View {
        TimelineView(.animation(paused: still)) { ctx in
            let turn = still ? 0 : ctx.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 0.9) / 0.9
            ZStack {
                Circle().stroke(color.opacity(0.14), lineWidth: 1.6)
                Circle().trim(from: 0, to: 0.25).stroke(color, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
                    .rotationEffect(.degrees(turn * 360 - 45))
            }
        }
        .frame(width: size - 1.6, height: size - 1.6)
        .frame(width: size, height: size)
        .accessibilityLabel("Working")
    }
}

/// Waiting for you: an amber dot with a soft halo.
struct WaitingDot: View {
    var size: CGFloat = 8
    var body: some View {
        Circle().fill(PO.amber).frame(width: size, height: size)
            .background(Circle().fill(PO.amber.opacity(0.22)).padding(-size / 2))
            .padding(size / 2)
            .accessibilityLabel("Needs you")
    }
}

// MARK: files

/// A file as a plain glyph in grey (v6: no coloured tiles). `kind`: `folder`, `folder-empty`, or the format
/// registry's kind (`markdown`, `html`, `code`, …).
struct FileTile: View {
    var kind: String
    var size: CGFloat = 32

    static func symbol(_ kind: String) -> String {
        switch kind {
        case "folder", "folder-empty": "folder"
        case "markdown", "text", "document", "word": "doc.text"
        case "code", "json", "html": "chevron.left.forwardslash.chevron.right"
        case "image": "photo"
        case "video": "film"
        case "audio": "waveform"
        case "pdf": "doc.richtext"
        case "spreadsheet", "excel": "tablecells"
        case "presentation": "rectangle.on.rectangle"
        case "archive": "archivebox"
        case "database": "cylinder"
        case "app": "app"
        case "context-map", "workflow": "point.3.connected.trianglepath.dotted"
        case "whiteboard": "scribble"
        default: "doc"
        }
    }

    var body: some View {
        Image(systemName: Self.symbol(kind))
            .font(.system(size: size * 0.6))
            .foregroundStyle(PO.muted)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

// MARK: computers that aren't yours yet

/// A Hall-of-Fame computer as a drawing: the outline of its body, its screen a dashed line, no colour.
/// (`mark-<shape>-ghost`, made by tools/gen_assets.py from the computer marks.)
struct GhostComputer: View {
    var shape: String
    var size: CGFloat
    var body: some View {
        Image("mark-\(shape)-ghost").resizable().renderingMode(.template)
            .foregroundStyle(PO.ink.opacity(0.5))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
