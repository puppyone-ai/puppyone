//! One native status item for the desktop process. The OS callbacks only
//! enqueue commands. They must never re-enter the application's UI context.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Tray;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub use win32::Tray;

// Keep the application in its ordinary window lifecycle on platforms
// without a native tray. Never claim installation succeeded on these hosts.
#[cfg(not(any(target_os = "macos", windows)))]
pub struct Tray;

#[cfg(not(any(target_os = "macos", windows)))]
impl Tray {
    pub fn install(_: &Menu, _: async_channel::Sender<Action>) -> Option<Self> {
        None
    }

    pub fn update(&mut self, _: &Menu) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Idle,
    Active,
    Screen,
    Paused,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    NewChat,
    Settings,
    Pause(bool),
    Login(bool),
    Background(bool),
    Quit,
    StopAndQuit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Separator,
    Label(String),
    Item(String, Action, bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub tooltip: String,
    pub badge: Badge,
    pub rows: Vec<Row>,
}

// Use the actual two-tone folder mark. In a menu bar template the dark
// outline and facial details are transparent, showing the system material.
#[cfg(any(target_os = "macos", windows))]
fn icon(badge: Badge) -> Option<Vec<u8>> {
    use resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg,
    };
    let svg = include_bytes!("../../../../../../assets/brand/puppy-dark.svg");
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(48, 48)?;
    let scale = 48. / tree.size().width();
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let dot = match badge {
        Badge::Idle => None,
        Badge::Active => Some([35, 155, 255, 255]),
        Badge::Screen => Some([255, 119, 25, 255]),
        Badge::Warning => Some([242, 161, 21, 255]),
        Badge::Paused => Some([142, 145, 150, 255]),
    };
    for (i, p) in pixmap.data_mut().chunks_exact_mut(4).enumerate() {
        let x = (i % 48) as i32;
        let y = (i / 48) as i32;
        if let Some(color) = dot {
            let r = (x - 39).pow(2) + (y - 9).pow(2);
            if r <= 100 {
                p.copy_from_slice(if r <= 49 { &color } else { &[0; 4] });
                continue;
            }
        }
        if cfg!(target_os = "macos") && dot.is_none() {
            let a = ((p[0].saturating_sub(14) as u16 * 255) / 223).min(255) as u8;
            p.copy_from_slice(&[0, 0, 0, a]);
        }
    }
    pixmap.encode_png().ok()
}
