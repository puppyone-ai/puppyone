package ai.puppyone.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.remember
import uniffi.po_mobile.MdAlign
import uniffi.po_mobile.MdBlockInfo
import uniffi.po_mobile.MdCellInfo
import uniffi.po_mobile.MdSpanInfo
import uniffi.po_mobile.MdSpanKind
import uniffi.po_mobile.MdTableRowInfo
import uniffi.po_mobile.parseMarkdown

/**
 * Renders core's parsed Markdown AST (`List<MdBlockInfo>` from `mobile/bridge/src/markdown.rs`)
 * natively in Material 3 Compose: headings, paragraphs, nested & task lists, fenced code blocks,
 * aligned GFM tables, blockquotes, horizontal rules, footnotes, and inline styles, links,
 * inline code, and file references. No Markdown parsing happens in Kotlin.
 */
@Composable
fun MarkdownBlocksView(blocks: List<MdBlockInfo>, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (block in blocks) {
            when (block) {
                is MdBlockInfo.Heading -> QuotedBlock(block.quoteDepth, 0u) {
                    Text(
                        annotatedSpans(block.spans),
                        style = headingStyle(block.level),
                    )
                }

                is MdBlockInfo.Paragraph -> QuotedBlock(block.quoteDepth, block.indentDepth) {
                    Text(
                        annotatedSpans(block.spans),
                        style = MaterialTheme.typography.bodyLarge,
                        color = if (block.quoteDepth > 0u) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                    )
                }

                is MdBlockInfo.ListItem -> QuotedBlock(block.quoteDepth, block.depth) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        val marker = when {
                            block.task == true -> "☑"
                            block.task == false -> "☐"
                            block.orderedIndex != null -> "${block.orderedIndex}."
                            block.depth == 0u -> "•"
                            block.depth == 1u -> "◦"
                            else -> "▪"
                        }
                        Text(
                            marker,
                            style = MaterialTheme.typography.bodyLarge,
                            color = if (block.task == true) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(
                            annotatedSpans(block.spans),
                            style = MaterialTheme.typography.bodyLarge,
                            color = if (block.quoteDepth > 0u) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }

                is MdBlockInfo.Code -> QuotedBlock(block.quoteDepth, block.indentDepth) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainerHigh),
                    ) {
                        if (block.language.isNotEmpty()) {
                            Text(
                                block.language,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 11.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp),
                            )
                        }
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .horizontalScroll(rememberScrollState())
                                .padding(
                                    start = 14.dp,
                                    end = 14.dp,
                                    top = if (block.language.isEmpty()) 12.dp else 6.dp,
                                    bottom = 12.dp,
                                ),
                        ) {
                            Text(
                                block.text,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 13.5.sp,
                                lineHeight = 20.sp,
                            )
                        }
                    }
                }

                is MdBlockInfo.Table -> QuotedBlock(block.quoteDepth, block.indentDepth) {
                    MarkdownTable(block.align, block.head, block.rows)
                }

                is MdBlockInfo.Rule -> QuotedBlock(block.quoteDepth, block.indentDepth) {
                    HorizontalDivider(Modifier.padding(vertical = 4.dp))
                }

                is MdBlockInfo.Footnote -> Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        "${block.number}.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        annotatedSpans(block.spans),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun QuotedBlock(quoteDepth: UInt, indentDepth: UInt, content: @Composable () -> Unit) {
    val startPad = (indentDepth.toInt() * 18).dp
    if (quoteDepth > 0u) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = startPad)
                .height(IntrinsicSize.Min),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            repeat(quoteDepth.toInt()) {
                Box(
                    Modifier
                        .width(3.dp)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(2.dp))
                        .background(MaterialTheme.colorScheme.outlineVariant),
                )
            }
            Box(Modifier.weight(1f)) { content() }
        }
    } else {
        Box(Modifier.fillMaxWidth().padding(start = startPad)) { content() }
    }
}

@Composable
private fun MarkdownTable(
    align: List<MdAlign>,
    head: List<MdCellInfo>,
    rows: List<MdTableRowInfo>,
) {
    val colCount = maxOf(head.size, rows.maxOfOrNull { it.cells.size } ?: 0)
    if (colCount == 0) return
    val borderColor = MaterialTheme.colorScheme.outlineVariant
    val headerBg = MaterialTheme.colorScheme.surfaceContainerHigh
    val stripeBg = MaterialTheme.colorScheme.surfaceContainerLow
    val colWidths = List(colCount) { col ->
        val headerLen = head.getOrNull(col)?.spans?.sumOf { it.text.length } ?: 0
        val rowLen = rows.maxOfOrNull { r -> r.cells.getOrNull(col)?.spans?.sumOf { it.text.length } ?: 0 } ?: 0
        val chars = maxOf(headerLen, rowLen).coerceIn(6, 26)
        (chars * 9 + 24).dp.coerceIn(84.dp, 220.dp)
    }

    Box(
        Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
    ) {
        Column(
            Modifier
                .clip(RoundedCornerShape(10.dp))
                .border(1.dp, borderColor, RoundedCornerShape(10.dp)),
        ) {
            if (head.isNotEmpty()) {
                Row(Modifier.background(headerBg)) {
                    for (col in 0 until colCount) {
                        val cell = head.getOrNull(col)
                        Text(
                            annotatedSpans(cell?.spans.orEmpty(), forceBold = true),
                            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                            textAlign = textAlign(align.getOrNull(col)),
                            modifier = Modifier
                                .width(colWidths[col])
                                .padding(horizontal = 10.dp, vertical = 8.dp),
                        )
                    }
                }
                HorizontalDivider(color = borderColor)
            }
            rows.forEachIndexed { rIdx, row ->
                Row(Modifier.background(if (rIdx % 2 == 1) stripeBg else Color.Transparent)) {
                    for (col in 0 until colCount) {
                        val cell = row.cells.getOrNull(col)
                        Text(
                            annotatedSpans(cell?.spans.orEmpty()),
                            style = MaterialTheme.typography.bodyMedium,
                            textAlign = textAlign(align.getOrNull(col)),
                            modifier = Modifier
                                .width(colWidths[col])
                                .padding(horizontal = 10.dp, vertical = 7.dp),
                        )
                    }
                }
                if (rIdx + 1 < rows.size) {
                    HorizontalDivider(color = borderColor.copy(alpha = 0.6f))
                }
            }
        }
    }
}

private fun textAlign(align: MdAlign?): TextAlign = when (align) {
    MdAlign.CENTER -> TextAlign.Center
    MdAlign.RIGHT -> TextAlign.End
    MdAlign.LEFT, MdAlign.NONE, null -> TextAlign.Start
}

@Composable
private fun headingStyle(level: UByte): TextStyle = when (level.toInt()) {
    1 -> MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold)
    2 -> MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold)
    3 -> MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold)
    else -> MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.SemiBold)
}

@Composable
fun annotatedSpans(spans: List<MdSpanInfo>, forceBold: Boolean = false): AnnotatedString {
    val codeBg = MaterialTheme.colorScheme.surfaceContainerHigh
    val primary = MaterialTheme.colorScheme.primary
    val chipBg = primary.copy(alpha = 0.12f)
    return buildAnnotatedString {
        for (span in spans) {
            val baseStyle = SpanStyle(
                fontWeight = if (span.bold || forceBold) FontWeight.SemiBold else null,
                fontStyle = if (span.italic) FontStyle.Italic else null,
                textDecoration = if (span.strike) TextDecoration.LineThrough else null,
            )
            when (val kind = span.kind) {
                is MdSpanKind.SoftBreak -> append(" ")
                is MdSpanKind.HardBreak -> append("\n")
                is MdSpanKind.Text -> {
                    pushStyle(baseStyle)
                    append(span.text)
                    pop()
                }
                is MdSpanKind.Code -> {
                    pushStyle(
                        baseStyle.merge(
                            SpanStyle(
                                fontFamily = FontFamily.Monospace,
                                background = codeBg,
                                fontSize = 14.sp,
                            ),
                        ),
                    )
                    append(" ${span.text} ")
                    pop()
                }
                is MdSpanKind.Link -> {
                    val linkStyle = baseStyle.merge(
                        SpanStyle(
                            color = primary,
                            textDecoration = TextDecoration.Underline,
                        ),
                    )
                    pushLink(LinkAnnotation.Url(kind.url, TextLinkStyles(style = linkStyle)))
                    append(span.text)
                    pop()
                }
                is MdSpanKind.FileRef -> {
                    pushStyle(
                        baseStyle.merge(
                            SpanStyle(
                                fontFamily = FontFamily.Monospace,
                                color = primary,
                                background = chipBg,
                                fontSize = 13.5.sp,
                            ),
                        ),
                    )
                    append(" ${span.text} ")
                    pop()
                }
                is MdSpanKind.FootnoteRef -> {
                    pushStyle(
                        SpanStyle(
                            color = primary,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            baselineShift = BaselineShift.Superscript,
                        ),
                    )
                    append("[${span.text}]")
                    pop()
                }
            }
        }
    }
}

private const val MARKDOWN_SAMPLE = """# PuppyOne Core Architecture

Desktop and mobile share **one** Rust parser (*pulldown-cmark*), `inline code`, file chips like `core/session/src/lib.rs:15`, and links like [puppyone.ai](https://puppyone.ai).

> Read-only browsing never wakes a sleeping Cloud Computer.

## Crate Layers

| Crate | Role | Mobile |
| :--- | :---: | ---: |
| `po-contracts` | Shared DTOs | Yes |
| `po-workspace` | Cloud & files | Yes |
| `po-agent` | CLI adapters | Yes |
| `po-session` | Chat & Markdown | Yes |

## Verification Checklist

- [x] GFM tables with column alignment
- [x] Nested & task lists
  - Second-level bullet with `safe_href`
    1. Third-level numbered item
    2. ~~Hand-written parser~~ removed
- [ ] Physical-device OAuth loopback

```rust
let blocks = parse_markdown(source);
```

---

Rendered directly from core AST[^1].

[^1]: Zero Markdown parsing in Swift or Kotlin.
"""

/** Debug-only verification screen rendering a shared Markdown document through core's `parseMarkdown`. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MarkdownSampleScreen() {
    val blocks = remember { parseMarkdown(MARKDOWN_SAMPLE) }
    Scaffold(topBar = { TopAppBar(title = { Text("Core Markdown") }) }) { pad ->
        Box(Modifier.fillMaxSize().padding(pad).verticalScroll(rememberScrollState()).navigationBarsPadding()) {
            MarkdownBlocksView(blocks, Modifier.padding(20.dp))
        }
    }
}
