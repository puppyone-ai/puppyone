//! GitHub Copilot, whole: offered on cloud computers; no local runtime yet.
use super::spec;
use crate::agent::runtime::provider_bundle::ProviderBundle;

pub fn bundle() -> ProviderBundle {
    ProviderBundle::new(spec::provider_spec())
}
