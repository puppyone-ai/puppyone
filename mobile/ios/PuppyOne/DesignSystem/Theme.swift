import SwiftUI
import UIKit

// PuppyOne's own look, as desktop draws it (assets/themes/builtin/default-neutral.json, desktop/ui/src/theme.rs): a warm
// paper canvas, ink text, hairlines instead of cards. Liquid glass stays on a few floating controls only
// (the bar's buttons, the computers' lens, the composer, the tab switch).

/// The colours. Each one has a light and a dark value.
enum PO {
    static let canvas = Color(light: 0xF5F4F0, dark: 0x161616)
    static let ink = Color(light: 0x292723, dark: 0xFAFAFA)
    static let muted = Color(light: 0x68645C, dark: 0xA1A1AA)
    static let subtle = Color(light: 0x928C83, dark: 0x71717A)
    static let line = Color(light: (0x2D2B26, 0.14), dark: (0xFFFFFF, 0.12))
    static let divider = Color(light: (0x2D2B26, 0.105), dark: (0xFFFFFF, 0.075))
    /// Quiet buttons and the selected tab.
    static let control = Color(light: (0x2D2B26, 0.075), dark: (0xFFFFFF, 0.082))
    /// A row under the finger.
    static let press = Color(light: (0x2D2B26, 0.065), dark: (0xFFFFFF, 0.052))
    /// Waiting for you (theme.rs `sidebar_status_waiting`).
    static let amber = Color(light: 0xCF8A14, dark: 0xE2A538)
    static let ok = Color(light: 0x2F9E5B, dark: 0x34D399)
    static let danger = Color(light: 0xDC2626, dark: 0xF87171)
    /// Your own words in a chat: ink mixed into the canvas (desktop: mix(text, canvas, .085 light / .10 dark)).
    static let bubble = Color(light: 0xE4E3DF, dark: 0x2D2D2D)
    /// A sheet over the page: the canvas, a step lighter in dark.
    static let sheet = Color(light: 0xF5F4F0, dark: 0x1F1F21)
    /// The chosen part of a segmented row.
    static let segment = Color(light: 0xFCFBF9, dark: 0x3A3A3C)

    /// Two sizes: names and titles, and everything else.
    static let title = Font.system(size: 20, weight: .semibold)
    static let text = Font.system(size: 16)
    static let label = Font.system(size: 16, weight: .medium)
    /// Commands, paths and code in a chat.
    static let mono = Font.system(size: 14.5, design: .monospaced)
    /// Terminal output and diffs: small enough to keep a compiler's lines whole.
    static let monoSmall = Font.system(size: 12.5, design: .monospaced)
    /// The time between turns.
    static let stamp = Font.system(size: 13, weight: .medium)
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
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PO.ink))
            .opacity(enabled ? (configuration.isPressed ? 0.82 : 1) : 0.35)
            .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

/// Everything else you can press: a light fill, small corners, no glass.
struct QuietButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    var height: CGFloat = 40
    var radius: CGFloat = 8
    var wide = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(PO.label)
            .foregroundStyle(PO.ink)
            .padding(.horizontal, wide ? 0 : 14)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: height)
            .background(RoundedRectangle(cornerRadius: radius, style: .continuous)
                .fill(configuration.isPressed ? PO.line : PO.control))
            .opacity(enabled ? 1 : 0.4)
            .contentShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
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

/// A file as desktop draws it in its file browser: one of its desk-object tiles (assets/library/file-tiles).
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
