//! `runtimes/workbuddy/workbuddy-discovery.mjs`.
use super::workbuddy_channels::WorkBuddyChannel;
use super::workbuddy_config_directory::work_buddy_config_directory;
use super::workbuddy_environment::WORKBUDDY_HOST_ENVIRONMENT;
use crate::agent::contract::js::Obj;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::tooling::connections::runtime_discovery_cache::{
    CacheOptions, CachedRuntimeDiscovery,
};
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::tooling::connections::probes::bounded_probe_command::create_probe_environment_for_platform;
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::transports::bounded_process_probe::ProbeRunner;
use crate::agent::transports::executable_discovery::{
    BoundedRun, DiscoverExecutableOptions, DiscoverFn, RunBounded, build_agent_environment,
    discover_executable, environment_map, parse_semantic_version, run_bounded, runtime_readiness,
};
use crate::text;
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

/// `workBuddyDiscoveryLimits`.
pub mod limits {
    pub const ACP_PROBE_TIMEOUT_MS: u64 = 8_000;
    pub const ACP_PROBE_MAX_BYTES: usize = 64 * 1024;
}

/// Launch mode recorded on readiness when WorkBuddy only ships the `lite-wb`
/// bundle (Desktop 5.11.3+ / `@genie/agent-cli 2.176.0+`).
pub(crate) const WORKBUDDY_LITE_WB_LAUNCH_MODE: &str = "serve-stdio";
pub(crate) const WORKBUDDY_LITE_WB_ENV: &str = "CODEBUDDY_FORCE_LITE_WB_BUNDLE";
/// Outranks `--auth` in the CLI, so the launch pins it: an inherited `none`
/// would open the loopback HTTP server to every local process.
pub(crate) const WORKBUDDY_GATEWAY_AUTH_ENV: &str = "CODEBUDDY_GATEWAY_AUTH";

/// Resolves the WorkBuddy CLI script entrypoint from a readiness payload
/// (`argsPrefix[0]` on Windows where `WorkBuddy.exe` runs as Node, or
/// `executablePath` on macOS/Linux).
pub(crate) fn work_buddy_cli_entrypoint(readiness: &Value) -> Option<&str> {
    readiness
        .get("argsPrefix")
        .and_then(Value::as_array)
        .and_then(|args| args.first())
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .or_else(|| {
            readiness
                .get("executablePath")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
        })
}

/// WorkBuddy Desktop 5.11.3+ ships only `cli/dist/codebuddy-lite-wb.mjs`
/// without `codebuddy.js` or `codebuddy-headless.js`. That bundle requires
/// `CODEBUDDY_FORCE_LITE_WB_BUNDLE=1` and `--serve --acp` to expose ACP over
/// stdio.
pub(crate) fn is_lite_wb_only_bundle(entrypoint: &str) -> bool {
    let Some(cli_root) = Path::new(entrypoint).parent().and_then(Path::parent) else {
        return false;
    };
    let dist = cli_root.join("dist");
    let has_lite_wb =
        dist.join("codebuddy-lite-wb.mjs").is_file() || dist.join("codebuddy-lite-wb.js").is_file();
    if !has_lite_wb {
        return false;
    }
    let has_standard = [
        "codebuddy.js",
        "codebuddy.cjs",
        "codebuddy-headless.js",
        "codebuddy-headless.cjs",
    ]
    .iter()
    .any(|name| dist.join(name).is_file());
    !has_standard
}

static ACP_FLAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)(?:^|\s)--acp(?:\s|,|$)").expect("pattern"));

/// `discoverWorkBuddyExecutable({ … })` inputs.
#[derive(Clone, Default)]
pub struct WorkBuddyDiscoveryOptions {
    pub env: Option<EnvMap>,
    pub platform: Option<String>,
    pub homedir: Option<PathBuf>,
    pub read_environment: Option<ReadEnvironment>,
    pub run_probe: Option<ProbeRunner>,
    pub configured_executable: Option<String>,
    pub discover: Option<DiscoverFn>,
    pub probe: Option<RunBounded>,
}

/// `createWorkBuddyDiscovery(channel, { cache, ...discoveryOptions })`.
pub fn create_work_buddy_discovery(
    channel: WorkBuddyChannel,
    options: WorkBuddyDiscoveryOptions,
    cache: Option<CacheOptions>,
) -> CachedRuntimeDiscovery {
    CachedRuntimeDiscovery::new(
        Rc::new(move |signal| {
            let options = options.clone();
            Box::pin(
                async move { discover_work_buddy_executable(channel, options, Some(signal)).await },
            )
        }),
        cache,
    )
}

/// `workBuddyProbeEnvironment(environment)`.
fn work_buddy_probe_environment(base: &EnvMap, platform: &str) -> EnvMap {
    let mut environment = create_probe_environment_for_platform(base, platform);
    // The verified Windows bundle is an Electron host running its CLI as Node.
    // Losing this override would start the desktop application.
    for key in [
        "ELECTRON_RUN_AS_NODE",
        WORKBUDDY_LITE_WB_ENV,
        "WORKBUDDY_CONFIG_DIR",
        "CODEBUDDY_CONFIG_DIR",
        "CODEBUDDY_INTERNET_ENVIRONMENT",
        "PUPPYONE_AGENT_BACKEND",
    ] {
        if let Some(value) = base.get(key) {
            environment.insert(key.into(), value.clone());
        }
    }
    for &(key, value) in WORKBUDDY_HOST_ENVIRONMENT {
        environment.insert(key.into(), value.into());
    }
    environment.insert("CODEBUDDY_DISABLE_COMPILE_CACHE".into(), "1".into());
    environment
}

/// `discoverWorkBuddyExecutable({ channel, ...options })`.
pub async fn discover_work_buddy_executable(
    channel: WorkBuddyChannel,
    options: WorkBuddyDiscoveryOptions,
    signal: Option<CancelSignal>,
) -> AgentResult<Value> {
    let mut discovery =
        DiscoverExecutableOptions::new(channel.display_name, Rc::new(parse_work_buddy_version));
    discovery.installation_id = Some(channel.installation_id.into());
    discovery.additional_candidates = options.configured_executable.clone().into_iter().collect();
    discovery.env = options.env.clone();
    discovery.platform = options.platform.clone();
    discovery.homedir = options.homedir.clone();
    discovery.read_environment = options.read_environment.clone();
    discovery.run_probe = options.run_probe.clone();
    discovery.signal = signal.clone();
    discovery.build_environment = Some(Rc::new(move |base, login, homedir, platform| {
        build_work_buddy_environment(&channel, base, login, Some(homedir), platform)
    }));
    discovery.build_probe_environment = Some(Rc::new(|environment, _, _, platform| {
        Box::pin(async move { Ok(work_buddy_probe_environment(&environment, &platform)) })
    }));
    let result = match options.discover.as_ref() {
        Some(discover) => discover(discovery).await?,
        None => discover_executable(discovery).await?,
    };
    let mut readiness = result.clone();
    if result["status"] == "ready"
        && let Some(executable_path) = result
            .get("executablePath")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
    {
        let lite_wb_only = work_buddy_cli_entrypoint(&result).is_some_and(is_lite_wb_only_bundle);
        let mut runtime_env = environment_map(result.get("environment"));
        if lite_wb_only {
            runtime_env.insert(WORKBUDDY_LITE_WB_ENV.into(), "1".into());
            let mut next = Obj::from(&readiness)
                .set(
                    "environment",
                    crate::agent::transports::executable_discovery::environment_value(&runtime_env),
                )
                .set("acpLaunchMode", WORKBUDDY_LITE_WB_LAUNCH_MODE)
                .build();
            readiness = std::mem::take(&mut next);
        }
        let mut args: Vec<String> = result["argsPrefix"]
            .as_array()
            .map(|args| {
                args.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        args.push("--help".into());
        let run = BoundedRun {
            file: executable_path.to_string(),
            args,
            env: work_buddy_probe_environment(
                &runtime_env,
                options
                    .platform
                    .as_deref()
                    .unwrap_or(crate::agent::transports::bounded_process_probe::node_platform()),
            ),
            timeout_ms: limits::ACP_PROBE_TIMEOUT_MS,
            max_bytes: limits::ACP_PROBE_MAX_BYTES,
            label: format!("{} ACP", channel.display_name),
            signal: signal.clone(),
        };
        let probe = match options.probe.as_ref() {
            Some(probe) => probe(run).await,
            None => run_bounded(options.run_probe.clone(), run).await,
        };
        match probe {
            Ok(probe) => {
                let help = format!("{}\n{}", probe.stdout, probe.stderr);
                if probe.code != Some(0) || !ACP_FLAG.is_match(&help) {
                    readiness = Obj::from(&result)
                        .set("status", "protocol-unavailable")
                        .set("code", "PROTOCOL_UNAVAILABLE")
                        .set(
                            "message",
                            format!(
                                "This {} installation does not expose a usable Agent Client Protocol endpoint.",
                                channel.display_name
                            ),
                        )
                        .set("diagnostic", text::head16(help.trim(), 4_000))
                        .build();
                }
            }
            Err(error) => {
                if let Some(signal) = signal.as_ref() {
                    signal.check()?;
                }
                readiness = Obj::from(&result)
                    .set("status", "protocol-unavailable")
                    .set("code", "PROTOCOL_PROBE_FAILED")
                    .set(
                        "message",
                        format!(
                            "This {} installation could not verify its Agent Client Protocol endpoint.",
                            channel.display_name
                        ),
                    )
                    .set("diagnostic", error.message)
                    .build();
            }
        }
    }
    Ok(runtime_readiness(channel.id, &result, &readiness, true))
}

/// `parseWorkBuddyVersion(value)`.
pub fn parse_work_buddy_version(value: &str) -> Option<String> {
    parse_semantic_version(value, "")
}

/// `buildWorkBuddyEnvironment(channel, baseEnv, loginEnv, options)`.
pub fn build_work_buddy_environment(
    channel: &WorkBuddyChannel,
    base: &EnvMap,
    login: &EnvMap,
    homedir: Option<&Path>,
    platform: &str,
) -> EnvMap {
    let mut environment = build_agent_environment(base, login, platform);
    let read = |key: &str| environment.get(key).cloned();
    let default_home = crate::platform::paths::home_dir();
    let directory = work_buddy_config_directory(channel, &read, homedir.unwrap_or(&default_home))
        .to_string_lossy()
        .into_owned();
    for (key, value) in WORKBUDDY_HOST_ENVIRONMENT {
        environment.insert(key.to_string(), value.to_string());
    }
    environment.insert("WORKBUDDY_CONFIG_DIR".into(), directory.clone());
    environment.insert("CODEBUDDY_CONFIG_DIR".into(), directory);
    environment.insert(
        "CODEBUDDY_INTERNET_ENVIRONMENT".into(),
        channel.route.into(),
    );
    environment.insert("PUPPYONE_AGENT_BACKEND".into(), channel.id.into());
    environment
}
