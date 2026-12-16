//! Small, inert samples read from an already painted window. These never
//! contain a layout, path, expression or code. An older SDK can omit them.
use super::{
    super::{Handle, skin::Installed},
    draft::Swatches,
};
use gpui::App;
use po_ui_templates::surface::{Region, Slot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::features::ui_templates) struct Sample {
    pub colors: Swatches,
    pub face: [String; 2],
    pub radius: [u8; 2],
}
impl Sample {
    pub fn read(installed: &Installed) -> Self {
        let mut sample = Self::default();
        let key = installed
            .family
            .as_ref()
            .map(|f| f.id.as_str())
            .unwrap_or(crate::theme::DEFAULT_PACK);
        for i in 0..2 {
            let t = crate::theme::pack_theme(key, i == 1).with_agent_stage(true);
            sample.colors.0[i] = [
                t.canvas,
                t.sidebar,
                t.text,
                t.accent,
                t.user_bubble,
                t.success,
            ]
            .map(|c| Some(u32::from(c)));
            let skin = installed.appearance(i == 1);
            if let Some(body) = skin.root(Region::UserMessage).find(Slot::Body) {
                sample.face[i] = body.paint.family().unwrap_or_default().to_owned();
                sample.radius[i] = body.paint.radius_px().unwrap_or_default();
            }
        }
        sample
    }
    // Two rows of six RGBA values, one radius and one length-prefixed
    // system font name. A partial frame never updates the editor.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = b"POC1".to_vec();
        for i in 0..2 {
            for c in self.colors.0[i] {
                out.extend_from_slice(&c.unwrap_or_default().to_be_bytes());
            }
            if self.face[i].len() > 255 {
                return Vec::new();
            }
            out.extend_from_slice(&[self.radius[i], self.face[i].len() as u8]);
            out.extend_from_slice(self.face[i].as_bytes());
        }
        out
    }
    pub fn decode(mut bytes: &[u8]) -> Option<Self> {
        bytes = bytes.strip_prefix(b"POC1")?;
        let mut sample = Self::default();
        for i in 0..2 {
            for c in &mut sample.colors.0[i] {
                *c = Some(u32::from_be_bytes(bytes.split_off(..4)?.try_into().ok()?));
            }
            sample.radius[i] = *bytes.split_off_first()?;
            let n = *bytes.split_off_first()? as usize;
            let name = std::str::from_utf8(bytes.split_off(..n)?).ok()?;
            if name.chars().any(char::is_control) || name.chars().count() > 64 {
                return None;
            }
            sample.face[i] = name.to_owned();
        }
        bytes.is_empty().then_some(sample)
    }
}

pub(crate) fn first_frame(cx: &App) -> Vec<u8> {
    if let Some(handle) = cx.try_global::<Handle>() {
        let store = handle.0.read(cx);
        if let Some(id) = &store.author
            && id.starts_with("creative-")
            && let Some(installed) = store.catalog.bundles.get(id)
        {
            return Sample::read(installed).encode();
        }
    }
    b"ready".to_vec()
}
