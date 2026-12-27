//! The slice of the product's build identity (`shared/desktop-build-identity.mjs`)
//! that runtime policy reads: the release channel, whether this executable runs
//! from an application bundle (Electron's `app.isPackaged`), and the release
//! coordinates `tools/release/package-macos.py` stamps into a release build
//! (`PUPPYONE_BUILD_*`). An unstamped build is a development build of the
//! crate version.

/// `DESKTOP_BUILD_CHANNELS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Dev,
    Internal,
    Stable,
}
impl Channel {
    pub fn key(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Internal => "internal",
            Self::Stable => "stable",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "dev" => Some(Self::Dev),
            "internal" => Some(Self::Internal),
            "stable" => Some(Self::Stable),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub channel: Channel,
    pub version: String,
    pub packaged: bool,
    /// The release's build number, or `g<commit>` for a development build.
    pub build_id: Option<String>,
    pub commit: Option<String>,
    pub built_at: Option<String>,
    pub source_dirty: bool,
}
/// `puppy-one-rust --puppyone-build-identity` prints this build's identity
/// and exits, so packaging can check what it stamped.
pub const FLAG: &str = "--puppyone-build-identity";

impl Identity {
    /// The identity as `build-info.json` names it, plus any compiled-in update feed.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "runtime": "gpui",
            "channel": self.channel.key(),
            "version": self.version,
            "buildId": self.build_id,
            "commitSha": self.commit,
            "builtAt": self.built_at,
            "sourceDirty": self.source_dirty,
            "updateFeedUrl": match self.channel {
                Channel::Dev => None,
                _ => option_env!("PUPPYONE_UPDATE_FEED_URL").filter(|v| !v.is_empty()),
            },
        })
    }
    /// `formatDesktopBuildDiagnostics`: what Settings › General copies.
    pub fn diagnostics(&self) -> String {
        let unknown = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".into());
        [
            "PuppyOne GPUI".to_string(),
            format!("Channel: {}", self.channel.key()),
            format!("Version: {}", self.version),
            format!("Build ID: {}", unknown(&self.build_id)),
            format!("Commit: {}", unknown(&self.commit)),
            format!("Built at: {}", unknown(&self.built_at)),
            format!("Source dirty: {}", self.source_dirty),
        ]
        .join("\n")
    }
}

/// Coordinates that change with every package, captured by the final
/// executable. Channel and update policy stay compiled into the platform.
#[derive(Clone, Copy, Debug, Default)]
pub struct BuildCoordinates {
    pub version: Option<&'static str>,
    pub build_id: Option<&'static str>,
    pub commit: Option<&'static str>,
    pub built_at: Option<&'static str>,
    pub source_dirty: bool,
}

static COORDINATES: std::sync::OnceLock<BuildCoordinates> = std::sync::OnceLock::new();

/// Called once at process entry, before any Server, CLI or UI dispatch.
pub fn install_coordinates(build: BuildCoordinates) {
    COORDINATES
        .set(build)
        .expect("build coordinates already installed");
}

pub fn current() -> Identity {
    identity_for(COORDINATES.get().copied().unwrap_or_default())
}

fn identity_for(build: BuildCoordinates) -> Identity {
    let stamp = |value: Option<&'static str>| value.filter(|v| !v.is_empty()).map(str::to_owned);
    Identity {
        channel: option_env!("PUPPYONE_BUILD_CHANNEL")
            .and_then(Channel::parse)
            .unwrap_or(Channel::Dev),
        version: stamp(build.version).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        packaged: std::env::current_exe()
            .ok()
            .is_some_and(|exe| bundled(&exe)),
        build_id: stamp(build.build_id),
        commit: stamp(build.commit),
        built_at: stamp(build.built_at),
        source_dirty: build.source_dirty,
    }
}

fn bundled(exe: &std::path::Path) -> bool {
    let mut parts = exe.ancestors().skip(1);
    let (Some(macos), Some(contents), Some(app)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let in_cargo_target = app
        .parent()
        .and_then(|profile| {
            let name = profile.file_name()?.to_str()?;
            matches!(name, "debug" | "release").then_some(profile.parent()?)
        })
        .and_then(|target| target.file_name())
        .is_some_and(|n| n == "target");
    !in_cargo_target
        && macos.file_name().is_some_and(|n| n == "MacOS")
        && contents.file_name().is_some_and(|n| n == "Contents")
        && app.extension().is_some_and(|e| e == "app")
}

/// Node's `process.platform` for this operating system.
pub fn node_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

/// Node's `process.arch` for this processor.
pub fn node_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        other => other,
    }
}

/// Electron's `process.getSystemVersion()`: the macOS product version
/// (`kern.osproductversion`), else the kernel release, else empty.
pub fn system_version() -> String {
    #[cfg(target_os = "macos")]
    if let Some(version) = sysctl_string(c"kern.osproductversion") {
        return version;
    }
    #[cfg(target_os = "macos")]
    if let Some(release) = sysctl_string(c"kern.osrelease") {
        return release;
    }
    #[cfg(target_os = "linux")]
    if let Ok(release) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
        let release = release.trim();
        if !release.is_empty() {
            return release.to_owned();
        }
    }
    String::new()
}

#[cfg(target_os = "macos")]
fn sysctl_string(name: &std::ffi::CStr) -> Option<String> {
    let mut buffer = [0u8; 64];
    let mut length = buffer.len();
    // SAFETY: a NUL-terminated name, a buffer of `length` bytes and no new value.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || length == 0 || length > buffer.len() {
        return None;
    }
    let text = &buffer[..length];
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let value = std::str::from_utf8(&text[..end]).ok()?.trim().to_string();
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/release/unit/po_platform/build_identity.rs"]
mod unit_tests;
