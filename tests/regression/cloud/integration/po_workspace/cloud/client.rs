use super::*;

#[test]
fn imports_large_files_in_bounded_chunks_and_verifies_the_final_receipt() {
    use crate::workspace::local::{ImportSource, Workspace};
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("movie");
    let bytes = vec![42; 8 * 1024 * 1024 + 1];
    std::fs::write(&source, &bytes).unwrap();
    let ImportSource::Large(mut file, opened) =
        Workspace::read_import_source(&source, Limits::CLOUD.text_bytes).unwrap()
    else {
        panic!("expected a streaming source")
    };
    let mut seen = vec![];
    let mut id = None;
    send_chunks(&mut file, &opened, |body| {
        assert_eq!(
            id.get_or_insert(body["upload_id"].clone()),
            &body["upload_id"]
        );
        assert_eq!(body["offset"], seen.len());
        assert_eq!(body["total_bytes"], bytes.len());
        let part = STANDARD
            .decode(body["content_base64"].as_str().unwrap())
            .unwrap();
        assert!(part.len() <= 4 * 1024 * 1024);
        seen.extend(part);
        Ok(json!({"size":seen.len(),"revision":model::digest(&seen)}))
    })
    .unwrap();
    assert_eq!(seen, bytes);
    let error = send_chunks(&mut file, &opened, |body| {
        Ok(json!({"size":(body["offset"].as_u64().unwrap() + 4 * 1024 * 1024).min(opened.len()),"revision":"incorrect"}))
    }).unwrap_err();
    assert_eq!(error.kind, ErrorKind::OutcomeUnknown);
}

#[test]
fn imports_enforce_the_decimal_gigabyte_ceiling_without_reading_the_whole_file() {
    use crate::workspace::local::{ImportSource, Workspace};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("movie");
    let file = std::fs::File::create(&source).unwrap();
    file.set_len(1_000_000_000).unwrap();
    assert!(matches!(
        Workspace::read_import_source(&source, Limits::CLOUD.text_bytes),
        Ok(ImportSource::Large(_, _))
    ));
    file.set_len(1_000_000_001).unwrap();
    assert!(Workspace::read_import_source(&source, Limits::CLOUD.text_bytes).is_err());
}
