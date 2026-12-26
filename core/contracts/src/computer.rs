//! Client-visible operations on a personal computer. No credential or transport lives here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Module {
    Agent,
    Files,
    Git,
    Terminal,
    Exec,
    Screen,
}

impl Module {
    /// Stable keys shared with GET /hosts. Unknown future keys cannot enable anything.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Files => "files",
            Self::Git => "git",
            Self::Terminal => "terminal",
            Self::Exec => "exec",
            Self::Screen => "screen",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation<'a> {
    Agent(&'a str),
    Read(&'a str),
    Write(&'a str),
    Git(&'a str),
    Terminal(&'a str),
    ProjectExec(&'a str),
    DeviceExec,
    View,
    Control,
}

impl Operation<'_> {
    pub fn module(self) -> Module {
        match self {
            Self::Agent(_) => Module::Agent,
            Self::Read(_) | Self::Write(_) => Module::Files,
            Self::Git(_) => Module::Git,
            Self::Terminal(_) => Module::Terminal,
            Self::ProjectExec(_) | Self::DeviceExec => Module::Exec,
            Self::View | Self::Control => Module::Screen,
        }
    }
}

/// A hint for the next request. Even Ready requires a fresh server-side check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Availability {
    Ready,
    ProbeRequired,
    Disabled,
    Paused,
    Offline,
    WrongTarget,
    Unavailable,
    NotGranted,
}

impl Availability {
    pub const fn ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}
