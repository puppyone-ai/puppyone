use po_client::application::{apps, computers::remote_commands::Scope};

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub(super) struct Filter<'a> {
    pub kind: Option<&'a str>,
    pub os: Option<&'a str>,
    pub online: bool,
    pub enabled: bool,
    pub available: bool,
    pub updates: bool,
    pub operation: Option<&'a str>,
}
#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) enum Action<'a> {
    Help,
    Version,
    VersionJson,
    Skill,
    ManageSkill(super::skill::Mode),
    Login,
    Logout,
    Whoami {
        json: bool,
    },
    List {
        json: bool,
        filter: Filter<'a>,
    },
    Inspect {
        computer: &'a str,
        json: bool,
    },
    App {
        computer: &'a str,
        action: apps::Action,
        id: Option<&'a str>,
        json: bool,
        filter: Filter<'a>,
    },
    Run {
        computer: &'a str,
        request: Box<apps::Invocation>,
        json: bool,
    },
    Execute {
        computer: &'a str,
        scope: Scope<'a>,
        script: &'a str,
    },
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && !s.starts_with('-') && !s.chars().any(char::is_control)
}
fn duration(v: &str) -> Option<u64> {
    let (num, factor) = if let Some(ms) = v.strip_suffix("ms") {
        (ms, 1)
    } else if let Some(s) = v.strip_suffix('s') {
        (s, 1000)
    } else {
        (v.strip_suffix('m')?, 60000)
    };
    let n = num.parse::<u64>().ok()?.checked_mul(factor)?;
    (1..=3600000).contains(&n).then_some(n)
}
impl<'a> Action<'a> {
    #[cfg(test)]
    pub(super) fn parse(args: &'a [String]) -> Option<Self> {
        Self::plan(args).map(|p| p.0)
    }
    pub(super) fn plan(args: &'a [String]) -> Option<(Self, Option<u64>)> {
        let mut json = false;
        let mut computer = None;
        let mut deadline = None;
        let mut raw = args;
        let mut tokens = vec![];
        let mut tail = None;
        while let Some((arg, rest)) = raw.split_first() {
            raw = rest;
            match arg.as_str() {
                "--" => {
                    tail = Some(raw);
                    break;
                }
                "-c" | "--computer" if computer.is_none() => {
                    let (v, r) = raw.split_first()?;
                    raw = r;
                    computer = Some(v.as_str()).filter(|s| valid_name(s));
                    computer?;
                }
                "--json" if !json => json = true,
                "--timeout" if deadline.is_none() => {
                    let (v, r) = raw.split_first()?;
                    raw = r;
                    deadline = Some(duration(v)?)
                }
                s if s.starts_with('@') && tokens.is_empty() && computer.is_none() => {
                    let name = &s[1..];
                    if !valid_name(name) {
                        return None;
                    }
                    computer = Some(name)
                }
                "execute"
                    if tokens.is_empty() && computer.is_some() && args[0].starts_with('@') =>
                {
                    let (script, options) = raw.split_last()?;
                    let scope = match options {
                        [] if script != "--scope" && script != "--folder" => Scope::Auto,
                        [key, val] if key == "--scope" && val == "computer" => Scope::Computer,
                        [key, val] if key == "--folder" && valid_name(val) => Scope::Folder(val),
                        _ => return None,
                    };
                    if !po_client::server_access::apps::managed::valid_command(script) {
                        return None;
                    }
                    return Some((
                        Self::Execute {
                            computer: computer?,
                            scope,
                            script,
                        },
                        deadline,
                    ));
                }
                "-e" | "--env" | "-w" | "--workdir" if tokens.first() == Some(&"run") => {
                    let (v, r) = raw.split_first()?;
                    raw = r;
                    tokens.extend([arg.as_str(), v.as_str()]);
                }
                "-h" | "--help" => return Some((Self::Help, None)),
                s => tokens.push(s),
            }
        }
        if tail.is_some() && tokens.first() != Some(&"run") {
            return None;
        }
        let mut filter = Filter::default();
        let action = match (computer, tokens.as_slice()) {
            (None, []) if args.is_empty() => Self::Help,
            (None, ["help"]) => Self::Help,
            (None, ["-v" | "-V" | "--version" | "version"]) => {
                if json {
                    Self::VersionJson
                } else {
                    Self::Version
                }
            }
            (None, ["skill"]) if !json => Self::Skill,
            (None, ["skill", ..]) if !json && deadline.is_none() => {
                Self::ManageSkill(super::skill::Mode::parse(&args[1..])?)
            }
            (None, ["login"] | ["account", "login"]) if !json => Self::Login,
            (None, ["logout"] | ["account", "logout"]) if !json => Self::Logout,
            (None, ["whoami"] | ["account", "whoami"]) => Self::Whoami { json },
            (None, ["ls", flags @ ..]) => {
                let mut it = flags.iter().copied();
                while let Some(key) = it.next() {
                    match key {
                        "--online" if !filter.online => filter.online = true,
                        "--os" if filter.os.is_none() => {
                            filter.os = Some(
                                it.next()
                                    .filter(|s| matches!(*s, "macos" | "windows" | "linux"))?,
                            )
                        }
                        "--type" if filter.kind.is_none() => {
                            filter.kind =
                                Some(it.next().filter(|s| matches!(*s, "personal" | "cloud"))?)
                        }
                        _ => return None,
                    }
                }
                Self::List { json, filter }
            }
            (Some(computer), ["inspect"]) => Self::Inspect { computer, json },
            (Some(computer), ["apps" | "app", verb, params @ ..]) => {
                use apps::Action::*;
                let action = match *verb {
                    "ls" => List,
                    "search" => Search,
                    "inspect" => Inspect,
                    "install" => Install,
                    "update" => Update,
                    "repair" => Repair,
                    "uninstall" => Uninstall,
                    "enable" => Enable,
                    "disable" => Disable,
                    "skill" => Skill,
                    "describe" => Describe,
                    "status" => Status,
                    "cancel" => Cancel,
                    _ => return None,
                };
                let id = match (action, params) {
                    (List, flags) => {
                        let mut it = flags.iter().copied();
                        while let Some(key) = it.next() {
                            match key {
                                "--enabled" if !filter.enabled => filter.enabled = true,
                                "--available" if !filter.available => filter.available = true,
                                "--updates" if !filter.updates => filter.updates = true,
                                "--type" if filter.kind.is_none() => {
                                    filter.kind =
                                        Some(it.next().filter(|s| matches!(*s, "system" | "app"))?)
                                }
                                _ => return None,
                            }
                        }
                        None
                    }
                    (Describe, [id, op]) if apps::valid_id(id) && apps::valid_id(op) => {
                        filter.operation = Some(op);
                        Some(*id)
                    }
                    (Search, [query]) if valid_name(query) && query.len() <= 64 => Some(*query),
                    (_, [id]) if apps::valid_id(id) => Some(*id),
                    _ => return None,
                };
                Self::App {
                    computer,
                    action,
                    id,
                    json,
                    filter,
                }
            }
            (Some(computer), ["run", opts @ ..]) => {
                let (id, flags) = opts.split_last()?;
                let mut req = apps::Invocation {
                    id: id.to_string(),
                    args: tail.unwrap_or_default().to_vec(),
                    timeout_ms: deadline,
                    ..Default::default()
                };
                let mut it = flags.iter().copied();
                while let Some(flag) = it.next() {
                    match flag {
                        "-i" | "--interactive" if !req.interactive => req.interactive = true,
                        "-t" | "--tty" if !req.tty => req.tty = true,
                        "-it" | "-ti" if !req.interactive && !req.tty => {
                            req.interactive = true;
                            req.tty = true
                        }
                        "-d" | "--detach" if !req.detach => req.detach = true,
                        "-w" | "--workdir" if req.workdir.is_none() => {
                            req.workdir = Some(it.next()?.into())
                        }
                        "-e" | "--env" => {
                            let (k, v) = it.next()?.split_once('=')?;
                            if req.env.insert(k.into(), v.into()).is_some() {
                                return None;
                            }
                        }
                        _ => return None,
                    }
                }
                if !req.valid() {
                    return None;
                }
                Self::Run {
                    computer,
                    request: Box::new(req),
                    json,
                }
            }
            _ => return None,
        };
        Some((action, deadline))
    }
    pub(super) fn target(&self) -> Option<&'a str> {
        match self {
            Self::Execute { computer, .. }
            | Self::Run { computer, .. }
            | Self::Inspect { computer, .. }
            | Self::App { computer, .. } => Some(computer),
            _ => None,
        }
    }
    pub(super) fn normalize(self) -> Result<Self, String> {
        match self {
            Self::Execute {
                scope: Scope::Folder(_),
                ..
            } => Err("not_allowed: A project grant cannot authorize the Execute App.".into()),
            Self::Execute {
                computer, script, ..
            } => Ok(Self::Run {
                computer,
                json: false,
                request: Box::new(apps::Invocation {
                    id: "execute".into(),
                    args: vec![script.into()],
                    ..Default::default()
                }),
            }),
            other => Ok(other),
        }
    }
}
