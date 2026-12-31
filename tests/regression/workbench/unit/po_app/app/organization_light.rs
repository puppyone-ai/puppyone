//! The rising light against the numbers it shares with the Web workbench.
use super::*;
use crate::theme;
use serde_json::Value;

fn shared() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/workspace/organization-light.json"
    )))
    .unwrap()
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap() as f32
}

#[test]
fn moves_like_the_web_light() {
    for wanted in shared()["moments"].as_array().unwrap() {
        let moment = Moment::at(number(&wanted["t"]));
        assert!((moment.front - number(&wanted["front"])).abs() < 0.5, "{wanted}: {moment:?}");
        for (light, wanted) in moment.lights.iter().zip(wanted["lights"].as_array().unwrap()) {
            assert!((light - number(wanted)).abs() < 0.002, "{wanted}: {moment:?}");
        }
    }
}

#[test]
fn is_painted_like_the_web_light() {
    for wanted in shared()["lights"].as_array().unwrap() {
        let dark = wanted["dark"].as_bool().unwrap();
        let hues = theme::space_light(wanted["tone"].as_u64().unwrap() as usize, dark);
        for (hue, wanted) in hues.iter().zip(wanted["colors"].as_array().unwrap()) {
            for (channel, wanted) in channels(*hue).into_iter().zip(wanted.as_array().unwrap()) {
                assert!((channel - number(wanted)).abs() < 0.002, "{hue:?} for {wanted}");
            }
        }
        let pictures = PICTURES.map(|t| (t, picture(hues, dark, t)));
        for texel in wanted["texels"].as_array().unwrap() {
            let t = number(&texel["t"]);
            let (_, pixels) = pictures.iter().find(|(at, _)| *at == t).unwrap();
            let place = |axis: &str| texel[axis].as_u64().unwrap() as usize;
            let at = (place("row") * TEXELS.0 as usize + place("column")) * 4;
            let wanted: Vec<_> = texel["rgba"].as_array().unwrap().iter().map(number).collect();
            let [b, g, r, a] = [0, 1, 2, 3].map(|i| f32::from(pixels[at + i]));
            for (channel, wanted) in [r, g, b, a].into_iter().zip(&wanted) {
                assert!((channel - wanted).abs() <= 1.5, "{texel}: {:?}", [r, g, b, a]);
            }
        }
    }
}

/// Neither end of the way may jump: the old workspace is whole when the light
/// sets off, and nothing of it or of the light is left when it is gone.
#[test]
fn starts_and_ends_without_a_trace() {
    let (first, last) = (Moment::at(0.), Moment::at(1.));
    for x in [0., APEX, SHEET.0 / 2., SHEET.0] {
        assert!(first.edge(x).start > SHEET.1, "{x}: {:?}", first.edge(x));
        assert!(last.edge(x).end < 0., "{x}: {:?}", last.edge(x));
    }
    assert_eq!((first.lights, last.lights), ([0.; 2], [0.; 2]));
}

/// The picture is a rectangle in the middle of the window; its top and bottom
/// may not show.
#[test]
fn has_no_visible_picture_edge() {
    let row = TEXELS.0 as usize * 4;
    for dark in [true, false] {
        for t in PICTURES {
            let pixels = picture(theme::space_light(0, dark), dark, t);
            assert_eq!(pixels.len(), row * TEXELS.1 as usize);
            for edge in [&pixels[..row], &pixels[pixels.len() - row..]] {
                assert!(edge.iter().skip(3).step_by(4).all(|alpha| *alpha == 0));
            }
        }
    }
}
