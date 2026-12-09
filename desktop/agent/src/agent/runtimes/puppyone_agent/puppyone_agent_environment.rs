//! `runtimes/puppyone-agent/puppyone-agent-environment.mjs`: the narrow
//! environment the product-owned worker inherits.
use super::puppyone_agent_public_identity::BUILT_IN_AGENT_DISPLAY_NAME;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::platform::paths;

/// General variables a narrowly-scoped Agent process keeps (paths, locale,
/// terminal, certificates, proxies, Windows system paths).
pub const EXACT_ENVIRONMENT_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "LANG",
    "TERM",
    "COLORTERM",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SYSTEMROOT",
    "SystemRoot",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
];

/// `PUPPYONE_PROVIDER_ENVIRONMENT_KEYS`: the built-in provider contract of
/// the adopted Pi SDK. Arbitrary `*_API_KEY` variables are deliberately
/// excluded.
pub const PUPPYONE_PROVIDER_ENVIRONMENT_KEYS: &[&str] = &[
    "AI_GATEWAY_API_KEY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_OAUTH_TOKEN",
    "ANT_LING_API_KEY",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_PROFILE",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_BEARER_TOKEN_BEDROCK",
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
    "AWS_CONTAINER_CREDENTIALS_FULL_URI",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
    "AWS_ROLE_ARN",
    "AWS_ROLE_SESSION_NAME",
    "AWS_ENDPOINT_URL_BEDROCK_RUNTIME",
    "AWS_BEDROCK_SKIP_AUTH",
    "AWS_BEDROCK_FORCE_HTTP1",
    "AWS_BEDROCK_FORCE_CACHE",
    "AZURE_OPENAI_API_KEY",
    "AZURE_OPENAI_BASE_URL",
    "AZURE_OPENAI_ENDPOINT",
    "AZURE_OPENAI_RESOURCE_NAME",
    "AZURE_OPENAI_API_VERSION",
    "AZURE_OPENAI_DEPLOYMENT_NAME_MAP",
    "BASETEN_API_KEY",
    "CEREBRAS_API_KEY",
    "CLOUDFLARE_API_KEY",
    "CLOUDFLARE_ACCOUNT_ID",
    "CLOUDFLARE_GATEWAY_ID",
    "COPILOT_GITHUB_TOKEN",
    "DEEPSEEK_API_KEY",
    "FIREWORKS_API_KEY",
    "GCLOUD_PROJECT",
    "GEMINI_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_API_KEY",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_CLOUD_PROJECT",
    "GROQ_API_KEY",
    "HF_TOKEN",
    "KIMI_API_KEY",
    "MINIMAX_API_KEY",
    "MINIMAX_CN_API_KEY",
    "MISTRAL_API_KEY",
    "MOONSHOT_API_KEY",
    "NVIDIA_API_KEY",
    "OPENAI_API_KEY",
    "OPENCODE_API_KEY",
    "OPENROUTER_API_KEY",
    "QWEN_TOKEN_PLAN_API_KEY",
    "QWEN_TOKEN_PLAN_CN_API_KEY",
    "RADIUS_API_KEY",
    "TOGETHER_API_KEY",
    "XAI_API_KEY",
    "XIAOMI_API_KEY",
    "XIAOMI_TOKEN_PLAN_CN_API_KEY",
    "XIAOMI_TOKEN_PLAN_AMS_API_KEY",
    "XIAOMI_TOKEN_PLAN_SGP_API_KEY",
    "ZAI_API_KEY",
    "ZAI_CODING_CN_API_KEY",
];

/// `buildPuppyOneAgentEnvironment(baseEnv, { profilePath, platform })`.
pub fn build_puppyone_agent_environment(
    base: &EnvMap,
    profile_path: &str,
    platform: &str,
) -> AgentResult<EnvMap> {
    if !paths::is_absolute(profile_path) {
        return Err(AgentError::new(format!(
            "{BUILT_IN_AGENT_DISPLAY_NAME} requires an absolute managed profile path."
        ))
        .with_name("TypeError"));
    }
    let mut environment: EnvMap = base
        .iter()
        .map(|(key, value)| (environment_key(key, platform), value))
        .filter(|(key, _)| {
            EXACT_ENVIRONMENT_KEYS.contains(&key.as_str())
                || key.starts_with("LC_")
                || PUPPYONE_PROVIDER_ENVIRONMENT_KEYS.contains(&key.as_str())
        })
        .map(|(key, value)| (key, value.clone()))
        .collect();
    let home = paths::absolute(profile_path);
    environment.insert("TERM".into(), "dumb".into());
    environment.insert("PUPPYONE_AGENT".into(), "1".into());
    environment.insert(
        "PUPPYONE_AGENT_HOME".into(),
        home.to_string_lossy().into_owned(),
    );
    environment.insert(
        "PI_CODING_AGENT_DIR".into(),
        paths::resolve(&home, "pi").to_string_lossy().into_owned(),
    );
    environment.insert(
        "PI_CODING_AGENT_SESSION_DIR".into(),
        paths::resolve(&home, "sessions")
            .to_string_lossy()
            .into_owned(),
    );
    environment.insert("ELECTRON_RUN_AS_NODE".into(), "1".into());
    if platform == "win32" {
        environment.insert(
            "PATHEXT".into(),
            environment
                .get("PATHEXT")
                .cloned()
                .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()),
        );
    }
    Ok(environment)
}

/// `stripPuppyOneProviderCredentials(environment, { platform })`: provider
/// credentials reach the model runtime, never model-callable shell
/// subprocesses. Windows names match case-insensitively (`OpenAI_API_KEY`).
pub fn strip_puppyone_provider_credentials(environment: &EnvMap, platform: &str) -> EnvMap {
    environment
        .iter()
        .filter(|(key, _)| {
            !PUPPYONE_PROVIDER_ENVIRONMENT_KEYS.contains(&environment_key(key, platform).as_str())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The name an inherited variable is matched (and kept) under: Windows
/// environment names are case-insensitive, including the usual `Path` and
/// `ComSpec`, so they are canonicalized to upper case there.
fn environment_key(key: &str, platform: &str) -> String {
    if platform == "win32" {
        key.to_uppercase()
    } else {
        key.to_string()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn windows_base(path_key: &str) -> EnvMap {
        EnvMap::from([
            (path_key.into(), r"C:\Tools;C:\Windows\System32".into()),
            ("ComSpec".into(), r"C:\Windows\System32\cmd.exe".into()),
            ("SystemRoot".into(), r"C:\Windows".into()),
            ("pathext".into(), ".EXE;.CMD".into()),
            ("userprofile".into(), r"C:\Users\tester".into()),
            ("openai_api_key".into(), "provider-fixture".into()),
            ("internal_api_key".into(), "must-not-inherit".into()),
            ("pi_coding_agent_dir".into(), r"C:\untrusted".into()),
        ])
    }

    /// `preserves Windows %s and canonicalizes allowed environment names`.
    #[test]
    fn windows_names_are_matched_case_insensitively_and_canonicalized() {
        for path_key in ["Path", "path", "PATH"] {
            let environment =
                build_puppyone_agent_environment(&windows_base(path_key), "/managed", "win32")
                    .unwrap();
            for (key, value) in [
                ("PATH", r"C:\Tools;C:\Windows\System32"),
                ("COMSPEC", r"C:\Windows\System32\cmd.exe"),
                ("SYSTEMROOT", r"C:\Windows"),
                ("PATHEXT", ".EXE;.CMD"),
                ("USERPROFILE", r"C:\Users\tester"),
                ("OPENAI_API_KEY", "provider-fixture"),
            ] {
                assert_eq!(
                    environment.get(key).map(String::as_str),
                    Some(value),
                    "{path_key}: {key}"
                );
            }
            assert!(
                environment.keys().all(|key| *key == key.to_uppercase()),
                "{environment:?}"
            );
            assert!(!environment.contains_key("INTERNAL_API_KEY"));
            assert_ne!(environment["PI_CODING_AGENT_DIR"], r"C:\untrusted");
            assert!(
                !strip_puppyone_provider_credentials(&environment, "win32")
                    .contains_key("OPENAI_API_KEY")
            );
        }
    }

    #[test]
    fn windows_default_pathext_applies_only_when_none_is_inherited() {
        let environment =
            build_puppyone_agent_environment(&EnvMap::new(), "/managed", "win32").unwrap();
        assert_eq!(environment["PATHEXT"], ".COM;.EXE;.BAT;.CMD");
    }

    /// `strips Windows credential aliases before exposing an environment to
    /// shell tools`.
    #[test]
    fn windows_credential_aliases_are_stripped_from_shell_environments() {
        assert_eq!(
            strip_puppyone_provider_credentials(
                &EnvMap::from([
                    ("Path".into(), r"C:\Tools".into()),
                    ("OpenAI_API_KEY".into(), "provider-fixture".into()),
                    ("aws_secret_access_key".into(), "aws-fixture".into()),
                ]),
                "win32"
            ),
            EnvMap::from([("Path".into(), r"C:\Tools".into())])
        );
    }

    /// `keeps POSIX environment names case-sensitive`.
    #[test]
    fn posix_names_stay_case_sensitive() {
        let environment = build_puppyone_agent_environment(
            &EnvMap::from([
                ("PATH".into(), "/bin".into()),
                ("Path".into(), "/ignored".into()),
                ("openai_api_key".into(), "ignored".into()),
            ]),
            "/managed",
            "linux",
        )
        .unwrap();
        assert_eq!(environment["PATH"], "/bin");
        assert!(!environment.contains_key("Path"));
        assert!(!environment.contains_key("openai_api_key"));
        assert!(!environment.contains_key("OPENAI_API_KEY"));
        let kept = EnvMap::from([("openai_api_key".into(), "lower".into())]);
        assert_eq!(strip_puppyone_provider_credentials(&kept, "darwin"), kept);
    }
}
