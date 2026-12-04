//! Multimodal image staging helpers for [`super::conversation::CloudAgentConversation`].
//!
//! Validates clipboard-pasted and file-picked images against
//! [`MachineCapabilities::cloud_hosted()`] from `po-contracts` before staging
//! them onto the shared 40px composer thumbnail shelf.
use crate::agent::contract::dto::{DraftReference, ReferenceKind, ReferenceStatus};
use crate::agent::contract::session_port::{
    AttachmentKind, InlineAttachment, MachineCapabilities,
};
use crate::ui::form_input::PastedFiles;
use crate::workspace::cloud::agent::CloudAttachment;
use base64::Engine as _;
use gpui::ImageFormat;
use std::collections::HashMap;

/// Outcome of staging a batch of pasted or picked images into a Cloud draft.
pub(super) struct StageOutcome {
    pub added: bool,
    pub notice: Option<String>,
}

/// Validates and stages a single image byte payload into `references`,
/// `images`, and `previews`.
pub(super) fn stage_image_bytes(
    name: String,
    mime_type: String,
    bytes: &[u8],
    next_ref_id: &mut u64,
    references: &mut Vec<DraftReference>,
    images: &mut HashMap<String, CloudAttachment>,
    previews: &mut HashMap<String, String>,
) -> Result<(), String> {
    let caps = MachineCapabilities::cloud_hosted();
    if images.len() >= caps.attachments.max_images {
        return Err(format!(
            "At most {} images can be attached per message.",
            caps.attachments.max_images
        ));
    }
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    let inline = InlineAttachment {
        kind: AttachmentKind::Image,
        name: name.clone(),
        mime_type: mime_type.clone(),
        data_base64: data_base64.clone(),
    };
    inline
        .validate_image(caps.attachments.max_image_bytes)
        .map_err(|err| err.message)?;

    let id = format!("cloud-img-{}", *next_ref_id);
    *next_ref_id += 1;
    let preview = format!("data:{mime_type};base64,{data_base64}");
    previews.insert(id.clone(), preview);
    images.insert(
        id.clone(),
        CloudAttachment {
            kind: "image".into(),
            name: name.clone(),
            mime_type: mime_type.clone(),
            data_base64,
        },
    );
    references.push(DraftReference {
        id,
        kind: ReferenceKind::StagedAttachment,
        display_name: name,
        mime: Some(mime_type),
        size: Some(bytes.len() as f64),
        status: ReferenceStatus::Ready,
        ..Default::default()
    });
    Ok(())
}

/// Stages clipboard images and image file paths from [`PastedFiles`] into a
/// Cloud draft, enforcing MIME allowlists, byte caps, and per-turn count limits.
pub(super) fn stage_pasted_files(
    pasted: &PastedFiles,
    next_ref_id: &mut u64,
    references: &mut Vec<DraftReference>,
    images: &mut HashMap<String, CloudAttachment>,
    previews: &mut HashMap<String, String>,
) -> StageOutcome {
    let mut added = false;
    let mut notice: Option<String> = None;

    for (idx, image) in pasted.images.iter().enumerate() {
        let (ext, mime) = match image.format {
            ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            ImageFormat::Gif => ("gif", "image/gif"),
            ImageFormat::Webp => ("webp", "image/webp"),
            _ => ("png", "image/png"),
        };
        let name = format!("pasted-image-{}.{ext}", *next_ref_id + idx as u64);
        match stage_image_bytes(
            name,
            mime.into(),
            &image.bytes,
            next_ref_id,
            references,
            images,
            previews,
        ) {
            Ok(()) => added = true,
            Err(err) => {
                if notice.is_none() {
                    notice = Some(err);
                }
            }
        }
    }

    for path in &pasted.paths {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        let mime = match ext.as_deref() {
            Some("png") => Some("image/png"),
            Some("jpg" | "jpeg") => Some("image/jpeg"),
            Some("gif") => Some("image/gif"),
            Some("webp") => Some("image/webp"),
            _ => None,
        };
        let Some(mime) = mime else {
            if notice.is_none() {
                notice = Some("Cloud Chat supports PNG, JPEG, GIF, and WebP images.".into());
            }
            continue;
        };
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_owned();
        match stage_image_bytes(
            name,
            mime.into(),
            &bytes,
            next_ref_id,
            references,
            images,
            previews,
        ) {
            Ok(()) => added = true,
            Err(err) => {
                if notice.is_none() {
                    notice = Some(err);
                }
            }
        }
    }

    StageOutcome { added, notice }
}
