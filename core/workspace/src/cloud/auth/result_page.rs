//! The page the browser shows when a sign-in ends (`respond` in
//! `loopback-callback-server.mjs`): the brand mark, a title, the outcome on
//! its tint, and the next step, in the app's language (else the browser's).
//! A successful sign-in also offers "Return to PuppyOne Desktop", a form
//! that POSTs to a one-time path on this listener so the app comes forward.
//! Self-contained: the listener closes before any asset could load.
use std::sync::OnceLock;

/// `PAGE_COPY` keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Success,
    Unrecognized,
    NotReady,
    AlreadyUsed,
    StateMismatch,
    Failed,
    StorageUnavailable,
}
impl Outcome {
    fn key(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Unrecognized => "unrecognized",
            Self::NotReady => "notReady",
            Self::AlreadyUsed => "alreadyUsed",
            Self::StateMismatch => "stateMismatch",
            Self::Failed => "failed",
            Self::StorageUnavailable => "storageUnavailable",
        }
    }
}

fn storage_unavailable_copy(locale: &str) -> (&'static str, &'static str, &'static str) {
    match locale {
        "es" => (
            "No se pudo guardar la sesión",
            "PuppyOne Desktop no puede acceder al almacenamiento seguro de credenciales en este dispositivo.",
            "Vuelve a la aplicación para ver cómo desbloquear o activar el almacén de credenciales del sistema.",
        ),
        "pt-BR" => (
            "Não foi possível salvar o login",
            "O PuppyOne Desktop não consegue acessar o armazenamento seguro de credenciais neste dispositivo.",
            "Volte ao aplicativo para ver como desbloquear ou ativar o armazenamento de credenciais do sistema.",
        ),
        "fr" => (
            "Impossible d’enregistrer la connexion",
            "PuppyOne Desktop ne peut pas accéder au stockage sécurisé des identifiants sur cet appareil.",
            "Retournez dans l’application pour voir comment déverrouiller ou activer le trousseau du système.",
        ),
        "de" => (
            "Anmeldung konnte nicht gespeichert werden",
            "PuppyOne Desktop kann auf diesem Gerät nicht auf den sicheren Anmeldedatenspeicher zugreifen.",
            "Kehre zur App zurück, um den Schlüsselbund oder die Anmeldeinformationsverwaltung zu aktivieren.",
        ),
        "ja" => (
            "ログイン情報を保存できませんでした",
            "このデバイスで安全な資格情報ストレージにアクセスできません。",
            "アプリに戻り、システムのキーチェーンや資格情報ストレージを有効またはロック解除する手順を確認してください。",
        ),
        "ko" => (
            "로그인을 저장할 수 없습니다",
            "이 기기에서 안전한 자격 증명 저장소에 접근할 수 없습니다.",
            "앱으로 돌아가 시스템 키체인 또는 자격 증명 저장소를 잠금 해제하거나 활성화하는 방법을 확인하세요.",
        ),
        "zh-Hans" => (
            "无法保存登录状态",
            "PuppyOne Desktop 无法访问此设备的安全凭据存储。",
            "请返回应用查看解锁或启用系统凭据存储的指引。",
        ),
        _ => (
            "Sign-in could not be saved",
            "PuppyOne Desktop cannot access secure credential storage on this device.",
            "Return to the app for steps to unlock or enable your system credential store.",
        ),
    }
}

fn data() -> &'static serde_json::Value {
    static DATA: OnceLock<serde_json::Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../../assets/auth/result-page.json"))
            .expect("generated result page copy")
    })
}

/// `matchLocale`.
fn match_locale(raw: &str) -> Option<&'static str> {
    let tag = raw.trim().replace('_', "-").to_lowercase();
    if tag == "zh"
        || ["zh-hans", "zh-cn", "zh-sg"]
            .iter()
            .any(|p| tag.starts_with(p))
    {
        return Some("zh-Hans");
    }
    if tag == "pt" || tag.starts_with("pt-") {
        return Some("pt-BR");
    }
    ["en", "es", "fr", "de", "ja", "ko"]
        .into_iter()
        .find(|locale| tag == *locale || tag.starts_with(&format!("{locale}-")))
}
/// `resolveCallbackLocale`: the app's language, else the browser's best.
pub(super) fn locale(app: &str, accept_language: Option<&str>) -> &'static str {
    if let Some(locale) = match_locale(app) {
        return locale;
    }
    let mut candidates: Vec<(f32, usize, &str)> = accept_language
        .unwrap_or_default()
        .split(',')
        .enumerate()
        .map(|(index, entry)| {
            let mut parts = entry.trim().split(';');
            let tag = parts.next().unwrap_or_default();
            let weight = parts
                .next()
                .and_then(|q| q.trim().strip_prefix("q=").or(q.trim().strip_prefix("Q=")))
                .and_then(|q| q.parse::<f32>().ok())
                .filter(|q| (0. ..=1.).contains(q))
                .unwrap_or(1.);
            (weight, index, tag)
        })
        .collect();
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    candidates
        .into_iter()
        .filter(|(weight, _, _)| *weight > 0.)
        .find_map(|(_, _, tag)| match_locale(tag))
        .unwrap_or("en")
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// The response bytes for `status`, with the return form when `return_path`
/// is the listener's one-time path.
pub(super) fn response(
    status: u16,
    outcome: Outcome,
    locale: &str,
    return_path: Option<&str>,
) -> Vec<u8> {
    let copy = &data()["copy"][locale];
    let text = |i: usize| copy[outcome.key()][i].as_str().unwrap_or_default();
    let (title, description, next) = match outcome {
        Outcome::StorageUnavailable => storage_unavailable_copy(locale),
        _ => (text(0), text(1), text(2)),
    };
    let success = outcome == Outcome::Success;
    let tone = if success {
        "--po-success"
    } else {
        "--po-danger"
    };
    let form = return_path.map(|path| {
        format!(
            r#"<form class="return-form" method="post" action="{}" target="puppyone-return-frame"><button class="return-button" type="submit">{}</button></form>"#,
            escape(path),
            escape(copy["returnButton"].as_str().unwrap_or_default())
        )
    });
    let body = format!(
        r#"<!doctype html>
<html lang="{locale}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="color-scheme" content="light dark">
  <title>{title} · PuppyOne Desktop</title>
  <style>
    :root {{ color-scheme: light; --po-inset: #e7e3db; --po-text: #292723; --po-text-inverse: #fffefa; --po-text-muted: #68645c; --po-text-subtle: #928c83; --po-success: #168145; --po-danger: #dc2626; }}
    * {{ box-sizing: border-box; }}
    html {{ min-height: 100%; }}
    body {{ min-height: 100vh; margin: 0; display: flex; align-items: center; justify-content: center; padding: 24px; background: var(--po-inset); color: var(--po-text); font-family: {font}, sans-serif; -webkit-font-smoothing: antialiased; }}
    main {{ width: min(100%, 380px); padding: 24px; text-align: center; }}
    .brand {{ display: block; width: 48px; height: 48px; margin: 0 auto 16px; opacity: .95; }}
    .brand svg {{ display: block; width: 100%; height: 100%; }}
    h1 {{ margin: 0 0 32px; font-size: 24px; font-weight: 600; line-height: 32px; }}
    .description {{ margin: 0; padding: 8px 12px; border-radius: 8px; color: var({tone}); background: color-mix(in srgb, var({tone}) 10%, transparent); font-size: 14px; line-height: 20px; }}
    .return-form {{ margin-top: 24px; }}
    .return-button {{ display: flex; align-items: center; justify-content: center; width: 100%; min-height: 40px; padding: 8px 16px; border: 0; border-radius: 6px; background: var(--po-text); color: var(--po-text-inverse); font: inherit; font-size: 14px; font-weight: 600; line-height: 20px; cursor: pointer; }}
    .return-button:hover {{ opacity: .9; }}
    .return-button:focus-visible {{ outline: 3px solid var(--po-success); outline-offset: 3px; }}
    .next-step {{ margin: {next_margin} 0 0; color: var(--po-text-subtle); font-size: 12px; line-height: 18px; }}
    @media (prefers-color-scheme: dark) {{
      :root {{ color-scheme: dark; --po-inset: #0d0d0d; --po-text: #fafafa; --po-text-inverse: #0a0a0a; --po-text-muted: #a1a1aa; --po-text-subtle: #71717a; --po-success: #34d399; --po-danger: #f87171; }}
    }}
  </style>
</head>
<body>
  <main role="{role}">
    <div class="brand">{mark}</div>
    <h1>{title}</h1>
    <p class="description">{description}</p>
    {form}
    <p class="next-step">{next}</p>
  </main>
  {frame}
</body>
</html>"#,
        title = escape(title),
        description = escape(description),
        next = escape(next),
        mark = data()["brandMark"].as_str().unwrap_or_default(),
        role = if success { "status" } else { "alert" },
        font = {
            let sans = &crate::platform::fonts::faces().sans;
            crate::platform::fonts::css(&sans.stack)
        },
        next_margin = if return_path.is_some() {
            "16px"
        } else {
            "24px"
        },
        form = form.unwrap_or_default(),
        frame = if return_path.is_some() {
            r#"<iframe name="puppyone-return-frame" title="" hidden></iframe>"#
        } else {
            ""
        },
    );
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Result",
    };
    let mut bytes = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; font-src data:; form-action 'self'; frame-src 'self'\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}
/// The return action's answer: nothing, and the app comes forward.
pub(super) fn returned() -> &'static [u8] {
    b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n"
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_page_speaks_the_apps_language_else_the_browsers() {
        assert_eq!(locale("zh-Hans", Some("en")), "zh-Hans");
        assert_eq!(locale("xx", Some("fr-CA;q=0.4, de;q=0.9, en;q=0")), "de");
        assert_eq!(locale("", Some("pt")), "pt-BR");
        assert_eq!(locale("", None), "en");
        let page = String::from_utf8(response(
            200,
            Outcome::Success,
            "en",
            Some("/auth/return/x"),
        ))
        .unwrap();
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(page.contains("Signed in successfully"));
        assert!(page.contains(r#"action="/auth/return/x""#));
        let page = String::from_utf8(response(409, Outcome::AlreadyUsed, "ja", None)).unwrap();
        assert!(page.contains("ログインリンクは使用済みです"));
        assert!(!page.contains("return-form\""));
        assert!(page.contains(r#"role="alert""#));
    }

    /// `electron.cloud-loopback-callback.test.mjs`: all eight Desktop
    /// languages have the whole page copy; each renders its success heading
    /// from the browser's language, the app's language comes first, and a
    /// sign-in the app did not complete has its own localized failure, with
    /// no return form. The page is self-contained: no script, no image, and
    /// a policy that allows only its inline style, embedded font and form.
    #[test]
    fn every_desktop_language_has_its_page_and_a_distinct_failure() {
        let copy = data()["copy"].as_object().unwrap();
        assert_eq!(
            copy.keys().map(String::as_str).collect::<Vec<_>>(),
            ["en", "es", "pt-BR", "fr", "de", "ja", "ko", "zh-Hans"]
        );
        let keys: Vec<_> = copy["en"].as_object().unwrap().keys().collect();
        for entry in copy.values() {
            let entry = entry.as_object().unwrap();
            assert_eq!(entry.keys().collect::<Vec<_>>(), keys);
            for (key, value) in entry {
                if matches!(key.as_str(), "returnButton" | "openAppManually") {
                    assert!(!value.as_str().unwrap().trim().is_empty());
                } else {
                    let lines = value.as_array().unwrap();
                    assert_eq!(lines.len(), 3, "{key}");
                    assert!(lines.iter().all(|l| !l.as_str().unwrap().trim().is_empty()));
                }
            }
        }
        for (accept, tag, heading) in [
            ("es-ES,es;q=0.9", "es", "Sesión iniciada correctamente"),
            ("pt-BR,pt;q=0.9", "pt-BR", "Login realizado com sucesso"),
            ("fr-FR,fr;q=0.9", "fr", "Connexion réussie"),
            ("de-DE,de;q=0.9", "de", "Anmeldung erfolgreich"),
            ("ja-JP,ja;q=0.9", "ja", "ログインが完了しました"),
            ("ko-KR,ko;q=0.9", "ko", "로그인 완료"),
            ("zh-CN,zh;q=0.9", "zh-Hans", "登录成功"),
        ] {
            let chosen = locale("", Some(accept));
            assert_eq!(chosen, tag);
            let page = String::from_utf8(response(
                200,
                Outcome::Success,
                chosen,
                Some("/auth/return/x"),
            ))
            .unwrap();
            assert!(page.contains(&format!(r#"<html lang="{tag}">"#)));
            assert!(page.contains(heading));
        }
        let preferred = locale("ja", Some("en-US"));
        let page = String::from_utf8(response(200, Outcome::Success, preferred, None)).unwrap();
        assert!(page.contains("ログインが完了しました"));
        let failed = String::from_utf8(response(
            400,
            Outcome::Failed,
            locale("", Some("zh-CN,zh;q=0.9,en;q=0.8")),
            None,
        ))
        .unwrap();
        assert!(failed.starts_with("HTTP/1.1 400 "));
        assert!(failed.contains(r#"<html lang="zh-Hans">"#));
        assert!(failed.contains("登录未完成") && failed.contains("请返回应用重试"));
        assert!(!failed.contains("登录成功") && !failed.contains("/auth/return/"));
        let success = String::from_utf8(response(
            200,
            Outcome::Success,
            "en",
            Some("/auth/return/x"),
        ))
        .unwrap();
        for part in [
            "Cache-Control: no-store",
            "default-src 'none'",
            "font-src data:",
            "form-action 'self'",
            "frame-src 'self'",
            "Return to PuppyOne Desktop",
            "You can close this browser tab.",
            r#"method="post""#,
            r#"target="puppyone-return-frame""#,
            r#"name="puppyone-return-frame""#,
        ] {
            assert!(success.contains(part), "{part}");
        }
        assert!(!success.contains("<script") && !success.contains("<img"));
        // The page is set in the browser's system face; it embeds none.
        assert!(!success.contains("@font-face"));

        for tag in ["en", "es", "pt-BR", "fr", "de", "ja", "ko", "zh-Hans"] {
            let page =
                String::from_utf8(response(503, Outcome::StorageUnavailable, tag, None)).unwrap();
            assert!(page.starts_with("HTTP/1.1 503 "));
            assert!(page.contains(&format!(r#"<html lang="{tag}">"#)));
            assert!(page.contains(r#"role="alert""#));
            assert!(!page.contains("/auth/return/"));
        }
        let zh_storage =
            String::from_utf8(response(503, Outcome::StorageUnavailable, "zh-Hans", None)).unwrap();
        assert!(zh_storage.contains("无法保存登录状态"));
        assert!(zh_storage.contains("安全凭据存储"));
        assert!(!zh_storage.contains("请返回应用重试"));
    }
}
