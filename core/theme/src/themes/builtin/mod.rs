//! Built-ins and local Rust sources use the same sparse overrides.
use crate::{Appearance, Color, Family, Overrides};
mod github;
mod graphite;
mod neutral;
mod newspaper;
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
        family("default.warm", "Warm", warm::theme),
        family("default.graphite", "Graphite", graphite::theme),
        family("default.github", "GitHub", github::theme),
        family("default.newspaper", "Newspaper", newspaper::theme),
    ]
}
