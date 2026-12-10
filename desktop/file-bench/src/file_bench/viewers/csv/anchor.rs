//! Row and cell anchors: the fragment a link puts on a CSV target to open
//! the table at a record or a cell.
//!
//! ```text
//! anchor  = "row=" N [ "&col=" column ]
//! column  = M | header-name
//! ```
//!
//! - `N` is the 1-based data record number the table's record-number gutter
//!   shows: with the first record presented as a header, the header is not
//!   counted (`row=1` is the first record below it); without one, `row=1` is
//!   the file's first record.
//! - `M` is a 1-based column number.
//! - `header-name` names a column by its header cell: matched trimmed and
//!   case-insensitively after percent-decoding, and it runs to the end of the
//!   fragment (so a name may contain `&`). Names need the header record.
//!
//! Keys are case-insensitive. Any other fragment (a Markdown heading, say)
//! is not an anchor, and a CSV target ignores it. Examples:
//! `[[data.csv#row=12]]`, `[price](data.csv#row=12&col=Price)`,
//! `[[data.csv#row=3&col=2]]`.
use crate::file_bench::navigation::percent_decode;

/// A parsed `row=N[&col=…]` fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellAnchor {
    /// The 1-based data record number.
    pub row: usize,
    pub column: Option<ColumnRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnRef {
    /// A 1-based column number.
    Number(usize),
    /// A header name (decoded).
    Name(String),
}

impl CellAnchor {
    /// The anchor `fragment` (with or without its `#`) names, if any.
    pub fn parse(fragment: &str) -> Option<Self> {
        let fragment = fragment.trim();
        let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
        let rest = strip_key(fragment, "row=")?;
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let row: usize = rest[..digits].parse().ok().filter(|n| *n > 0)?;
        let rest = &rest[digits..];
        if rest.is_empty() {
            return Some(Self { row, column: None });
        }
        let value = strip_key(rest.strip_prefix('&')?, "col=")?;
        let value = percent_decode(value.trim());
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let column = if value.bytes().all(|b| b.is_ascii_digit()) {
            ColumnRef::Number(value.parse().ok().filter(|n| *n > 0)?)
        } else {
            ColumnRef::Name(value.to_owned())
        };
        Some(Self {
            row,
            column: Some(column),
        })
    }

    /// The `(record, column)` this anchor names in a table of `rows`
    /// records (the header among them when `header`) and `columns` columns,
    /// whose header cell `c` is `header_cell(c)`. A column it cannot find
    /// falls back to the first; a record outside the table names nothing.
    pub fn locate<'a>(
        &self,
        header: bool,
        rows: usize,
        columns: usize,
        header_cell: impl Fn(usize) -> &'a str,
    ) -> Option<(usize, usize)> {
        let record = self.row - 1 + usize::from(header);
        if record >= rows || columns == 0 {
            return None;
        }
        let column = match &self.column {
            Some(ColumnRef::Number(n)) => Some(n - 1).filter(|c| *c < columns),
            Some(ColumnRef::Name(name)) if header => {
                let name = name.to_lowercase();
                (0..columns).find(|c| header_cell(*c).trim().to_lowercase() == name)
            }
            _ => None,
        };
        Some((record, column.unwrap_or(0)))
    }
}

/// The fragment naming data record `row` (1-based), at `column` when given
/// (its 1-based number, or its header name when that names it alone).
pub fn fragment(row: usize, column: Option<(usize, Option<&str>)>) -> String {
    let mut out = format!("row={row}");
    if let Some((number, name)) = column {
        out.push_str("&col=");
        match name.and_then(encode_name) {
            Some(name) => out.push_str(&name),
            None => out.push_str(&number.to_string()),
        }
    }
    out
}

/// A header name as it appears in a link: `None` when only the column
/// number can name it (empty, a number, surrounding space, or a control).
fn encode_name(name: &str) -> Option<String> {
    if name.is_empty()
        || name.trim() != name
        || name.bytes().all(|b| b.is_ascii_digit())
        || name.chars().any(char::is_control)
    {
        return None;
    }
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            // Escapes, and what would end or split a wiki link.
            '%' | '|' | '[' | ']' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    Some(out)
}

fn strip_key<'a>(value: &'a str, key: &str) -> Option<&'a str> {
    let head = value.get(..key.len())?;
    head.eq_ignore_ascii_case(key).then(|| &value[key.len()..])
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn the_anchor_grammar_parses_rows_column_numbers_and_header_names() {
        let at = |row, column| Some(CellAnchor { row, column });
        assert_eq!(CellAnchor::parse("row=12"), at(12, None));
        assert_eq!(CellAnchor::parse("#ROW=3"), at(3, None));
        assert_eq!(
            CellAnchor::parse("row=12&col=2"),
            at(12, Some(ColumnRef::Number(2)))
        );
        assert_eq!(
            CellAnchor::parse("row=1&Col=Unit%20Price"),
            at(1, Some(ColumnRef::Name("Unit Price".into())))
        );
        // A name runs to the end, so a decoded `&` stays in it.
        assert_eq!(
            CellAnchor::parse("row=1&col=R&D"),
            at(1, Some(ColumnRef::Name("R&D".into())))
        );
        for not_an_anchor in [
            "Intro",
            "row=",
            "row=0",
            "row=x",
            "row=3&col=",
            "row=3&col=0",
            "row=3&sheet=2",
            "row=3x",
            "col=2",
        ] {
            assert_eq!(CellAnchor::parse(not_an_anchor), None, "{not_an_anchor}");
        }
    }

    #[test]
    fn anchors_locate_records_the_way_the_gutter_numbers_them() {
        let header = ["Name", "Unit Price", "R&D"];
        let cell = |c: usize| header[c];
        let locate = |fragment: &str, has_header| {
            CellAnchor::parse(fragment)
                .unwrap()
                .locate(has_header, 5, 3, cell)
        };
        // With a header record, `row=1` is the record below it.
        assert_eq!(locate("row=1", true), Some((1, 0)));
        assert_eq!(locate("row=1", false), Some((0, 0)));
        assert_eq!(locate("row=4&col=3", true), Some((4, 2)));
        assert_eq!(locate("row=2&col=unit price", true), Some((2, 1)));
        assert_eq!(locate("row=2&col=r%26d", true), Some((2, 2)));
        // An unknown column (or a name without a header) keeps the record.
        assert_eq!(locate("row=2&col=Nope", true), Some((2, 0)));
        assert_eq!(locate("row=2&col=Name", false), Some((1, 0)));
        assert_eq!(locate("row=2&col=9", true), Some((2, 0)));
        // A record past the end names nothing.
        assert_eq!(locate("row=5", true), None);
        assert_eq!(locate("row=5", false), Some((4, 0)));
    }

    #[test]
    fn copied_fragments_parse_back_to_their_cell() {
        assert_eq!(fragment(12, None), "row=12");
        assert_eq!(fragment(3, Some((2, Some("Price")))), "row=3&col=Price");
        assert_eq!(fragment(3, Some((2, Some("a|b]")))), "row=3&col=a%7Cb%5D");
        for name in ["", " padded", "2024", "two\nlines"] {
            assert_eq!(
                fragment(3, Some((4, Some(name)))),
                "row=3&col=4",
                "{name:?}"
            );
        }
        assert_eq!(fragment(3, Some((4, None))), "row=3&col=4");
        let header = ["id", "a|b]", "100%"];
        for (column, name) in header.iter().enumerate() {
            let copied = fragment(7, Some((column + 1, Some(name))));
            assert_eq!(
                CellAnchor::parse(&copied)
                    .unwrap()
                    .locate(true, 10, 3, |c| header[c]),
                Some((7, column)),
                "{copied}"
            );
        }
    }
}
