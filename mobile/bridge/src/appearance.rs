//! The renderer needs geometry and display labels. It never needs to
//! infer a computer identity from an asset name or from a sample account.
use po_client::application::computers::identity::{
    COMPUTER_COLORS, CloudAppearancePool, CloudNames, ComputerShape,
};
use po_client::cloud_access::projects::{format_hex_color, parse_hex_color};
use po_platform::localization::t;

#[derive(uniffi::Record)]
pub struct ComputerMarkInfo {
    pub id: String,
    pub nickname: String,
    pub name: String,
    pub year: u16,
    pub screen: Option<Vec<f32>>,
    pub led: Option<Vec<f32>>,
}

#[derive(uniffi::Record)]
pub struct ComputerMarks {
    pub shapes: Vec<ComputerMarkInfo>,
    pub picker_order: Vec<String>,
    pub colors: Vec<String>,
}

#[uniffi::export]
pub fn computer_marks() -> ComputerMarks {
    ComputerMarks {
        shapes: ComputerShape::ALL
            .into_iter()
            .map(|shape| ComputerMarkInfo {
                id: shape.id().to_owned(),
                nickname: t(shape.label_key()).to_owned(),
                name: shape.real_name().to_owned(),
                year: shape.year(),
                screen: shape.screen().map(|(x, y, w, h)| vec![x, y, w, h]),
                led: shape.led().map(|(x, y)| vec![x, y]),
            })
            .collect(),
        picker_order: ComputerShape::CLOUD_PICKER_ORDER
            .map(|s| s.id().to_owned())
            .into(),
        colors: COMPUTER_COLORS.map(format_hex_color).into(),
    }
}

#[derive(uniffi::Record)]
pub struct AppearanceInUse {
    pub shape: String,
    pub color: String,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct AppearanceSuggestions {
    pub shapes: Vec<String>,
    pub color: String,
    pub names: std::collections::HashMap<String, String>,
}

/// A suggestion is disposable. Once submitted, the bound creation intent
/// owns the displayed values even if the catalog changes before a retry.
#[uniffi::export]
pub fn suggest_appearance(cloud: Vec<AppearanceInUse>) -> AppearanceSuggestions {
    let shapes = cloud
        .iter()
        .filter_map(|c| ComputerShape::parse_id(&c.shape))
        .collect();
    let colors = cloud
        .iter()
        .filter_map(|c| parse_hex_color(&c.color))
        .collect();
    let pool = CloudAppearancePool::new(&shapes, &colors, None);
    let names = CloudNames::from_visible(cloud.iter().map(|c| c.name.as_str()));
    AppearanceSuggestions {
        shapes: pool.shapes.iter().map(|s| s.id().to_owned()).collect(),
        color: format_hex_color(pool.colors[0]),
        names: ComputerShape::CLOUD_PICKER_ORDER
            .into_iter()
            .map(|s| (s.id().to_owned(), names.suggest(t(s.label_key()))))
            .collect(),
    }
}
