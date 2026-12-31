//! Each open preview pins one transport and an uninterrupted ADB monitor.
//! No unqualified device operations or automatic reconnection.
use super::{
    Bridge, Error, Inventory, Selection, State, Transport, Unavailable,
    bridge::{Identity, parse},
};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpStream},
    sync::atomic::AtomicBool,
    time::Duration,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub enum Gesture {
    Tap(u32, u32),
    Swipe {
        start: (u32, u32),
        end: (u32, u32),
        ms: u32,
    },
    Home,
    Back,
    Overview,
}

impl Gesture {
    pub(super) fn command(self, (w, h): (u32, u32)) -> Result<String, Error> {
        Ok(match self {
            Self::Home => "input keyevent 3".into(),
            Self::Back => "input keyevent 4".into(),
            Self::Overview => "input keyevent 187".into(),
            Self::Tap(x, y) if x < w && y < h => format!("input tap {x} {y}"),
            Self::Swipe {
                start: (x, y),
                end: (a, b),
                ms,
            } if x < w && y < h && a < w && b < h => {
                format!("input swipe {x} {y} {a} {b} {}", ms.clamp(60, 1500))
            }
            _ => return Err(Error::Input),
        })
    }
}

struct Monitor(TcpStream);
impl Monitor {
    fn start(port: u16) -> io::Result<Self> {
        let timeout = Duration::from_secs(2);
        let mut socket = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout)?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        let request = "host:track-devices-l";
        write!(socket, "{:04x}{request}", request.len())?;
        let mut status = [0; 4];
        socket.read_exact(&mut status)?;
        if &status != b"OKAY" {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self(socket))
    }

    fn snapshot(&mut self) -> io::Result<Vec<Transport>> {
        let mut size = [0; 4];
        self.0.read_exact(&mut size)?;
        let len = usize::from_str_radix(std::str::from_utf8(&size).unwrap_or(""), 16)
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let mut data = vec![0; len];
        self.0.read_exact(&mut data)?;
        Ok(String::from_utf8_lossy(&data)
            .lines()
            .filter_map(|l| parse(l).map(|t| t.0))
            .collect())
    }

    fn changed(&self) -> io::Result<bool> {
        self.0.set_nonblocking(true)?;
        let result = self.0.peek(&mut [0]);
        self.0.set_nonblocking(false)?;
        match result {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }
}

pub struct Session {
    bridge: Bridge,
    target: Selection,
    identity: Identity,
    monitor: Monitor,
    live: bool,
    dims: Option<(u32, u32)>,
}

impl Session {
    pub fn open(bridge: Bridge, binding: Uuid, cancel: &AtomicBool) -> Result<Self, Error> {
        let items = bridge.scan(cancel)?;
        let transports = items.iter().map(|c| c.transport).collect::<Vec<_>>();
        let epoch = Uuid::new_v4();
        let target = Inventory {
            epoch,
            transports: &transports,
        }
        .select(binding)?;
        let identity = items
            .into_iter()
            .find(|c| c.transport.id == target.id)
            .and_then(|c| c.identity)
            .ok_or(Unavailable::Unbound)?;
        let monitor = Monitor::start(bridge.port).map_err(|_| Error::Server)?;
        let mut session = Self {
            bridge,
            target,
            identity,
            monitor,
            live: true,
            dims: None,
        };
        session.verify_snapshot()?;
        Ok(session)
    }

    fn verify_snapshot(&mut self) -> Result<(), Error> {
        let mut transports = self.monitor.snapshot().map_err(|_| Unavailable::Stale)?;
        for t in &mut transports {
            if t.id == self.target.id && t.state == State::Ready {
                t.binding = Some(self.identity.binding());
            }
        }
        self.target.validate(&Inventory {
            epoch: self.target.epoch,
            transports: &transports,
        })?;
        Ok(())
    }

    fn execute(&mut self, cmd: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
        if !self.live {
            return Err(Unavailable::Stale.into());
        }
        self.live = false;
        while self.monitor.changed().map_err(|_| Unavailable::Stale)? {
            self.verify_snapshot()?;
        }
        // Keep the check and operation in one Android shell. Identity fields
        // are restricted to a safe ASCII alphabet at discovery. Commands are
        // closed over Gesture and fixed screenshot operations.
        let script = format!(
            "[ \"$(getprop ro.serialno)\" = '{}' ] && [ \"$(settings get secure android_id)\" = '{}' ] || exit 70\n{cmd}\n",
            self.identity.serial, self.identity.android
        );
        let bytes = self
            .bridge
            .shell(self.target.id, &script, limit, cancel)
            .map_err(|_| Unavailable::Stale)?;
        self.live = true;
        Ok(bytes)
    }

    pub fn capture(&mut self, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
        self.dims = None;
        let data = self.execute("screencap -p", 32 * 1024 * 1024, cancel)?;
        let dims = png_size(&data).ok_or(Error::Capture)?;
        self.dims = Some(dims);
        Ok(data)
    }

    pub fn send(
        &mut self,
        gesture: Gesture,
        displayed: (u32, u32),
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        if self.dims != Some(displayed) {
            return Err(Error::Input);
        }
        let command = gesture.command(displayed)?;
        let out = self.execute(&format!("{command} && echo delivered"), 4096, cancel)?;
        if out != b"delivered\n" {
            return Err(Error::Input);
        }
        Ok(())
    }
}

pub(super) fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
        return None;
    }
    let w = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
    (w > 0 && h > 0 && w <= 8192 && h <= 8192 && w * h <= 16_777_216).then_some((w, h))
}

#[cfg(all(test, feature = "native-probes"))]
#[path = "../../../../../../../tests/regression/platform/native/po_platform/adb.rs"]
mod e2e_native_tests;
