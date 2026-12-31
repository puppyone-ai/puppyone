//! Client-visible operations on a personal computer. No credential or transport lives here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Module {
    Agent,
    Files,
    Git,
    Terminal,
    Execute,
    Screen,
    Apps,
}

impl Module {
    /// Stable keys shared with GET /hosts. Unknown future keys cannot enable anything.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Files => "files",
            Self::Git => "git",
            Self::Terminal => "terminal",
            Self::Execute => "exec",
            Self::Screen => "screen",
            Self::Apps => "apps",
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
    ExecuteInFolder(&'a str),
    ExecuteOnComputer,
    View,
    Control,
    Apps,
}

impl Operation<'_> {
    pub fn module(self) -> Module {
        match self {
            Self::Agent(_) => Module::Agent,
            Self::Read(_) | Self::Write(_) => Module::Files,
            Self::Git(_) => Module::Git,
            Self::Terminal(_) => Module::Terminal,
            Self::ExecuteInFolder(_) | Self::ExecuteOnComputer => Module::Execute,
            Self::View | Self::Control => Module::Screen,
            Self::Apps => Module::Apps,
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
