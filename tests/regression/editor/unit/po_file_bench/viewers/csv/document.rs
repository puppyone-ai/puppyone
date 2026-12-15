use super::*;

fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
        .collect()
}

/// `csvDocument.test.ts` with the product's inputs: quoted delimiters,
/// escaped quotes and multiline cells; a snapshot that reparses to the
/// same cells; the delimiter policy; malformed quoted source keeps its
/// cells; newline and BOM conventions survive an edit; a terminal empty
/// one-column record survives; normalization, header inference and
/// column labels.
#[test]
fn the_product_document_cases_parse_and_serialize_alike() {
    let p = parse(
        "name,notes\n\"Ada, A.\",\"said \"\"hello\"\"\non two lines\"",
        Delimiter::Comma,
    );
    assert_eq!(
        p.rows,
        rows(&[
            &["name", "notes"],
            &["Ada, A.", "said \"hello\"\non two lines"]
        ])
    );
    assert_eq!(
        (
            p.layout.line_ending,
            p.layout.trailing_line_ending,
            p.layout.utf8_bom
        ),
        (LineEnding::Lf, false, false)
    );

    let cells = rows(&[
        &["plain", "comma,value", "quote \" value"],
        &["line\nbreak", " padded ", ""],
    ]);
    let snapshot = stringify(&cells, Delimiter::Comma, Layout::default(), false);
    assert_eq!(
        snapshot,
        "plain,\"comma,value\",\"quote \"\" value\"\n\"line\nbreak\",\" padded \","
    );
    assert_eq!(parse(&snapshot, Delimiter::Comma).rows, cells);

    assert_eq!(infer_delimiter("table.tsv", "a,b\tc,d"), Delimiter::Tab);
    assert_eq!(infer_delimiter("table.csv", "a\tb\nc\td"), Delimiter::Tab);
    assert_eq!(infer_delimiter("table.csv", "a,b\nc,d"), Delimiter::Comma);

    let malformed = parse("a,\"unfinished", Delimiter::Comma);
    assert_eq!(malformed.rows, rows(&[&["a", "unfinished"]]));
    assert_eq!(malformed.unclosed_quote, Some(0));

    let parsed = parse("\u{FEFF}a,b\r\nc,d\r\n", Delimiter::Comma);
    assert_eq!(
        stringify(
            &rows(&[&["updated", "b"], &["c", "d"]]),
            Delimiter::Comma,
            parsed.layout,
            false
        ),
        "\u{FEFF}updated,b\r\nc,d\r\n"
    );

    let terminal = rows(&[&["value"], &[""]]);
    let snapshot = stringify(&terminal, Delimiter::Comma, Layout::default(), true);
    assert_eq!(snapshot, "value\n\"\"");
    assert_eq!(parse(&snapshot, Delimiter::Comma).rows, terminal);

    assert_eq!(
        normalize(rows(&[&["a"], &["b", "c"]])),
        rows(&[&["a", ""], &["b", "c"]])
    );
    for (table, header) in [
        (rows(&[&["Name", "Count"], &["Ada", "2"]]), true),
        (
            rows(&[&["Name", "Email"], &["Ada", "ada@example.com"]]),
            true,
        ),
        (
            rows(&[
                &["Column 1", "Column 2", "Column 3"],
                &["", "", ""],
                &["", "", ""],
            ]),
            true,
        ),
        (rows(&[&["Name", "City"], &["Ada", "London"]]), false),
        (rows(&[&["Alice", "London"], &["Bob", "Paris"]]), false),
        (rows(&[&["Alice", "London"], &["", ""]]), false),
        (rows(&[&["Name", "Name"], &["Ada", "Lovelace"]]), false),
    ] {
        assert_eq!(infer_header(&table), header, "{table:?}");
    }
    assert_eq!(
        (column_label(0), column_label(26)),
        ("A".into(), "AA".into())
    );
}

#[test]
fn parse_and_stringify_round_trip_with_layout() {
    let text = "\u{FEFF}a,\"b, c\",\"say \"\"hi\"\"\"\r\n1,2,3\r\n";
    let p = parse(text, Delimiter::Comma);
    assert_eq!(
        p.rows,
        vec![vec!["a", "b, c", "say \"hi\""], vec!["1", "2", "3"]]
    );
    assert_eq!(
        p.layout,
        Layout {
            line_ending: LineEnding::CrLf,
            trailing_line_ending: true,
            utf8_bom: true,
            quote_style: QuoteStyle::Minimal,
        }
    );
    assert_eq!(stringify(&p.rows, Delimiter::Comma, p.layout, true), text);
    assert_eq!(parse("\"open", Delimiter::Comma).unclosed_quote, Some(0));
    assert_eq!(
        parse("a,b\n1,\"open\n2,3\n", Delimiter::Comma).unclosed_quote,
        Some(1)
    );
    assert_eq!(parse("", Delimiter::Comma).rows, vec![vec![""]]);
    assert_eq!(
        stringify(
            &[vec!["".into()]],
            Delimiter::Comma,
            Layout::default(),
            true
        ),
        "\"\""
    );
}

#[test]
fn inference_follows_the_product_rules() {
    assert_eq!(infer_delimiter("x.tsv", "a,b"), Delimiter::Tab);
    assert_eq!(infer_delimiter("x.csv", "a\tb\tc\nd,e"), Delimiter::Tab);
    let rows = parse(
        include_str!("../../../../../../../fixtures/editor/sample.csv"),
        Delimiter::Comma,
    )
    .rows;
    assert!(infer_header(&rows));
    assert!(!infer_header(&[
        vec!["1".into(), "2".into()],
        vec!["3".into(), "4".into()]
    ]));
    assert_eq!(
        (column_label(0), column_label(25), column_label(26)),
        ("A".into(), "Z".into(), "AA".into())
    );
}

#[test]
fn untouched_records_keep_exact_bytes_and_modified_records_follow_quote_style() {
    // Quoting quirks: unnecessary quotes on row 0/2, mid-token quote on row 2.
    let src = "\"id\",\"name\"\n\"1\",\"alice\"\n\"2\",bo\"b\n";
    let parsed = parse(src, Delimiter::Comma);
    assert_eq!(
        parsed.layout.quote_style,
        QuoteStyle::Always { quote_empty: false }
    );
    let mut rows = normalize(parsed.rows);
    let mut raw = parsed.raw;
    // Modify only row 1: row 0 and row 2 stay untouched!
    rows[1][1] = "alicia".into();
    raw[1] = None;
    let out = stringify_records(
        rows.iter().zip(&raw).map(|(r, raw)| RecordOut {
            cells: r.iter().map(String::as_str),
            len: r.len(),
            raw: raw.as_deref(),
            canonical: false,
        }),
        rows.len(),
        Delimiter::Comma,
        parsed.layout,
        true,
    );
    assert_eq!(out, "\"id\",\"name\"\n\"1\",\"alicia\"\n\"2\",bo\"b\n");
}

/// Deterministic PRNG (xorshift64*) for property testing (`CS-31`).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, bound: usize) -> usize {
        (self.next() as usize) % bound.max(1)
    }
    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

fn random_cell(rng: &mut Rng, ending: &str) -> String {
    let len = rng.below(10);
    let mut s = String::new();
    for _ in 0..len {
        match rng.below(11) {
            0 => s.push(','),
            1 => s.push('\t'),
            2 => s.push('"'),
            3 => s.push_str(ending),
            4 => s.push(' '),
            5 => s.push_str("42"),
            6 => s.push_str("你好"),
            _ => s.push((b'a' + rng.below(26) as u8) as char),
        }
    }
    s
}

fn encode_quirky_field(value: &str, delimiter: Delimiter, rng: &mut Rng) -> String {
    let force_quote = rng.coin();
    if force_quote || must_quote(value, delimiter) || value.is_empty() && rng.coin() {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// `CS-31`: randomized round-trip property tests across 250 seeds.
#[test]
fn property_round_trip_preserves_untouched_bytes_and_edited_values() {
    for seed in 1..=250u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let delimiter = if rng.coin() {
            Delimiter::Comma
        } else {
            Delimiter::Tab
        };
        let line_ending = match rng.below(3) {
            0 => LineEnding::Lf,
            1 => LineEnding::CrLf,
            _ => LineEnding::Cr,
        };
        let trailing = rng.coin();
        let bom = rng.coin();
        let cols = 1 + rng.below(6);
        let row_count = 2 + rng.below(14);
        let ending = line_ending.as_str();

        let mut raw_records = Vec::with_capacity(row_count);
        for r in 0..row_count {
            let this_cols = if cols > 1 && rng.below(5) == 0 {
                1 + rng.below(cols)
            } else {
                cols
            };
            let mut rec = String::new();
            for c in 0..this_cols {
                if c > 0 {
                    rec.push(delimiter.char());
                }
                let mut val = random_cell(&mut rng, ending);
                // Avoid an unquoted empty last record on a 1-col non-trailing table,
                // which in raw CSV text is indistinguishable from a trailing newline.
                if !trailing && r + 1 == row_count && this_cols == 1 && val.is_empty() {
                    val.push('x');
                }
                let encoded = if !trailing && r + 1 == row_count && this_cols == 1 && val.is_empty()
                {
                    "\"\"".to_owned()
                } else {
                    encode_quirky_field(&val, delimiter, &mut rng)
                };
                rec.push_str(&encoded);
            }
            if !trailing && r + 1 == row_count && rec.is_empty() {
                rec = "\"\"".to_owned();
            }
            raw_records.push(rec);
        }
        let mut text = String::new();
        if bom {
            text.push('\u{FEFF}');
        }
        text.push_str(&raw_records.join(ending));
        if trailing {
            text.push_str(ending);
        }

        let parsed = parse(&text, delimiter);
        assert_eq!(parsed.unclosed_quote, None, "seed {seed}");
        assert_eq!(parsed.raw.len(), raw_records.len(), "seed {seed}");
        for (idx, orig) in raw_records.iter().enumerate() {
            assert_eq!(
                parsed.raw[idx].as_deref(),
                Some(orig.as_str()),
                "seed {seed} row {idx}"
            );
        }

        let width = parsed.rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let mut rows = normalize(parsed.rows);
        let mut raws = parsed.raw;
        let mut touched = vec![false; rows.len()];

        // Edit a random subset of cells and optionally insert a new row.
        let edits = 1 + rng.below(5);
        for _ in 0..edits {
            let r = rng.below(rows.len());
            let c = rng.below(width);
            rows[r][c] = random_cell(&mut rng, ending);
            raws[r] = None;
            touched[r] = true;
        }
        if rng.coin() {
            let at = rng.below(rows.len() + 1);
            let new_row: Vec<String> = (0..width).map(|_| random_cell(&mut rng, ending)).collect();
            rows.insert(at, new_row);
            raws.insert(at, None);
            touched.insert(at, true);
        }

        let serialized = stringify_records(
            rows.iter()
                .zip(&raws)
                .zip(&touched)
                .map(|((r, raw), &is_touched)| RecordOut {
                    cells: r.iter().map(String::as_str),
                    len: r.len(),
                    raw: raw.as_deref(),
                    canonical: is_touched && raw.is_none() && rng.coin(),
                }),
            rows.len(),
            delimiter,
            parsed.layout,
            true,
        );

        let reparsed = parse(&serialized, delimiter);
        assert_eq!(reparsed.unclosed_quote, None, "seed {seed}");
        assert_eq!(reparsed.rows.len(), rows.len(), "seed {seed}");
        let reparsed_norm = normalize(reparsed.rows);
        for r in 0..rows.len() {
            if !touched[r] {
                // Untouched records MUST match their original raw bytes byte-for-byte!
                assert_eq!(
                    reparsed.raw[r].as_deref(),
                    raws[r].as_deref(),
                    "seed {seed} untouched row {r} changed bytes"
                );
            } else {
                // Modified / inserted records MUST re-parse to exact edited cell values!
                assert_eq!(
                    &reparsed_norm[r][..width],
                    &rows[r][..width],
                    "seed {seed} modified row {r} value mismatch"
                );
            }
        }
    }
}
