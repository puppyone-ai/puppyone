//! Channel application identity policy (`shared/desktop/application-identity.mjs`),
//! kept pure of OS/UI side effects. Maps build channels to their application IDs
//! and display names, and disambiguates concurrent local Rust `dev` worktrees,
//! development profiles or isolated `PUPPYONE_RUST_DATA_DIR` environments.

use super::build_identity::{self, Channel};
use super::paths::{self, Profile};
use std::path::Path;

/// Static channel policy (`CHANNEL_APPLICATION_POLICIES` in `application-identity.mjs`,
/// adapted for the GPUI runtime alongside `tools/release/identity.py`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelApplicationPolicy {
    pub application_id: &'static str,
    pub application_name: &'static str,
    pub published: bool,
}

pub const fn channel_policy(channel: Channel) -> ChannelApplicationPolicy {
    match channel {
        Channel::Dev => ChannelApplicationPolicy {
            application_id: "ai.puppyone.desktop.gpui.dev",
            application_name: "PuppyOne Rust Dev",
            published: false,
        },
        Channel::Internal => ChannelApplicationPolicy {
            application_id: "ai.puppyone.desktop.internal",
            application_name: "PuppyOne Internal",
            published: true,
        },
        Channel::Stable => ChannelApplicationPolicy {
            application_id: "ai.puppyone.desktop",
            application_name: "PuppyOne",
            published: true,
        },
    }
}

/// Resolves the human-readable application name. Published channels (`Internal`,
/// `Stable`) strictly return their canonical product names, while `Dev` appends
/// any secondary git worktree (`puppyone-rust-<slug>`), isolated data-dir tag
/// or development profile, so each source checkout has its own name, `.app`
/// wrapper and bundle identifier.
pub fn resolve_application_name(channel: Channel, exe: Option<&Path>, profile: &Profile) -> String {
    let base = channel_policy(channel).application_name;
    if channel != Channel::Dev {
        return base.to_owned();
    }
    let mut tags: Vec<String> = Vec::new();
    if let Some(exe) = exe {
        for ancestor in exe.ancestors() {
            let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(rest) = name.strip_prefix("puppyone-rust-")
                && let Some(clean) = sanitize_tag(rest)
            {
                tags.push(clean);
                break;
            }
        }
    }
    let profile_tag = match profile {
        Profile::Standard => None,
        Profile::Custom(dir) => extract_data_dir_tag(dir),
        Profile::Development { id, .. } => sanitize_tag(id),
    };
    if let Some(tag) = profile_tag
        && !tags
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&tag))
    {
        tags.push(tag);
    }
    if tags.is_empty() {
        base.to_owned()
    } else {
        format!("{base} [{}]", tags.join(" - "))
    }
}

/// Stable bundle identifier for a local Cargo `target/{debug,release}` dev `.app` wrapper,
/// derived from its resolved display name so distinct worktrees register separately in Dock.
pub fn dev_wrapper_bundle_id(app_name: &str) -> String {
    let slug: String = app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    if slug.is_empty() {
        "local.puppyone.gpui.dev".to_owned()
    } else {
        format!("local.puppyone.gpui.{slug}")
    }
}

/// A personal package's local label (`package-macos.py --channel dev
/// --display-name`, stamped as `PUPPYONE_BUILD_DISPLAY_NAME`): what the
/// bundle, menus and windows call it. Only `dev` packages carry one, and it
/// is a label only: the bundle identifier, data directory, single-instance
/// lock and keychain accounts stay the channel's, so relabelling a package
/// never orphans its data or its sign-in. `None` when absent or invalid.
pub fn resolve_local_display_name(channel: Channel, stamped: Option<&str>) -> Option<String> {
    let name = stamped.filter(|v| !v.is_empty())?;
    (channel == Channel::Dev && valid_local_display_name(name)).then(|| name.to_owned())
}

/// `resolveLocalDisplayName`: trimmed, 1–64 characters, no leading dot,
/// nothing a file name cannot hold.
pub fn valid_local_display_name(name: &str) -> bool {
    name == name.trim()
        && (1..=64).contains(&name.chars().count())
        && !name.starts_with('.')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
}

/// This build's local label, if it was packaged with one.
pub fn local_display_name() -> Option<String> {
    resolve_local_display_name(
        build_identity::current().channel,
        option_env!("PUPPYONE_BUILD_DISPLAY_NAME"),
    )
}

/// Runtime display name for menus, window titles, CLI control info, and dev bundles.
pub fn current_application_name() -> String {
    if std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
        || std::env::var_os("PUPPYONE_LAB").is_some()
    {
        return channel_policy(Channel::Stable).application_name.to_owned();
    }
    if let Some(name) = local_display_name() {
        return name;
    }
    let identity = build_identity::current();
    resolve_application_name(
        identity.channel,
        std::env::current_exe().ok().as_deref(),
        &paths::profile(),
    )
}

fn extract_data_dir_tag(dir: &Path) -> Option<String> {
    let mut raw = dir.file_name()?.to_str()?;
    // Ephemeral `tempfile::tempdir()` folders (`.tmpXXXXXX`) in tests are not user environments.
    if raw.starts_with(".tmp") {
        return None;
    }
    if raw.starts_with('.') {
        let parent = dir.parent()?.file_name()?.to_str()?;
        if matches!(parent, "tmp" | "var" | "private") || parent.starts_with(".tmp") {
            return None;
        }
        raw = parent;
    }
    if raw.eq_ignore_ascii_case("PuppyOne GPUI") {
        return None;
    }
    let trimmed = raw
        .strip_prefix("PuppyOne GPUI ")
        .or_else(|| raw.strip_prefix("PuppyOne "))
        .unwrap_or(raw);
    sanitize_tag(trimmed)
}

fn sanitize_tag(input: &str) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' ' | '.') {
            out.push(ch);
        }
        if out.len() >= 28 {
            break;
        }
    }
    let trimmed = out.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn channel_policies_match_product_contracts() {
        assert_eq!(
            channel_policy(Channel::Stable).application_id,
            "ai.puppyone.desktop"
        );
        assert_eq!(channel_policy(Channel::Stable).application_name, "PuppyOne");
        assert!(channel_policy(Channel::Stable).published);
        assert_eq!(
            channel_policy(Channel::Internal).application_id,
            "ai.puppyone.desktop.internal"
        );
        assert_eq!(
            channel_policy(Channel::Internal).application_name,
            "PuppyOne Internal"
        );
        assert!(channel_policy(Channel::Internal).published);
        assert_eq!(
            channel_policy(Channel::Dev).application_id,
            "ai.puppyone.desktop.gpui.dev"
        );
        assert_eq!(
            channel_policy(Channel::Dev).application_name,
            "PuppyOne Rust Dev"
        );
        assert!(!channel_policy(Channel::Dev).published);
    }

    /// `local-display-name.mjs`: a dev package's label, refused for
    /// published channels and for names a bundle cannot carry.
    #[test]
    fn a_local_display_name_labels_only_dev_packages() {
        assert_eq!(
            resolve_local_display_name(Channel::Dev, Some("puppyone herb")).as_deref(),
            Some("puppyone herb")
        );
        assert_eq!(resolve_local_display_name(Channel::Dev, None), None);
        assert_eq!(resolve_local_display_name(Channel::Dev, Some("")), None);
        for channel in [Channel::Internal, Channel::Stable] {
            assert_eq!(
                resolve_local_display_name(channel, Some("puppyone herb")),
                None
            );
        }
        for invalid in [
            " padded",
            "padded ",
            ".hidden",
            "a/b",
            "a:b",
            "a\nb",
            "a*b",
            &"x".repeat(65),
        ] {
            assert_eq!(
                resolve_local_display_name(Channel::Dev, Some(invalid)),
                None,
                "{invalid:?}"
            );
        }
        assert!(valid_local_display_name(&"界".repeat(64)));
        // An unstamped build carries none.
        if option_env!("PUPPYONE_BUILD_DISPLAY_NAME").is_none() {
            assert_eq!(local_display_name(), None);
        }
    }

    #[test]
    fn application_names_distinguish_channels_worktrees_and_isolated_data() {
        let main_exe =
            Path::new("/Users/me/project/puppyone-rust/puppy-one-rust/target/debug/puppy-one-rust");
        let wt_exe = Path::new(
            "/Users/me/project/puppyone-rust-cloud-desktop/puppy-one-rust/target/debug/puppy-one-rust",
        );
        let e2e_data =
            Profile::Custom("/Users/me/Library/Application Support/PuppyOne GPUI E2E".into());
        let tmp_data = Profile::Custom("/var/folders/xx/.tmpAbCd12".into());
        let checkout = Profile::Development {
            id: "worktree-0123456789ab".into(),
            root: "/Users/me/Library/Application Support/PuppyOne GPUI Dev/worktree-0123456789ab"
                .into(),
        };
        let standard = Profile::Standard;

        assert_eq!(
            resolve_application_name(Channel::Stable, Some(wt_exe), &e2e_data),
            "PuppyOne"
        );
        assert_eq!(
            resolve_application_name(Channel::Internal, Some(wt_exe), &checkout),
            "PuppyOne Internal"
        );
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(main_exe), &standard),
            "PuppyOne Rust Dev"
        );
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(main_exe), &tmp_data),
            "PuppyOne Rust Dev"
        );
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(wt_exe), &standard),
            "PuppyOne Rust Dev [cloud-desktop]"
        );
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(wt_exe), &e2e_data),
            "PuppyOne Rust Dev [cloud-desktop - E2E]"
        );
        // Each source checkout: its own name, so its own `.app` wrapper and bundle id.
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(main_exe), &checkout),
            "PuppyOne Rust Dev [worktree-0123456789ab]"
        );
        assert_eq!(
            resolve_application_name(Channel::Dev, Some(wt_exe), &checkout),
            "PuppyOne Rust Dev [cloud-desktop - worktree-0123456789ab]"
        );
        assert_eq!(
            dev_wrapper_bundle_id("PuppyOne Rust Dev [worktree-0123456789ab]"),
            "local.puppyone.gpui.puppyone-rust-dev--worktree-0123456789ab"
        );
        assert_eq!(
            dev_wrapper_bundle_id("PuppyOne Rust Dev [cloud-desktop]"),
            "local.puppyone.gpui.puppyone-rust-dev--cloud-desktop"
        );
    }
}
