import SwiftUI

/// Lightweight, single-line typesetting for math already identified by core.
/// Consume a whole expression or return nil so the original TeX stays readable.
/// In particular, never approximate unsupported operators or drop their arguments.
struct ChatMath {
    private var input: Substring
    private var output = AttributedString()
    private var canAttachScript = false

    static func render(_ span: MdSpanInfo) -> AttributedString? {
        guard let display = span.mathDisplay, span.kind == .text, !span.strike,
              span.text.utf8.count <= 2048 else { return nil }
        let trim = display || span.text.first == "\\" ? 2 : 1
        var source = span.text.dropFirst(trim).dropLast(trim)
        source = source.trimmingCharacters(in: .whitespacesAndNewlines)[...]
        if display, source.hasPrefix(#"\boxed{"#), source.last == "}" {
            source = source.dropFirst(7).dropLast()
        }
        var formula = Self(input: source)
        return formula.typeset()
    }

    private mutating func typeset() -> AttributedString? {
        while let c = input.popFirst() {
            if c.isWhitespace { continue }
            switch c {
            case "\\":
                guard let command = command(), appendCommand(command) else { return nil }
            case "_", "^":
                guard canAttachScript, let body = argument(), !body.isEmpty else { return nil }
                let value = body.first == "\\" ? Self.symbols[String(body.dropFirst())] : String(body)
                guard let value, value.allSatisfy({ $0.isLetter || $0.isNumber || "+-=()∞".contains($0) }) else {
                    return nil
                }
                var script = AttributedString(value.replacingOccurrences(of: "-", with: "−"))
                script.font = .caption2
                script.baselineOffset = c == "^" ? 6 : -3
                output.append(script)
                canAttachScript = false
            case "=", "<", ">", "+", "×", "±", "≈", "≤", "≥":
                append(" \(c) ", base: false)
            case "-":
                append(canAttachScript ? " − " : "−", base: false)
            case "(", "[":
                append(String(c), base: false)
            case ")", "]", ".", ",", ":", "/", "*", "!", "|", "∞":
                append(String(c), base: c == ")" || c == "]" || c == "∞")
            default:
                guard c.isLetter || c.isNumber else { return nil }
                append(String(c), variable: c.isLetter)
            }
        }
        return output.characters.isEmpty ? nil : output
    }

    private mutating func appendCommand(_ name: String) -> Bool {
        switch name {
        case "frac", "tfrac", "dfrac":
            guard let a = argument(), let b = argument(), let fraction = Self.fractions["\(a)/\(b)"] else {
                return false
            }
            append(fraction + (input.hasPrefix(#"\right"#) || input.first == ")" ? "" : "\u{2009}"))
        case "text", "mathrm":
            guard input.first == "{", let text = argument(),
                  !text.contains(where: { #"\{}$^_%"#.contains($0) }) else { return false }
            append(String(text))
        case "left", "right":
            guard let delimiter = input.popFirst(), "()[]|".contains(delimiter) else { return false }
            append(String(delimiter), base: name == "right")
        case ",", ":", ";", " ", "quad", "qquad":
            append(name == "quad" ? " " : name == "qquad" ? "  " : " ", base: false)
        default:
            guard let symbol = Self.symbols[name] else { return false }
            if symbol.first?.isLetter == true || symbol == "∞" || symbol == "∑" {
                append(symbol, variable: symbol.first?.isLowercase == true)
            } else {
                append(" \(symbol) ", base: false)
            }
        }
        return true
    }

    private mutating func append(_ text: String, variable: Bool = false, base: Bool = true) {
        var run = AttributedString(text)
        if variable { run.inlinePresentationIntent = .emphasized }
        output.append(run)
        canAttachScript = base
    }

    private mutating func command() -> String? {
        guard let first = input.first else { return nil }
        let name = first.isLetter ? input.prefix(while: { $0.isASCII && $0.isLetter }) : input.prefix(1)
        input = input.dropFirst(name.count)
        return String(name)
    }

    /// TeX accepts both a single token and a braced argument, e.g. \frac12 and \frac{1}{2}.
    private mutating func argument() -> Substring? {
        input = input.drop(while: \.isWhitespace)
        guard let first = input.popFirst() else { return nil }
        if first == "\\", let name = command() { return "\\\(name)"[...] }
        if first != "{" { return String(first)[...] }
        guard let end = input.firstIndex(of: "}") else { return nil }
        let result = input[..<end]
        input = input[input.index(after: end)...]
        return result
    }

    private static let fractions = [
        "1/2": "½", "1/3": "⅓", "2/3": "⅔", "1/4": "¼", "3/4": "¾",
        "1/5": "⅕", "1/6": "⅙", "1/8": "⅛"
    ]
    private static let symbols = [
        "alpha": "α", "beta": "β", "gamma": "γ", "delta": "δ", "epsilon": "ϵ", "theta": "θ",
        "lambda": "λ", "mu": "μ", "nu": "ν", "pi": "π", "rho": "ρ", "sigma": "σ", "tau": "τ",
        "phi": "ϕ", "psi": "ψ", "omega": "ω", "Delta": "Δ", "Omega": "Ω", "Phi": "Φ",
        "Gamma": "Γ", "Sigma": "Σ", "hbar": "ℏ", "infty": "∞", "sum": "∑",
        "times": "×", "cdot": "·", "div": "÷", "pm": "±", "approx": "≈", "neq": "≠",
        "to": "→", "rightarrow": "→", "le": "≤", "leq": "≤", "ge": "≥", "geq": "≥"
    ]
}
