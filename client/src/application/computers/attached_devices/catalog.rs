//! Client ingress for optional Cloud metadata. Reject bad children individually,
//! preserving the host and the distinction between an absent and empty catalog.
use super::{Adapter, Attachment};
use crate::application::computers::Device;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

pub(in crate::application::computers) fn deserialize<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<Attachment>>, D::Error> {
    Ok(Value::deserialize(d)?.as_array().map(|items| {
        items
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect()
    }))
}

pub(in crate::application::computers) fn normalize(host: &mut Device) {
    if host.managed_by.is_some() {
        host.attachments = None;
        return;
    }
    if let Some(items) = &mut host.attachments {
        let mut ids = HashSet::new();
        let mut apple = false;
        items.retain(|item| {
            item.valid_on(&host.platform)
                && ids.insert(item.id)
                && (item.adapter != Adapter::AppleMirroring || !std::mem::replace(&mut apple, true))
        });
    }
}
