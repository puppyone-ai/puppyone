use super::integration_tests::{owner, sample_pdf};
use super::*;

#[test]
fn a_document_opens_and_renders_pages_when_the_engine_is_installed() {
    assert!(
        library_path().is_some(),
        "PDFium missing: run tools/fetch-pdfium.py"
    );
    let (tx, rx) = async_channel::unbounded();
    let document = Document::open(Source::Bytes(sample_pdf()), 1 << 20, owner(), tx);
    match rx.recv_blocking().unwrap() {
        Reply::Opened { sizes, .. } => assert_eq!(
            sizes,
            vec![PageSize {
                width: 200.,
                height: 100.
            }]
        ),
        _ => panic!("expected the page sizes"),
    }
    document.render(0, 400, 7);
    loop {
        match rx.recv_blocking().unwrap() {
            Reply::Metadata(_) => continue,
            Reply::Page(bitmap) => {
                assert_eq!(
                    (bitmap.page, bitmap.width, bitmap.height, bitmap.generation),
                    (0, 400, 200, 7)
                );
                assert_eq!(bitmap.bgra.len(), 400 * 200 * 4);
                let i = ((100 * 400) + 200) * 4;
                assert!(
                    bitmap.bgra[i] > 200 && bitmap.bgra[i + 2] < 60,
                    "{:?}",
                    &bitmap.bgra[i..i + 4]
                );
                break;
            }
            _ => panic!("expected a page bitmap"),
        }
    }
}
