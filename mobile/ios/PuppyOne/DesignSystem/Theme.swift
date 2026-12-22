import SwiftUI
import UIKit

// PuppyOne's look on the phone (artifact/ade-mobile/computer-page-own-style/system-v7.html, ★): Codex's
// structure and quiet chrome, with PuppyOne's own look — warm paper and ink (desktop's Neutral theme), a warm
// black at night, amber as the one accent, computers as objects in a grid, desktop's desk-object file tiles.

/// The colours. Each one has a light and a dark value.
enum PO {
    static let canvas = Color(light: 0xF5F4F0, dark: 0x0F0E0D)
    static let ink = Color(light: 0x292723, dark: 0xF4F1EA)
    static let muted = Color(light: 0x68645C, dark: 0xB0AA9F)
    static let subtle = Color(light: 0x928C83, dark: 0x8A847A)
    static let line = Color(light: (0x2D2B26, 0.14), dark: (0xFFF4E1, 0.12))
    static let divider = Color(light: (0x2D2B26, 0.08), dark: (0xFFF4E1, 0.07))
    /// Chips and quiet controls.
    static let control = Color(light: (0x2D2B26, 0.075), dark: (0xFFF4E1, 0.08))
    /// A row under the finger.
    static let press = Color(light: (0x2D2B26, 0.065), dark: (0xFFF4E1, 0.06))
    /// Panels on the page: the box at the bottom, cards.
    static let surface = Color(light: 0xFCFBF9, dark: 0x1A1917)
    /// One step further: a tile inside a card, a quiet button.
    static let surface2 = Color(light: 0xECEAE4, dark: 0x24221F)
    /// The 1 pt edge around a panel.
    static let edge = Color(light: (0x2D2B26, 0.09), dark: (0xFFF4E1, 0.09))
    /// The tab you're on.
    static let selected = Color(light: 0xE6E3DC, dark: 0x3A3733)
    /// Something waits for you: the one accent colour.
    static let amber = Color(light: 0xCF8A14, dark: 0xE2A538)
    static let ok = Color(light: 0x2F9E5B, dark: 0x34D399)
    static let danger = Color(light: 0xDC2626, dark: 0xF87171)
    /// Your own words in a chat.
    static let bubble = Color(light: 0xE6E4DE, dark: 0x292724)
    /// A sheet over the page.
    static let sheet = Color(light: 0xF5F4F0, dark: 0x1A1917)
    /// The chosen part of a segmented row.
    static let segment = Color(light: 0xFCFBF9, dark: 0x3A3733)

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
    static let inset: CGFloat = 8

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(configuration.isPressed ? PO.press : .clear))
            .padding(.horizontal, Self.inset)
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

/// A file as desktop draws it in its file browser: one of its coloured desk-object tiles (assets/library/file-tiles).
struct FileTile: View {
    /// `folder`, `folder-empty`, or the format registry's kind (`markdown`, `html`, `code`, …).
    var kind: String
    var size: CGFloat = 32

    static let kinds: Set<String> = ["app", "archive", "audio", "binary", "code", "context-map", "database", "document",
                                     "excel", "file", "folder", "folder-empty", "html", "image", "json", "markdown", "pdf",
                                     "presentation", "spreadsheet", "text", "video", "whiteboard", "word", "workflow"]

    var body: some View {
        Image("file-\(Self.kinds.contains(kind) ? kind : "file")")
            .resizable().scaledToFit()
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
