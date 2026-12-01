# Chinese line breaking (kinsoku)

Upstream: `gpui-pre` 0.3.9 (Zed snapshot `93d745668805029476e6d7fbb19652116fed51de`).
The source and Apache-2.0 license are vendored unchanged except for
`src/text_system/line_wrapper.rs` below. The crate's examples are left out
(with their `[[example]]` tables in `Cargo.toml`), except the one image a
platform unit test reads.

`LineWrapper::wrap_line` treats every non-word character as a break
opportunity, so CJK text could wrap before a full stop or a question mark
(`…还是别的页面` / `？有设计稿…`) and after an opening bracket. Agent answers
in Chinese showed `。` alone on a line and `？` at a line start.

The patch adds `is_no_line_start` (full-width closing and middle punctuation:
UAX #14 CL, CP, EX, IS and NS forms) and `is_no_line_end` (full-width opening
brackets), and skips a break opportunity before the former or after the
latter. ASCII and word-character wrapping is unchanged; a run with no other
opportunity still breaks where it must.

`chinese_punctuation_stays_off_line_edges` (in
`src/features/desktop_agent/ui/agent_rich_text.rs`, since the published crate's
own tests do not build outside Zed) wraps a Chinese sentence at many widths
and checks no line starts with closing punctuation or ends with an opening
bracket; it fails on the unpatched crate. Remove this patch once upstream wrapping follows the CJK
line-start rules.
