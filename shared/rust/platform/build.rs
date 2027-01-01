//! Compile-time i18n validator and typed catalog generator for `po-platform`.
//!
//! Enforces three invariants on every build so localization regressions fail
//! at compile time rather than silently falling back to English at runtime:
//! 1. `assets/native-locales/` contains one JSON file per `productionReady`
//!    locale declared in `assets/locales.json` — no missing locales and no
//!    stray codes (such as `zh-CN` instead of `zh-Hans`).
//! 2. Every native locale file has the exact same key set as `en.json`, with
//!    non-empty string values and balanced ICU `{...}` syntax.
//! 3. Every translation preserves the exact ICU placeholder variable set
//!    (`{app}`, `{count}`, `{shortcut}`, …) declared by `en.json`.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

const AHEAD_CATALOGS: [&str; 6] = [
    "assets/sign-in-explainer.json",
    "assets/onboarding-value.json",
    "assets/onboarding-home.json",
    "assets/cloud-computer-screen.json",
    "assets/computer-mode.json",
    "assets/html-visual-copy.json",
];

fn main() {
    #[cfg(feature = "desktop-video")]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/platform/attached_devices/iphone_mirroring/native.m");
        println!("cargo:rerun-if-changed=src/platform/attached_devices/iphone_mirroring/input.h");
        println!("cargo:rerun-if-changed=src/platform/attached_devices/iphone_mirroring/navigation.h");
        cc::Build::new()
            .file("src/platform/attached_devices/iphone_mirroring/native.m")
            .flags(["-fobjc-arc", "-fblocks"])
            .compile("po_iphone_mirror");
        for framework in [
            "ScreenCaptureKit",
            "ApplicationServices",
            "AppKit",
            "CoreMedia",
            "CoreVideo",
            "CoreGraphics",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../../..");

    let locales_json_path = repo_root.join("assets/locales.json");
    println!("cargo:rerun-if-changed={}", locales_json_path.display());

    let locales_manifest: Value = read_json(&locales_json_path);
    let prod_locales: Vec<String> = locales_manifest["locales"]
        .as_array()
        .expect("assets/locales.json missing `locales` array")
        .iter()
        .filter(|entry| entry["productionReady"].as_bool() == Some(true))
        .map(|entry| {
            entry["locale"]
                .as_str()
                .expect("locale entry missing string `locale`")
                .to_owned()
        })
        .collect();
    assert!(
        !prod_locales.is_empty(),
        "assets/locales.json must declare at least one productionReady locale"
    );
    assert!(
        prod_locales.iter().any(|l| l == "en"),
        "assets/locales.json must include `en` as a productionReady locale"
    );

    // Verify every `ahead` catalog covers all productionReady locales.
    for rel in AHEAD_CATALOGS {
        let path = repo_root.join(rel);
        println!("cargo:rerun-if-changed={}", path.display());
        let doc = read_json(&path);
        let locales_obj = doc["locales"]
            .as_object()
            .unwrap_or_else(|| panic!("{rel} missing `locales` object"));
        for code in &prod_locales {
            let cat = locales_obj
                .get(code)
                .and_then(Value::as_object)
                .unwrap_or_else(|| panic!("{rel} missing productionReady locale `{code}`"));
            for (k, v) in cat {
                let s = v
                    .as_str()
                    .unwrap_or_else(|| panic!("{rel} ({code}): key `{k}` is not a string"));
                assert!(!s.trim().is_empty(), "{rel} ({code}): key `{k}` is empty");
            }
        }
    }

    // Validate `assets/native-locales/{locale}.json` directory strictly.
    let native_dir = repo_root.join("assets/native-locales");
    println!("cargo:rerun-if-changed={}", native_dir.display());
    assert!(
        native_dir.is_dir(),
        "missing native locale directory: {}",
        native_dir.display()
    );

    let prod_set: BTreeSet<&str> = prod_locales.iter().map(String::as_str).collect();
    let mut found_files: BTreeSet<String> = BTreeSet::new();
    for entry in fs::read_dir(&native_dir).expect("read assets/native-locales") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("utf-8 json stem")
            .to_owned();
        assert!(
            prod_set.contains(stem.as_str()),
            "unexpected native locale file `{}` — only productionReady locales {:?} are allowed",
            path.display(),
            prod_locales
        );
        found_files.insert(stem);
    }

    let mut catalogs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for code in &prod_locales {
        assert!(
            found_files.contains(code),
            "missing native locale file assets/native-locales/{code}.json"
        );
        let path = native_dir.join(format!("{code}.json"));
        println!("cargo:rerun-if-changed={}", path.display());
        let doc = read_json(&path);
        let obj = doc
            .as_object()
            .unwrap_or_else(|| panic!("{} must be a flat JSON object", path.display()));
        let mut map = BTreeMap::new();
        for (k, v) in obj {
            let text = v.as_str().unwrap_or_else(|| {
                panic!("assets/native-locales/{code}.json: `{k}` must be a string")
            });
            assert!(
                !text.trim().is_empty(),
                "assets/native-locales/{code}.json: `{k}` must not be empty"
            );
            map.insert(k.clone(), text.to_owned());
        }
        catalogs.insert(code.clone(), map);
    }

    let en_catalog = &catalogs["en"];
    let en_keys: BTreeSet<&String> = en_catalog.keys().collect();
    let mut en_vars: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (k, v) in en_catalog {
        let vars = extract_icu_vars(v).unwrap_or_else(|err| {
            panic!("assets/native-locales/en.json `{k}` invalid ICU syntax: {err}")
        });
        en_vars.insert(k.as_str(), vars);
    }

    for code in &prod_locales {
        if code == "en" {
            continue;
        }
        let cat = &catalogs[code];
        let keys: BTreeSet<&String> = cat.keys().collect();
        let missing: Vec<&String> = en_keys.difference(&keys).copied().collect();
        let extra: Vec<&String> = keys.difference(&en_keys).copied().collect();
        assert!(
            missing.is_empty(),
            "assets/native-locales/{code}.json is missing {} key(s) present in en.json: {:?}",
            missing.len(),
            &missing[..missing.len().min(10)]
        );
        assert!(
            extra.is_empty(),
            "assets/native-locales/{code}.json has {} unknown key(s) absent from en.json: {:?}",
            extra.len(),
            &extra[..extra.len().min(10)]
        );
        for (k, v) in cat {
            let vars = extract_icu_vars(v).unwrap_or_else(|err| {
                panic!("assets/native-locales/{code}.json `{k}` invalid ICU syntax: {err}")
            });
            let expected = &en_vars[k.as_str()];
            assert_eq!(
                &vars, expected,
                "assets/native-locales/{code}.json `{k}` ICU placeholder mismatch: expected {expected:?}, got {vars:?} in `{v}`"
            );
        }
    }

    // Generate `OUT_DIR/generated_locales.rs`.
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let generated_path = out_dir.join("generated_locales.rs");
    let mut code = String::new();
    code.push_str("// @generated by crates/po-platform/build.rs — do not edit by hand.\n\n");

    // 1. `LocaleId` enum in manifest order.
    code.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\n");
    code.push_str("#[repr(u8)]\n");
    code.push_str("pub enum LocaleId {\n");
    for (idx, loc) in prod_locales.iter().enumerate() {
        let variant = locale_variant_name(loc);
        code.push_str(&format!("    {variant} = {idx},\n"));
    }
    code.push_str("}\n\n");

    code.push_str("impl LocaleId {\n");
    code.push_str(&format!(
        "    pub const COUNT: usize = {};\n",
        prod_locales.len()
    ));
    code.push_str(&format!(
        "    pub const ALL: [Self; {}] = [\n",
        prod_locales.len()
    ));
    for loc in &prod_locales {
        code.push_str(&format!("        Self::{},\n", locale_variant_name(loc)));
    }
    code.push_str("    ];\n\n");

    code.push_str("    pub const fn code(self) -> &'static str {\n");
    code.push_str("        match self {\n");
    for loc in &prod_locales {
        code.push_str(&format!(
            "            Self::{} => {:?},\n",
            locale_variant_name(loc),
            loc
        ));
    }
    code.push_str("        }\n");
    code.push_str("    }\n\n");

    code.push_str("    pub const fn index(self) -> usize {\n");
    code.push_str("        self as usize\n");
    code.push_str("    }\n\n");

    code.push_str("    pub fn from_code(code: &str) -> Option<Self> {\n");
    code.push_str("        match code {\n");
    for loc in &prod_locales {
        code.push_str(&format!(
            "            {:?} => Some(Self::{}),\n",
            loc,
            locale_variant_name(loc)
        ));
    }
    code.push_str("            _ => None,\n");
    code.push_str("        }\n");
    code.push_str("    }\n\n");

    code.push_str("    pub const fn from_index(index: usize) -> Self {\n");
    code.push_str("        match index {\n");
    for (idx, loc) in prod_locales.iter().enumerate() {
        code.push_str(&format!(
            "            {idx} => Self::{},\n",
            locale_variant_name(loc)
        ));
    }
    code.push_str("            _ => Self::En,\n");
    code.push_str("        }\n");
    code.push_str("    }\n");
    code.push_str("}\n\n");

    // 2. Embedded per-locale native catalog JSONs (validated above; zero en-fallback).
    code.push_str(&format!(
        "pub(crate) const NATIVE_CATALOG_SOURCES: [(LocaleId, &str); {}] = [\n",
        prod_locales.len()
    ));
    for loc in &prod_locales {
        let variant = locale_variant_name(loc);
        code.push_str(&format!(
            "    (LocaleId::{variant}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../../assets/native-locales/{loc}.json\"))),\n"
        ));
    }
    code.push_str("];\n\n");

    // 3. Compile-time typed `MsgKey` newtype + constants for every validated native key.
    code.push_str("/// A compile-time validated localization message key.\n");
    code.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\n");
    code.push_str("pub struct MsgKey(&'static str);\n");
    code.push_str("impl MsgKey {\n");
    code.push_str("    pub const fn as_str(self) -> &'static str {\n");
    code.push_str("        self.0\n");
    code.push_str("    }\n");
    code.push_str("}\n\n");

    code.push_str("/// Compile-time validated native catalog keys.\n");
    code.push_str("#[allow(dead_code)]\n");
    code.push_str("pub mod keys {\n");
    code.push_str("    use super::MsgKey;\n");
    let mut used_idents: BTreeSet<String> = BTreeSet::new();
    for key in en_catalog.keys() {
        let mut ident = key_to_const_ident(key);
        if !used_idents.insert(ident.clone()) {
            let mut suffix = 2usize;
            while !used_idents.insert(format!("{ident}_{suffix}")) {
                suffix += 1;
            }
            ident = format!("{ident}_{suffix}");
        }
        code.push_str(&format!("    pub const {ident}: MsgKey = MsgKey({key:?});\n"));
    }
    code.push_str("}\n");

    fs::write(&generated_path, code).expect("write generated_locales.rs");
}

fn read_json(path: &Path) -> Value {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("failed to parse JSON {}: {e}", path.display()))
}

fn locale_variant_name(code: &str) -> String {
    code.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            let first = chars
                .next()
                .map(|c| c.to_ascii_uppercase())
                .unwrap_or_default();
            let rest: String = chars.map(|c| c.to_ascii_lowercase()).collect();
            format!("{first}{rest}")
        })
        .collect()
}

fn key_to_const_ident(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 8);
    let mut prev_lower_or_digit = false;
    let mut prev_underscore = true;
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower_or_digit && !prev_underscore {
                out.push('_');
            }
            out.push(ch.to_ascii_uppercase());
            prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_lower_or_digit = false;
            prev_underscore = true;
        }
    }
    if out.ends_with('_') {
        out.pop();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn extract_icu_vars(pattern: &str) -> Result<BTreeSet<String>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut vars = BTreeSet::new();
    collect_icu_vars(&chars, 0, chars.len(), &mut vars)?;
    Ok(vars)
}

fn collect_icu_vars(
    chars: &[char],
    start: usize,
    end: usize,
    vars: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut i = start;
    while i < end {
        match chars[i] {
            '{' => {
                let close = find_matching_brace(chars, i, end)?;
                let inner: String = chars[i + 1..close].iter().collect();
                let mut parts = inner.splitn(3, ',');
                let name = parts.next().unwrap_or_default().trim();
                if name.is_empty() {
                    return Err(format!("empty placeholder at index {i}"));
                }
                vars.insert(name.to_owned());
                if let (Some(_kind), Some(options)) = (parts.next(), parts.next()) {
                    let opt_chars: Vec<char> = options.chars().collect();
                    let mut k = 0;
                    while k < opt_chars.len() {
                        if opt_chars[k] == '{' {
                            let opt_close = find_matching_brace(&opt_chars, k, opt_chars.len())?;
                            collect_icu_vars(&opt_chars, k + 1, opt_close, vars)?;
                            k = opt_close + 1;
                        } else {
                            k += 1;
                        }
                    }
                }
                i = close + 1;
            }
            '}' => {
                return Err(format!("unmatched `}}` at index {i}"));
            }
            _ => i += 1,
        }
    }
    Ok(())
}

fn find_matching_brace(chars: &[char], open: usize, end: usize) -> Result<usize, String> {
    let mut depth = 0usize;
    for (j, ch) in chars.iter().enumerate().take(end).skip(open) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(j);
                }
            }
            _ => {}
        }
    }
    Err(format!("unclosed `{{` at index {open}"))
}
