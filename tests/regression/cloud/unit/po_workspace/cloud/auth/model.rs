#[allow(unused_imports)]
use super::*;

mod configuration_tests {
    use super::Environment;

    #[test]
    fn explicit_instance_is_origin_bound_and_never_falls_back() {
        let env = Environment::checked(
            "https://local.example/api/v1",
            "https://local.example",
            true,
        )
        .unwrap();
        assert!(
            Environment::checked("http://local.example/api/v1", "http://local.example", true)
                .is_err()
        );
        assert!(
            Environment::checked(
                "https://local.example/api/v1",
                "https://other.example",
                true
            )
            .is_err()
        );
        assert!(
            Environment::checked("https://puppyone.ai/api/v1", "https://puppyone.ai", true)
                .is_err()
        );
        let roundtrip: Environment =
            serde_json::from_slice(&serde_json::to_vec(&env).unwrap()).unwrap();
        assert_eq!(env, roundtrip);
        let path = std::env::temp_dir().join(format!("puppy-{}.json", uuid::Uuid::new_v4()));
        let sources = |name: &str| {
            (name == "PUPPYONE_DEPLOYMENT_FILE").then(|| path.to_string_lossy().to_string())
        };
        assert!(Environment::from_sources(None, sources).is_err());
        std::fs::write(&path, br#"{"schemaVersion":1,"apiBase":"https://local.example/api/v1","webOrigin":"https://local.example"}"#).unwrap();
        assert_eq!(Environment::from_sources(None, sources).unwrap(), env);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn self_hosted_tunnel_is_bound_to_its_exact_api() {
        let env = Environment::checked(
            "https://local.example:9443/api/v1",
            "https://local.example",
            true,
        )
        .unwrap();
        let accepts = |origin| {
            let address = format!(
                "{origin}/api/v1/hosts/devices/6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f/tunnel"
            );
            super::super::super::service::tunnel_address(&url::Url::parse(&address).unwrap(), &env)
        };
        assert!(accepts("wss://local.example:9443"));
        assert!(!accepts("wss://local.example:9444"));
        assert!(!accepts("ws://local.example:9443"));
        assert!(!accepts("wss://gateway.puppyone.ai"));
    }

    #[test]
    fn endpoints_follow_the_desktop_allowlist() {
        assert!(Environment::new("https://api.puppyone.ai/api/v1", "https://puppyone.ai").is_ok());
        assert!(Environment::new("http://127.0.0.1:9090/api/v1", "http://localhost:3000").is_ok());
        for (api, web) in [
            // Official hosts need HTTPS; other hosts are never Cloud.
            ("http://api.puppyone.ai/api/v1", "https://puppyone.ai"),
            ("https://api.example.com/api/v1", "https://puppyone.ai"),
            // `normalizeCloudApiBaseUrl` admits localhost and 127.0.0.1 only.
            ("http://[::1]:9090/api/v1", "http://localhost:3000"),
            // Paths, credentials and queries are rejected.
            ("https://api.puppyone.ai/v2", "https://puppyone.ai"),
            ("https://api.puppyone.ai/api/v1", "https://puppyone.ai/app"),
            ("https://user@api.puppyone.ai/api/v1", "https://puppyone.ai"),
            ("https://api.puppyone.ai/api/v1?x=1", "https://puppyone.ai"),
        ] {
            assert!(Environment::new(api, web).is_err(), "{api} {web}");
        }
    }

    /// `cloudEndpoint.test.mjs`: empty, non-HTTP and unparsable endpoints,
    /// an insecure production endpoint (never upgraded), internal and
    /// metadata targets and a lookalike parent domain are not Cloud; the
    /// PuppyOne family and localhost are; a trailing slash names the same
    /// endpoint and another host does not.
    #[test]
    fn endpoints_are_validated_never_upgraded_and_compare_after_normalizing() {
        let web = "https://puppyone.ai";
        for api in [
            "",
            "   ",
            "ftp://example.com/api/v1",
            "not a url",
            "http://api.puppyone.ai/api/v1",
            "https://example.com/api/v1",
            "http://169.254.169.254/latest/meta-data",
            "http://10.0.0.5/internal",
            "https://evil.puppyone.ai.attacker.com/api/v1",
        ] {
            assert!(Environment::new(api, web).is_err(), "{api}");
        }
        for api in [
            "https://api.puppyone.ai/api/v1",
            "https://subdomain.puppyone.ai/api/v1",
            "http://localhost:8000/api/v1",
        ] {
            assert_eq!(Environment::new(api, web).unwrap().api(), api);
        }
        let slash = Environment::new("https://subdomain.puppyone.ai/api/v1/", web).unwrap();
        assert_eq!(
            Ok(&slash),
            Environment::new("https://subdomain.puppyone.ai/api/v1", web).as_ref()
        );
        assert_ne!(
            Ok(&slash),
            Environment::new("https://api.puppyone.ai/api/v1", web).as_ref()
        );
    }

    #[test]
    fn the_packaged_configuration_is_public_and_versioned() {
        let ok = br#"{"schemaVersion":1,"apiBase":"https://api.puppyone.ai/api/v1","webOrigin":"https://puppyone.ai"}"#;
        let environment = Environment::from_packaged(ok).unwrap();
        assert_eq!(environment.api(), "https://api.puppyone.ai/api/v1");
        assert_eq!(environment.web(), "https://puppyone.ai");
        assert!(Environment::from_packaged(br#"{"schemaVersion":2,"apiBase":"https://api.puppyone.ai/api/v1","webOrigin":"https://puppyone.ai"}"#).is_err());
        assert!(Environment::from_packaged(b"{}").is_err());
        // The hosted Git mapping is only for a loopback API.
        assert_eq!(environment.hosted_git_origin(), None);
    }
}

mod reply_tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    fn environment() -> Environment {
        Environment::new("http://127.0.0.1:9/api/v1", "http://127.0.0.1:9").unwrap()
    }
    fn reply(value: serde_json::Value) -> AuthReply {
        serde_json::from_value(value).unwrap()
    }
    /// N-18: `buildSessionFromAuth`'s fallbacks.
    #[test]
    fn a_refresh_reply_falls_back_field_by_field() {
        let previous = Credential {
            version: 1,
            environment: environment(),
            user: "user-1".into(),
            email: "ada@example.test".into(),
            refresh: Secret("refresh-1".into()),
        };
        // Only an access token: everything else is the renewed credential's,
        // and there is no expiry.
        let session = Session::from_reply_or(
            environment(),
            reply(serde_json::json!({"access_token": "access-2"})),
            Some(&previous),
        )
        .unwrap();
        assert_eq!(session.credential.user, "user-1");
        assert_eq!(session.credential.email, "ada@example.test");
        assert_eq!(session.credential.refresh.0, "refresh-1");
        assert!(session.until > Instant::now() + Duration::from_secs(365 * 24 * 3600));
        // The token's subject names the account before the fallback does.
        let payload = URL_SAFE_NO_PAD.encode(br#"{"sub":"user-from-jwt"}"#);
        let token = format!("h.{payload}.s");
        let session = Session::from_reply_or(
            environment(),
            reply(
                serde_json::json!({"access_token": token, "user_email": "ADA@example.test",
                "expires_in": 120}),
            ),
            Some(&previous),
        )
        .unwrap();
        assert_eq!(session.credential.user, "user-from-jwt");
        assert_eq!(session.credential.email, "ada@example.test");
        // Without any of them a sign-in names the account by its email.
        let session = Session::from_reply(
            environment(),
            reply(
                serde_json::json!({"access_token": "opaque", "refresh_token": "r",
                "user": {"email": "ada@example.test"}}),
            ),
        )
        .unwrap();
        assert!(session.credential.user.starts_with("legacy:"));
        assert_eq!(session.credential.user.len(), "legacy:".len() + 32);
        // A sign-in still needs an email.
        assert!(
            Session::from_reply(
                environment(),
                reply(serde_json::json!({"access_token": "a", "refresh_token": "r"}))
            )
            .is_err()
        );
    }
}

mod request_policy_tests {
    use super::ApiRequest;
    use reqwest::Method;
    use std::time::Duration;

    #[test]
    fn only_exact_context_resolution_posts_can_be_retried_as_reads() {
        for (path, read_only) in [
            ("/projects/project-a/repository-context", true),
            ("/projects/project-a/workbench", false),
            ("/projects/project-a/workbench/file", false),
            ("/projects/project-a/nested/repository-context", false),
            ("/projects//repository-context", false),
        ] {
            let request = ApiRequest {
                idempotency_key: None,
                method: Method::POST,
                path: path.into(),
                query: Vec::new(),
                body: None,
            };
            assert_eq!(request.read_only(), read_only, "{path}");
        }
    }

    #[test]
    fn personal_agent_lifecycle_and_auth_posts_preserve_failure_status() {
        for path in [
            "/projects/project-a/workbench/personal-agent/open",
            "/projects/project-a/workbench/personal-agent/exec/ticket",
            "/projects/project-a/workbench/personal-agent/agents/codex/install",
            "/projects/project-a/workbench/personal-agent/agents/codex/auth/start",
            "/projects/project-a/workbench/personal-agent/agents/codex/auth/callback",
            "/projects/project-a/workbench/personal-agent/agents/codex/auth/logout",
        ] {
            let request = ApiRequest {
                idempotency_key: None,
                method: Method::POST,
                path: path.into(),
                query: Vec::new(),
                body: None,
            };
            assert!(
                request.preserves_failure(),
                "expected preserves_failure for {path}"
            );
        }
    }

    #[test]
    fn workbench_waits_and_file_transfers_get_their_own_budgets() {
        for (path, method, wait, seconds) in [
            ("/projects/project-a/workbench", Method::POST, false, 120),
            (
                "/projects/project-a/workbench/personal-agent/runs",
                Method::POST,
                false,
                1860,
            ),
            (
                "/projects/project-a/workbench/personal-agent/agents/claude/install",
                Method::POST,
                false,
                420,
            ),
            (
                "/projects/project-a/workbench/personal-agent/open",
                Method::POST,
                false,
                120,
            ),
            (
                "/projects/project-a/workbench/personal-agent",
                Method::GET,
                false,
                15,
            ),
            ("/projects/project-a/workbench", Method::GET, true, 65),
            ("/projects/project-a/workbench", Method::GET, false, 15),
            ("/projects/project-a/workbench/file", Method::GET, true, 600),
            (
                "/projects/project-a/workbench/file",
                Method::PUT,
                false,
                600,
            ),
            (
                "/projects/project-a/workbench/files",
                Method::POST,
                false,
                600,
            ),
            (
                "/projects/project-a/workbench/events",
                Method::GET,
                false,
                15,
            ),
            (
                "/projects/project-a/nested/workbench",
                Method::POST,
                false,
                15,
            ),
            ("/user/profile", Method::GET, true, 15),
        ] {
            let request = ApiRequest {
                idempotency_key: None,
                method,
                path: path.into(),
                query: if wait {
                    vec![("wait_seconds".into(), "20".into())]
                } else {
                    Vec::new()
                },
                body: None,
            };
            assert_eq!(request.timeout(), Duration::from_secs(seconds), "{path}");
        }
    }
}

mod session_retry_tests {
    use super::ApiRequest;
    use reqwest::Method;

    /// N-16: `isSafeSessionRetry`.
    #[test]
    fn only_reads_and_keyed_publication_creations_survive_a_new_session() {
        let key = "3f1c2b6e-4d5a-4b7c-8e9f-0a1b2c3d4e5f";
        let check = |method: Method, path: &str, key: Option<&str>| {
            ApiRequest {
                method,
                path: path.into(),
                query: vec![],
                body: None,
                idempotency_key: key.map(str::to_owned),
            }
            .safe_session_retry()
        };
        assert!(check(Method::GET, "/projects/p/workbench", None));
        assert!(check(Method::POST, "/projects/p/repository-context", None));
        assert!(check(Method::POST, "/projects/", Some(key)));
        assert!(check(
            Method::POST,
            "/projects/p/git-credentials",
            Some(key)
        ));
        assert!(check(
            Method::POST,
            "/projects/p/initialization/abandon",
            Some(key)
        ));
        assert!(check(
            Method::DELETE,
            "/projects/p/git-credentials/c",
            Some(key)
        ));
        // Unkeyed, a non-v4 key, or another mutation never resend.
        assert!(!check(Method::POST, "/projects/", None));
        assert!(!check(
            Method::POST,
            "/projects/",
            Some("3f1c2b6e-4d5a-1b7c-8e9f-0a1b2c3d4e5f")
        ));
        assert!(!check(Method::PUT, "/projects/p", Some(key)));
        assert!(!check(Method::POST, "/projects/p/agent-links", Some(key)));
    }
}
