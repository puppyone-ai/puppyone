use super::*;

/// `csvViewPreferences.test.ts`: header interpretation and row numbers
/// are kept per document without disturbing each other or a sibling
/// document; a malformed store or a missing document id reads as empty
/// and writes nothing; column widths come back only for the same
/// delimiter and column count.
#[test]
fn view_state_is_per_document_and_fails_open() {
    let mut entries = Vec::new();
    let read = |entries: &[(String, Entry)], key: &str| {
        entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, e)| e.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        read(&entries, "/vault/one.csv").first_record_as_header,
        None
    );
    merge(
        &mut entries,
        "/vault/one.csv",
        |e| e.first_record_as_header = Some(true),
        1.,
    );
    merge(
        &mut entries,
        "/vault/two.csv",
        |e| e.first_record_as_header = Some(false),
        2.,
    );
    merge(
        &mut entries,
        "/vault/one.csv",
        |e| e.show_row_numbers = Some(false),
        3.,
    );
    merge(
        &mut entries,
        "/vault/three.csv",
        |e| e.show_row_numbers = Some(true),
        4.,
    );
    let one = read(&entries, "/vault/one.csv");
    assert_eq!(
        (one.first_record_as_header, one.show_row_numbers),
        (Some(true), Some(false))
    );
    assert_eq!(
        read(&entries, "/vault/two.csv").first_record_as_header,
        Some(false)
    );
    let three = read(&entries, "/vault/three.csv");
    assert_eq!(
        (three.first_record_as_header, three.show_row_numbers),
        (None, Some(true))
    );
    merge(
        &mut entries,
        "/vault/one.csv",
        |e| e.first_record_as_header = Some(false),
        5.,
    );
    assert_eq!(
        read(&entries, "/vault/one.csv").show_row_numbers,
        Some(false)
    );

    assert!(parse(&json!("not-json")).is_empty());
    assert_eq!(normalize("  "), None);
    assert_eq!(read_missing(), Entry::default());

    merge(
        &mut entries,
        "/vault/table.csv",
        |e| e.column_layout = Some((Delimiter::Comma, vec![144., 260.])),
        6.,
    );
    let table = read(&entries, "/vault/table.csv");
    assert_eq!(
        table.widths_for(Delimiter::Comma, 2),
        Some(&[144., 260.][..])
    );
    assert_eq!(table.widths_for(Delimiter::Tab, 2), None);
    assert_eq!(table.widths_for(Delimiter::Comma, 3), None);
}

fn read_missing() -> Entry {
    read("")
}

#[test]
fn the_store_round_trips_and_drops_malformed_entries() {
    let value = json!({
        "a": { "firstRecordAsHeader": false, "updatedAt": 2 },
        "b": { "columnLayout": { "delimiter": "\t", "widths": [120, 96] }, "showRowNumbers": true, "updatedAt": 1 },
        "c": { "columnLayout": { "delimiter": ";", "widths": [120] }, "updatedAt": 3 },
        "d": { "columnLayout": { "delimiter": ",", "widths": [120, -1] }, "showRowNumbers": "yes" },
        "e": []
    });
    let mut entries = parse(&value);
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        entries.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert_eq!(
        entries[1].1.column_layout,
        Some((Delimiter::Tab, vec![120., 96.]))
    );
    assert_eq!(parse(&serialize(&entries)), entries);
}

#[test]
fn merging_stamps_the_entry_and_keeps_the_most_recent() {
    let mut entries: Vec<(String, Entry)> = (0..MAX_ENTRIES)
        .map(|i| {
            (
                format!("doc{i}"),
                Entry {
                    show_row_numbers: Some(true),
                    updated_at: i as f64,
                    ..Entry::default()
                },
            )
        })
        .collect();
    merge(
        &mut entries,
        "new",
        |e| e.first_record_as_header = Some(true),
        1e9,
    );
    assert_eq!(entries.len(), MAX_ENTRIES);
    assert_eq!(entries[0].0, "new");
    assert!(!entries.iter().any(|(k, _)| k == "doc0"));
    merge(
        &mut entries,
        "doc5",
        |e| e.show_row_numbers = Some(false),
        2e9,
    );
    assert_eq!(
        entries[0].1,
        Entry {
            show_row_numbers: Some(false),
            updated_at: 2e9,
            ..Entry::default()
        }
    );
}
