use super::convert;
use core::prelude::v1::test;

#[test]
fn formulas_read_as_text() {
    assert_eq!(convert(r"E = mc^2"), "E = mc²");
    assert_eq!(convert(r"\alpha_i + \beta^{n+1}"), "αᵢ + βⁿ⁺¹");
    assert_eq!(convert(r"\frac{a+b}{2}"), "(a + b)⁄2");
    assert_eq!(convert(r"\sqrt{x}"), "√x");
    assert_eq!(convert(r"x \in \mathbb{R}"), "x ∈ ℝ");
    assert_eq!(convert(r"\sum_{i=1}^{n} i"), "∑ᵢ₌₁ⁿ i");
    assert_eq!(convert(r"\sin \theta \leq 1"), "sin θ ≤ 1");
    assert_eq!(convert(r"\unknown"), r"\unknown");
}

#[test]
fn unclosed_groups_ending_with_backslash_never_panic() {
    for formula in [
        r"x^{\",
        r"\frac{\",
        r"\sqrt{\",
        r"\sqrt[3\",
        r"\mathbb{\",
        r"x_{\",
        r"\",
    ] {
        let text = convert(formula);
        assert!(
            !text.is_empty(),
            "formula {formula:?} should produce displayable fallback text"
        );
    }
}

#[test]
fn deeply_nested_tex_groups_and_fractions_never_stack_overflow() {
    let mut nested_frac = "x".to_owned();
    let mut nested_braces = "x".to_owned();
    let mut braceless_frac = String::new();
    for _ in 0..200 {
        nested_frac = format!(r"{{\frac{{{nested_frac}}}{{2}}}}");
        nested_braces = format!("{{{nested_braces}}}");
        braceless_frac.push_str(r"\frac ");
    }
    braceless_frac.push_str("a b");

    // Run inside a constrained stack thread to prove recursion stays bounded at `MAX_TEX_DEPTH`.
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || {
            let a = convert(&nested_frac);
            let b = convert(&nested_braces);
            let c = convert(&braceless_frac);
            assert!(!a.is_empty() && a.contains('x'));
            assert_eq!(b, "x");
            assert!(!c.is_empty());
        })
        .unwrap();
    handle.join().unwrap();
}
