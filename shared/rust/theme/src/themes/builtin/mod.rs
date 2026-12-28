//! Built-ins and local Rust sources use the same sparse overrides.
use crate::{Appearance, Color, Family, Length, Overrides};
#[path = "../../../../../../styles/default/variants/github.rs"]
mod github;
#[path = "../../../../../../styles/default/variants/graphite.rs"]
mod graphite;
mod neutral;
#[path = "../../../../../../styles/default/variants/newspaper.rs"]
mod newspaper;
#[path = "../../../../../../styles/default/variants/warm.rs"]
mod warm;

fn family(id: &str, name: &str, apply: fn(&mut Overrides<Color>, bool)) -> Family {
    let themes = [false, true]
        .map(|dark| {
            let mut t = Overrides::default();
            apply(&mut t, dark);
            t.into_entry(Appearance::from_dark(dark), std::convert::identity)
        })
        .into();
    Family {
        id: id.into(),
        name: name.into(),
        author: Some("PuppyOne".into()),
        themes,
    }
}

pub(super) fn families() -> Vec<Family> {
    vec![
        family("default.neutral", "Neutral", neutral::theme),
        family("default.warm", "Warm", |t, dark| {
            warm::apply(t, dark, Color::from_packed)
        }),
        family("default.graphite", "Graphite", |t, dark| {
            graphite::apply(t, dark, Color::from_packed)
        }),
        family("default.github", "GitHub", |t, dark| {
            github::apply(t, dark, Color::from_packed)
        }),
        family("default.newspaper", "Newspaper", |t, dark| {
            newspaper::apply(t, dark, Color::from_packed)
        }),
    ]
}
