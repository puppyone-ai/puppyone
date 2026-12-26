//! The runtime definition of a data-defined ACP product: generic discovery of
//! its launch program and the generic ACP adapter, with no product policy.
use super::{AcpRegistryProduct, LaunchExecutable, current_platform_key};
use crate::agent::contract::js::Obj;
use crate::agent::contract::local_installation::Locator;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::protocols::acp::acp_runtime_adapter::{
    AcpRuntimeAdapter, Logger, readiness_args_prefix,
};
use crate::agent::protocols::acp::acp_standby::AcpStandbyPool;
use crate::agent::runtime::agent_runtime_manifest::{
    define_agent_runtime_manifest, runtime_descriptor_from_manifest,
};
use crate::agent::runtime::agent_runtime_port::AgentRuntimeAdapter;
use crate::agent::runtime::agent_runtime_registry::{RuntimeDefinition, RuntimeDiscovery};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::runtimes::cursor::cursor_runtime_definition::{
    acp_adapter_options, acp_standby_dispose, apply_acp_sandbox,
};
use crate::agent::tooling::connections::runtime_discovery_cache::CachedRuntimeDiscovery;
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::tooling::installation::installation_definition::{
    CandidateSpec, InstallationDefinition, NameSpec, join,
};
use crate::agent::transports::executable_discovery::{
    DiscoverExecutableOptions, discover_executable, parse_semantic_version, runtime_readiness,
};
use po_provider_catalog::acp_specs::{BuiltinAcpProduct, builtin_acp_products};
use serde_json::{Value, json};
use std::rc::Rc;

/// The built-in data-defined products (`assets/agents/acp/`) as Provider
/// bundles. An entry that does not read is left out with a diagnostic (the
/// tests read every entry).
pub fn builtin_bundles() -> Vec<ProviderBundle> {
    builtin_acp_products()
        .filter_map(|catalog| {
            let agent = catalog.agent;
            let read = agent.agent_json().ok_or_else(|| {
                crate::agent::domain::agent_error::AgentError::new("agent.json is missing")
            });
            match read.and_then(|json| {
                AcpRegistryProduct::from_agent_json(
                    agent.id,
                    json,
                    std::path::Path::new(&agent.asset_dir()),
                )
            }) {
                Ok(product) => Some(bundle(product, catalog)),
                Err(error) => {
                    po_platform::diagnosticln!(
                        "puppyone skipped the built-in ACP product {}: {}",
                        agent.id,
                        error.message
                    );
                    None
                }
            }
        })
        .collect()
}

/// Register an installed CLI in both the Server scanner and the desktop picker.
/// A package runner or an archive alone provides no local CLI to scan for.
fn bundle(product: AcpRegistryProduct, catalog: BuiltinAcpProduct) -> ProviderBundle {
    let mut bundle = ProviderBundle::new(catalog.spec);
    if let Some(agent) = catalog.local_agent
        && let Locator::Path(names) = agent.locator
    {
        let definition = InstallationDefinition::named(agent.id, agent.label, names)
            .with_candidates(move |context| {
                if context.platform == "win32" || !context.homedir.is_absolute() {
                    return Ok(Vec::new());
                }
                Ok(names
                    .iter()
                    .map(|name| {
                        CandidateSpec::new(
                            join(context.homedir, &[".local", "bin", name]),
                            "product-fallback",
                        )
                    })
                    .collect())
            });
        bundle.installations.push(definition);
        bundle.local_agents.push(agent);
    }
    let product = Rc::new(product);
    bundle.runtimes = Some(Rc::new(move |context: &RuntimeBuildContext| {
        let discovery = context
            .discoveries
            .get(&product.provider_id)
            .cloned()
            .unwrap_or_else(|| {
                cached_discovery(product.clone(), Some(context.read_environment.clone()))
            });
        match build_runtime(
            product.clone(),
            discovery,
            context.logger.clone(),
            context.app_version(),
            Some(context.acp_standby.clone()),
        ) {
            Ok(definition) => ProviderRuntimes::of(vec![definition]),
            Err(error) => {
                po_platform::diagnosticln!(
                    "puppyone could not define the ACP product {}: {}",
                    product.provider_id,
                    error.message
                );
                ProviderRuntimes::default()
            }
        }
    }));
    bundle
}

fn cached_discovery(
    product: Rc<AcpRegistryProduct>,
    read_environment: Option<ReadEnvironment>,
) -> Rc<dyn RuntimeDiscovery> {
    Rc::new(CachedRuntimeDiscovery::new(
        Rc::new(move |signal| {
            let product = product.clone();
            let read_environment = read_environment.clone();
            Box::pin(async move { discover(&product, Some(signal), read_environment).await })
        }),
        None,
    ))
}

/// The runtime definition for `product`. `discovery` replaces the generic
/// discovery of its launch program.
pub fn create_acp_registry_runtime_definition(
    product: AcpRegistryProduct,
    discovery: Option<Rc<dyn RuntimeDiscovery>>,
    logger: Option<Logger>,
    app_version: Option<&str>,
) -> AgentResult<RuntimeDefinition> {
    let product = Rc::new(product);
    let discovery = discovery.unwrap_or_else(|| cached_discovery(product.clone(), None));
    build_runtime(product, discovery, logger, app_version, None)
}

fn build_runtime(
    product: Rc<AcpRegistryProduct>,
    discovery: Rc<dyn RuntimeDiscovery>,
    logger: Option<Logger>,
    app_version: Option<&str>,
    standby: Option<AcpStandbyPool>,
) -> AgentResult<RuntimeDefinition> {
    let manifest = define_agent_runtime_manifest(&manifest(&product))?;
    let descriptor = runtime_descriptor_from_manifest(&manifest)?;
    let app_version = app_version.unwrap_or("0.0.0").to_string();
    let agent_args = product
        .launch(current_platform_key().as_deref())
        .map(|launch| launch.args)
        .unwrap_or_default();
    Ok(RuntimeDefinition {
        manifest,
        discovery,
        dispose: acp_standby_dispose(standby.clone()),
        create_adapter: Rc::new(move |options| {
            let mut acp = acp_adapter_options(&options, &descriptor, &app_version, logger.clone());
            acp.standby = standby.clone();
            apply_acp_sandbox(&mut acp, &options, &product.provider_id)?;
            let name = &product.entry.name;
            acp.account_type = Some(product.provider_id.clone());
            acp.created_title = Some(format!("New {name} session"));
            acp.resumed_title = Some(format!("{name} session"));
            let mut args = readiness_args_prefix(&acp.readiness);
            args.extend(agent_args.iter().cloned());
            acp.process_args = Some(Rc::new(move |_, _, _| args.clone()));
            acp.event_source = Some(format!("{}-acp", product.provider_id));
            Ok(Rc::new(AcpRuntimeAdapter::new(acp)?) as Rc<dyn AgentRuntimeAdapter>)
        }),
    })
}

/// Finds the product's launch program and reports its readiness; the
/// readiness `argsPrefix` carries the runner's arguments (`-y <package>`) and
/// its `environment` the entry's variables.
pub async fn discover_acp_registry_product(
    product: &AcpRegistryProduct,
    signal: Option<CancelSignal>,
) -> AgentResult<Value> {
    discover(product, signal, None).await
}

async fn discover(
    product: &AcpRegistryProduct,
    signal: Option<CancelSignal>,
    read_environment: Option<ReadEnvironment>,
) -> AgentResult<Value> {
    let id = product.provider_id.as_str();
    let name = product.entry.name.as_str();
    let Some(launch) = product.launch(current_platform_key().as_deref()) else {
        let missing = json!({
            "status": "not-installed",
            "code": "RUNTIME_NOT_INSTALLED",
            "version": null,
            "executablePath": null,
            "environment": {},
            "message": format!("{name} is not installed on this computer."),
        });
        return Ok(runtime_readiness(id, &missing, &missing, true));
    };
    let mut options =
        DiscoverExecutableOptions::new(name, Rc::new(|output| parse_semantic_version(output, "")));
    let runner = match &launch.executable {
        LaunchExecutable::OnPath(program) => {
            options.executable_names = vec![NameSpec::from(program.as_str())];
            true
        }
        LaunchExecutable::UserInstalled(program) => {
            // Only a shipped command has an installation definition. Use the
            // same login-shell snapshot and fallback paths as the picker.
            if let Some(read_environment) = read_environment {
                options.installation_id = Some(id.to_owned());
                options.read_environment = Some(read_environment);
            } else {
                options.executable_names = vec![NameSpec::from(program.as_str())];
            }
            false
        }
        LaunchExecutable::Installed(path) => {
            options.additional_candidates = vec![path.to_string_lossy().into_owned()];
            options.search_path = false;
            false
        }
    };
    options.signal = signal;
    let discovered = discover_executable(options).await?;
    let mut args_prefix = readiness_args_prefix(&discovered);
    args_prefix.extend(launch.runner_args.iter().cloned());
    let mut environment = discovered["environment"].clone();
    if let Some(environment) = environment.as_object_mut() {
        for (key, value) in &launch.env {
            environment.insert(key.clone(), Value::String(value.clone()));
        }
    }
    let mut readiness = Obj::from(&discovered)
        .set("argsPrefix", args_prefix)
        .set("environment", environment);
    // A runner's `--version` is the runner's own; the entry names the agent's.
    if runner && discovered["status"] == "ready" {
        readiness = readiness.set("version", product.entry.version.as_str());
    }
    Ok(runtime_readiness(id, &discovered, &readiness.build(), true))
}

fn manifest(product: &AcpRegistryProduct) -> Value {
    let entry = &product.entry;
    let publisher = if entry.authors.is_empty() {
        entry.name.clone()
    } else {
        entry.authors.join(", ")
    };
    let source = entry
        .repository
        .as_deref()
        .map(|url| {
            url.trim_start_matches("https://")
                .trim_start_matches("http://")
        })
        .filter(|source| !source.is_empty() && source.chars().count() <= 80);
    Obj::new()
        .set("id", product.provider_id.as_str())
        .set("displayName", entry.name.as_str())
        .opt(
            "description",
            entry
                .description
                .as_deref()
                .map(|text| text.chars().take(2_000).collect::<String>()),
        )
        .set("iconKey", product.provider_id.as_str())
        .set("priority", 50)
        .set(
            "execution",
            json!({
                "kind": "local-process",
                "distribution": "user-installed",
                "controller": "bundled-adapter",
            }),
        )
        .set(
            "protocol",
            json!({ "kind": "acp", "transport": "stdio-json-rpc" }),
        )
        .set(
            "integration",
            json!({ "kind": "native-protocol", "adapter": "generic-acp" }),
        )
        .set(
            "trust",
            json!({
                "level": "first-party",
                "publisher": publisher.chars().take(160).collect::<String>(),
            }),
        )
        .set(
            "ownership",
            json!({
                "harness": "runtime",
                "credentials": ["runtime"],
                "models": "runtime",
                "billing": ["runtime"],
                "session": "runtime",
            }),
        )
        .opt("source", source)
        .set("compatibility", "acp-registry")
        .build()
}
