use super::*;
use core::prelude::v1::test;

#[test]
fn locate_element_lines_resolves_ids_nested_cards_and_void_elements() {
    let html = "\
<!DOCTYPE html>
<html>
<body>
  <header id=\"hero\" class=\"top-bar\">
    <h1>Quarterly Report</h1>
  </header>
  <section class=\"grid\">
    <div class=\"card metric\">
      <span>Revenue</span>
    </div>
    <div class=\"card metric highlight\">
      <span>ARR Growth +42%</span>
      <p>Strong enterprise expansion</p>
    </div>
  </section>
  <img id=\"chart-img\" src=\"chart.png\">
</body>
</html>";

    assert_eq!(
        locate_element_lines(html, "header", "hero", &["top-bar".into()], "Quarterly", 0),
        Some((4, 6))
    );
    assert_eq!(
        locate_element_lines(
            html,
            "div",
            "",
            &["card".into(), "highlight".into()],
            "ARR Growth +42%",
            1
        ),
        Some((11, 14))
    );
    assert_eq!(
        locate_element_lines(html, "img", "chart-img", &[], "", 0),
        Some((16, 16))
    );
}

#[test]
fn injected_bundle_contains_controller_and_no_raw_closing_script_hazard() {
    let bundle = injected_head_bundle();
    assert!(bundle.contains("__puppyoneHtmlTools"));
    assert!(bundle.contains("__po_pen_canvas"));
    assert_eq!(bundle.matches("</script>").count(), 1);
}
