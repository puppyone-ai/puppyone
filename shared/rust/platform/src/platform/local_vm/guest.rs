//! Opt-in headless Server installation. The VM owns a distinct device key.
//! A successful install is not admission. Wait for the authenticated catalog.
use super::{Engine, Limactl, Record, Status, instance_name};
use std::path::{Component, Path, Prefix};
use std::time::Duration;

const INSTALL: &str = r#"set -eu
umask 077
test "$(id -u)" != 0
mountpoint -q /workspace
test -w /workspace
mkdir -p "$HOME/.local/share/puppyone-guest" "$HOME/.local/bin" "$HOME/.config/systemd/user"
cd "$HOME/.local/share/puppyone-guest"
case "$(pwd -P)" in /workspace|/workspace/*) exit 1;; esac
chmod 700 .
if test -f deployment && test "$(cat deployment)" != "$1"; then exit 1; fi
printf '%s' "$1" > deployment
trap 'rm -f "$2" enrollment.new' EXIT
install -m 700 "$2" "$HOME/.local/bin/puppyone-server.new"
"$HOME/.local/bin/puppyone-server.new" --version
mv "$HOME/.local/bin/puppyone-server.new" "$HOME/.local/bin/puppyone-server"
cat > enrollment.new
test -s enrollment.new
mv enrollment.new enrollment
cat > "$HOME/.config/systemd/user/puppyone-guest.service" <<EOF
[Unit]
Description=PuppyOne Guest Server
ConditionPathIsMountPoint=/workspace
[Service]
WorkingDirectory=/workspace
UMask=0077
Environment="PUPPYONE_HOST_NAME=Lima Guest"
ExecStart=%h/.local/bin/puppyone-server --headless --records local --data-dir %h/.local/share/puppyone-guest --deployment $1 --enroll-code-file %h/.local/share/puppyone-guest/enrollment --share /workspace
Restart=on-failure
RestartSec=5
[Install]
WantedBy=default.target
EOF
sudo -n loginctl enable-linger "$(id -un)"
systemctl --user daemon-reload
systemctl --user enable puppyone-guest.service
systemctl --user restart puppyone-guest.service
systemctl --user is-active --quiet puppyone-guest.service
"#;

/// Lima uses a colon to separate a guest name from its path. Only the
/// filesystem's own drive prefix may carry one, including after canonicalize.
pub(super) fn local_copy_source(path: &Path) -> bool {
    path.is_absolute()
        && path.components().all(|component| match component {
            Component::Prefix(prefix) => {
                matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            }
            part => !part.as_os_str().as_encoded_bytes().contains(&b':'),
        })
}

/// Pass a trusted, built Linux Server and a freshly issued device code.
/// No host home, Server key directory or enrollment token is shared via the mount.
pub fn install_guest_server(
    lima: &dyn Limactl,
    record: &Record,
    binary: &Path,
    deployment: &str,
    code: &[u8],
) -> Result<(), String> {
    let name = &record.instance_name;
    if record.engine != Engine::Lima
        || record.status != Status::Running
        || !record.desktop_ready
        || name != &instance_name(&record.id)
        || uuid::Uuid::parse_str(&record.id).is_err()
    {
        return Err("A running registered Lima guest is required.".into());
    }
    let api = url::Url::parse(deployment).map_err(|_| "Invalid Guest deployment.")?;
    if api.scheme() != "https"
        || api.host().is_none()
        || !deployment
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b":/.-_".contains(&c))
        || !code.starts_with(b"lima.")
        || code.len() != 48
        || !code[5..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("Invalid Guest enrollment.".into());
    }
    let binary = binary.canonicalize().map_err(|e| e.to_string())?;
    let path = binary
        .to_str()
        .filter(|_| local_copy_source(&binary) && binary.is_file())
        .ok_or("Invalid Guest Server binary.")?;
    let stage = format!("/tmp/po-guest-{}", uuid::Uuid::new_v4());
    let target = format!("{name}:{stage}");
    lima.run(
        &["copy", "--tty=false", path, &target],
        Duration::from_secs(120),
    )?;
    lima.run_private(
        &[
            "shell",
            "--tty=false",
            "--workdir=/",
            "--",
            name,
            "sh",
            "-c",
            INSTALL,
            "guest-setup",
            deployment,
            &stage,
        ],
        code,
        Duration::from_secs(60),
    )
}
