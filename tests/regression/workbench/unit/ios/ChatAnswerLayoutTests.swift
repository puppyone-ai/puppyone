import SwiftUI
import XCTest
@testable import PuppyOne

@MainActor
final class ChatAnswerLayoutTests: XCTestCase {
    private func paragraph(_ markdown: String) throws -> [MdSpanInfo] {
        guard case .paragraph(let spans, _, _) = parseMarkdown(text: markdown).first else {
            XCTFail("Expected a paragraph")
            return []
        }
        return spans
    }

    func testMathUsesCoreNodesAndOriginalTextSurvives() throws {
        let source = #"当 \(n=0\) 时，\[\Delta x>0,\quad \Delta p>0,\quad \Delta E=0\]成立。"#
        let spans = try paragraph(source)
        let lines = ChatProse.lines(in: spans, afterTitle: false)
        XCTAssertEqual(lines.count, 3)
        guard lines.count == 3, case .text(let before) = lines.first, case .formula(let math) = lines[1],
              case .text(let after) = lines.last else { return XCTFail("Expected text, display, text") }
        XCTAssertEqual(String(attributed(before, baseFont: .body, answer: true).characters), "当 n = 0 时，")
        XCTAssertEqual(String(math.characters), "Δx > 0, Δp > 0, ΔE = 0")
        XCTAssertEqual(after.map(\.text).joined(), "成立。")
        XCTAssertEqual(String(attributed(spans, baseFont: .body).characters), source)
        var turn = Turn(u: "Question", mdBlocks: parseMarkdown(text: source))
        turn.answerText = source
        XCTAssertEqual(turn.copyText, source)
    }

    func testCodePricesAndUnknownCommandsAreNotRewritten() throws {
        for raw in [#"`\(\hbar\)`"#, "$5-$10", #"$$\begin{matrix}x\end{matrix}$$"#, #"$\unknown{x}$"#, #"$x^{1+{2}}$"#] {
            let spans = try paragraph(raw)
            let file = attributed(spans, baseFont: .body)
            let chat = attributed(spans, baseFont: .body, answer: true)
            XCTAssertEqual(String(chat.characters).replacingOccurrences(of: "\u{2060}", with: ""), String(file.characters))
        }
    }

    func testDisplayAndInlineScriptsKeepTheirBaselines() throws {
        let spans = try paragraph(#"\[\boxed{E_0=\frac12\hbar\omega=\frac{1}{2}hf}\]"#)
        let equation = try XCTUnwrap(spans.first.flatMap(ChatMath.render))
        XCTAssertEqual(String(equation.characters).replacingOccurrences(of: " ", with: ""), "E0 = ½ℏω = ½hf")
        XCTAssertTrue(equation.runs.contains { $0.baselineOffset == -3 })
        let variables = try paragraph(#"$\hbar$, $\omega$, $0$, \(\Delta p\)"#)
        XCTAssertEqual(String(attributed(variables, baseFont: .body, answer: true).characters), "ℏ, ω, 0, Δp")
    }

    func testShortCodeAndClosingClauseStayTogetherAcrossEmphasis() throws {
        let spans = try paragraph("运行 `print(1 + 1)`，结果是 **2**。")
        let kept = ChatTypesetting.keepingResultTogether(spans)
        let display = attributed(kept, baseFont: .body, answer: true)
        let text = String(display.characters)
        XCTAssertTrue(text.contains(ChatTypesetting.joined("print(1 + 1)")))
        XCTAssertTrue(text.contains(ChatTypesetting.joined("结果是 2。")))
        XCTAssertTrue(display.runs.contains { $0.inlinePresentationIntent == .stronglyEmphasized })
        let long = try paragraph("示例 `print(1)`，这是一段更长的说明，应当可以自由换行。")
        XCTAssertEqual(ChatTypesetting.keepingResultTogether(long), long)
    }

    func testTitleNeedsAnIsolatedLineAndHeadingGapBelongsAbove() {
        for source in ["**《逗号》**\n第一段", "《逗号》\n\n第一段"] {
            XCTAssertEqual(ChatTypesetting.title(in: parseMarkdown(text: source)), "《逗号》")
        }
        for source in ["《逗号》是一个故事。", "`《逗号》`", "> 《逗号》", "《甲》和《乙》"] {
            XCTAssertNil(ChatTypesetting.title(in: parseMarkdown(text: source)))
        }
        let blocks = parseMarkdown(text: "**开头**\n\n### 第三节\n\n- 项目")
        XCTAssertGreaterThan(ChatTypesetting.gap(before: 1, in: blocks, story: false),
                             ChatTypesetting.gap(before: 2, in: blocks, story: false))
    }

    func testTableKeepsExponentsAndMovesOnlySharedUnits() throws {
        let source = #"""
        | 振动频率 | 零点能 |
        | :--- | --- |
        | 1 Hz | \(3.31\times10^{-34}\,\text{J}\) |
        | 可见光频率（500 THz） | \(1.66\times10^{-19}\,\text{J}\) |
        """#
        guard case .table(let align, let head, let rows, _, _) = parseMarkdown(text: source).first else {
            return XCTFail("Expected a GFM table")
        }
        let columns = ChatTable(align: align, head: head, rows: rows).columns
        XCTAssertEqual(columns[0].alignment, .leading)
        XCTAssertEqual(columns[1].alignment, .trailing)
        XCTAssertEqual(String(columns[1].heading.characters), "零点能（J）")
        XCTAssertEqual(columns[1].values.map { String($0.characters) }, ["3.31 × 10−34", "1.66 × 10−19"])
        XCTAssertTrue(columns[1].values.allSatisfy { $0.runs.contains { $0.baselineOffset == 6 } })
        let mixed = ChatTable.Column(alignment: .left, header: head[1].spans, body: try ["1 J", "2 kJ"].map(paragraph))
        XCTAssertEqual(mixed.alignment, .leading)
        XCTAssertEqual(String(mixed.heading.characters), "零点能")
        XCTAssertEqual(mixed.values.map { String($0.characters) }, ["1 J", "2 kJ"])
    }

    func testVariableAndScriptAreNotPromotedToUnits() throws {
        for values in [["$2m$", "$5m$"], ["$2^m$", "$5^m$"]] {
            let column = ChatTable.Column(alignment: .none, header: try paragraph("函数"), body: try values.map(paragraph))
            XCTAssertEqual(String(column.heading.characters), "函数")
            XCTAssertEqual(column.values.map { String($0.characters) }, ["2m", "5m"])
        }
    }

    func testLongEmphasisSoftensOnlyInAnswers() throws {
        let spans = try paragraph("**This long definition should not overpower its heading.**")
        let file = attributed(spans, baseFont: .body)
        XCTAssertEqual(file.inlinePresentationIntent, .stronglyEmphasized)
        let answer = attributed(spans, baseFont: .body, answer: true)
        XCTAssertEqual(answer.font, Font.body.weight(.medium))
        XCTAssertNil(answer.inlinePresentationIntent)
        XCTAssertEqual(String(file.characters), String(answer.characters))
    }
}
