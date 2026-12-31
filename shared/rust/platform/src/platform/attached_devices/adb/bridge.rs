//! Only user-initiated discovery may start the local ADB server. Probes are
//! read-only. Never send a serial, Android ID, endpoint or pairing code to Cloud.
use super::{Link, State, Transport, Unavailable};
use crate::platform::{environment, paths, process};
use std::{
    net::SocketAddr, num::NonZeroU64, path::PathBuf, sync::atomic::AtomicBool, time::Duration,
};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    MissingTools,
    InvalidAddress,
    InvalidCode,
    Pair,
    Connect,
    Server,
    Device(Unavailable),
    Capture,
    Input,
}
impl From<Unavailable> for Error {
    fn from(value: Unavailable) -> Self {
        Self::Device(value)
    }
}

#[derive(Clone)]
pub struct Bridge {
    executable: PathBuf,
    pub(super) port: u16,
}

#[derive(Clone)]
pub struct Device {
    pub binding: Uuid,
    pub name: String,
    pub tablet: bool,
    pub usb: bool,
    pub wifi: bool,
    pub ambiguous: bool,
}

#[derive(Default)]
pub struct Discovery {
    pub devices: Vec<Device>,
    pub unauthorized: usize,
    pub unavailable: usize,
}

pub(super) struct Candidate {
    pub transport: Transport,
    pub identity: Option<Identity>,
    name: String,
    tablet: bool,
}

pub(super) struct Identity {
    pub serial: String,
    pub android: String,
}

impl Identity {
    pub(super) fn read(data: &str) -> Option<(Self, bool)> {
        let mut lines = data.lines();
        let serial = lines.next()?.trim();
        let android = lines.next()?.trim();
        if serial.is_empty()
            || serial.len() > 128
            || !serial
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            || android.len() != 16
            || !android.bytes().all(|c| c.is_ascii_hexdigit())
            || android == "0000000000000000"
        {
            return None;
        }
        let tablet = lines
            .next()
            .unwrap_or_default()
            .split(',')
            .any(|v| v.trim() == "tablet");
        Some((
            Self {
                serial: serial.into(),
                android: android.into(),
            },
            tablet,
        ))
    }

    pub(super) fn binding(&self) -> Uuid {
        // Two links to the same device and Android user share a local key.
        // Only the independently generated AttachmentId leaves the computer.
        let digest =
            blake3::hash(format!("PuppyOne/adb/v1\n{}\n{}", self.serial, self.android).as_bytes());
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest.as_bytes()[..16]);
        Uuid::from_bytes(bytes)
    }
}

impl Bridge {
    pub fn locate() -> Result<Self, Error> {
        let home = paths::home_dir();
        let mut locations = Vec::new();
        for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
            if let Some(root) = std::env::var_os(key) {
                locations.push(PathBuf::from(root).join("platform-tools"));
            }
        }
        locations.extend([
            home.join("Library/Android/sdk/platform-tools"),
            home.join("Android/Sdk/platform-tools"),
            home.join("AppData/Local/Android/Sdk/platform-tools"),
        ]);
        #[cfg(target_os = "macos")]
        locations.extend([
            "/opt/homebrew/share/android-commandlinetools/platform-tools".into(),
            "/usr/local/share/android-commandlinetools/platform-tools".into(),
        ]);
        locations.extend(environment::search_dirs());
        locations
            .into_iter()
            .filter(|p| p.is_absolute())
            .map(|p| p.join(if cfg!(windows) { "adb.exe" } else { "adb" }))
            .find(|p| p.is_file())
            .map(|executable| Self {
                executable,
                port: 5037,
            })
            .ok_or(Error::MissingTools)
    }

    fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        max: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, Error> {
        let timeout = if matches!(args.first(), Some(&"pair" | &"connect")) {
            15
        } else {
            6
        };
        // -H treats even loopback as a remote host and refuses to start
        // a missing server. -L restricts the listening socket to this computer.
        let socket = format!("tcp:localhost:{}", self.port);
        let mut local = vec!["-L", &socket];
        local.extend_from_slice(args);
        process::run_output(
            &self.executable,
            &local,
            self.executable.parent().ok_or(Error::MissingTools)?,
            input,
            Duration::from_secs(timeout),
            cancel,
            process::OutputLimits {
                stdout: max,
                stderr: 65536,
            },
        )
        .map(|v| v.stdout)
        .map_err(|_| Error::Server)
    }

    pub(super) fn shell(
        &self,
        id: NonZeroU64,
        script: &str,
        max: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, Error> {
        self.run(
            &["-t", &id.to_string(), "shell", "-T", "sh"],
            Some(script.as_bytes()),
            max,
            cancel,
        )
    }

    pub fn pair(&self, address: &str, code: String, cancel: &AtomicBool) -> Result<(), Error> {
        let mut code = Zeroizing::new(code);
        let addr = endpoint(address)?;
        if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_digit()) {
            return Err(Error::InvalidCode);
        }
        code.push('\n');
        let out = self
            .run(&["pair", &addr], Some(code.as_bytes()), 65536, cancel)
            .map_err(|_| Error::Pair)?;
        if String::from_utf8_lossy(&out).contains("Successfully paired") {
            Ok(())
        } else {
            Err(Error::Pair)
        }
    }

    pub fn connect(&self, address: &str, cancel: &AtomicBool) -> Result<(), Error> {
        let addr = endpoint(address)?;
        let out = self
            .run(&["connect", &addr], None, 65536, cancel)
            .map_err(|_| Error::Connect)?;
        let text = String::from_utf8_lossy(&out);
        if text.starts_with("connected to ") || text.starts_with("already connected to ") {
            Ok(())
        } else {
            Err(Error::Connect)
        }
    }

    pub(super) fn scan(&self, cancel: &AtomicBool) -> Result<Vec<Candidate>, Error> {
        let raw = self.run(&["devices", "-l"], None, 1024 * 1024, cancel)?;
        let mut found = Vec::new();
        for line in String::from_utf8_lossy(&raw).lines() {
            let Some((mut transport, name)) = parse(line) else {
                continue;
            };
            let mut identity = None;
            let mut tablet = false;
            if transport.state == State::Ready {
                let query = "getprop ro.serialno\nsettings get secure android_id\ngetprop ro.build.characteristics\n";
                let data = self.shell(transport.id, query, 4096, cancel);
                if let Some((key, is_tablet)) = data
                    .ok()
                    .and_then(|v| Identity::read(&String::from_utf8_lossy(&v)))
                {
                    transport.binding = Some(key.binding());
                    tablet = is_tablet;
                    identity = Some(key);
                }
            }
            found.push(Candidate {
                transport,
                name,
                identity,
                tablet,
            });
        }
        Ok(found)
    }

    #[cfg(feature = "test-support")]
    pub fn test_emulator(&self, cancel: &AtomicBool) -> Result<Discovery, Error> {
        let items = self.scan(cancel)?;
        let [only] = items.as_slice() else {
            return Err(Error::Server);
        };
        if self.shell(
            only.transport.id,
            "getprop ro.kernel.qemu\ngetprop ro.boot.qemu.avd_name\n",
            512,
            cancel,
        )? != b"1\nPuppyAttachments\n"
        {
            return Err(Error::Server);
        }
        Ok(Self::group(items))
    }

    pub fn discover(&self, cancel: &AtomicBool) -> Result<Discovery, Error> {
        Ok(Self::group(self.scan(cancel)?))
    }
    fn group(items: Vec<Candidate>) -> Discovery {
        let mut result = Discovery::default();
        let transports = items.iter().map(|v| v.transport).collect::<Vec<_>>();
        let inventory = super::Inventory {
            epoch: Uuid::new_v4(),
            transports: &transports,
        };
        for item in items {
            let Some(binding) = item.transport.binding else {
                if item.transport.state == State::Unauthorized {
                    result.unauthorized += 1
                } else {
                    result.unavailable += 1
                }
                continue;
            };
            let link = item.transport.link;
            if let Some(device) = result.devices.iter_mut().find(|d| d.binding == binding) {
                device.usb |= link == Link::Usb;
                device.wifi |= link == Link::Wifi;
            } else {
                result.devices.push(Device {
                    binding,
                    name: item.name,
                    tablet: item.tablet,
                    usb: link == Link::Usb,
                    wifi: link == Link::Wifi,
                    ambiguous: inventory.select(binding).is_err(),
                });
            }
        }
        result
    }
}

pub(super) fn endpoint(value: &str) -> Result<String, Error> {
    let addr: SocketAddr = value.trim().parse().map_err(|_| Error::InvalidAddress)?;
    if addr.port() == 0 || addr.ip().is_unspecified() || addr.ip().is_multicast() {
        return Err(Error::InvalidAddress);
    }
    Ok(addr.to_string())
}

pub(super) fn parse(line: &str) -> Option<(Transport, String)> {
    let mut words = line.split_whitespace();
    let address = words.next()?;
    let state = match words.next()? {
        "device" => State::Ready,
        "unauthorized" | "authorizing" => State::Unauthorized,
        "offline" | "no" | "recovery" | "bootloader" | "sideload" => State::Offline,
        _ => return None,
    };
    let mut link = if address.contains(':') || address.contains("_adb-tls-connect.") {
        Link::Wifi
    } else {
        Link::Usb
    };
    let mut name = "Android".to_string();
    let mut id = None;
    for field in words {
        if let Some(number) = field.strip_prefix("transport_id:") {
            id = number.parse().ok()
        }
        if field.starts_with("usb:") {
            link = Link::Usb
        }
        if let Some(model) = field.strip_prefix("model:").filter(|m| !m.is_empty()) {
            let clean = model.replace('_', " ");
            let clean = clean.trim();
            if !clean.is_empty() && !clean.chars().any(char::is_control) {
                name = clean.chars().take(80).collect();
            }
        }
    }
    Some((
        Transport {
            binding: None,
            id: id?,
            state,
            link,
        },
        name,
    ))
}
