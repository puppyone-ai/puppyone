//! Session-only projection of production catalogs, not another translation
//! authority or a replacement for the product's persisted locale service.
//!
//! Messages use the ICU subset that the product catalogs actually contain:
//! `{arg}`, `{arg, number}`, `{arg, plural, =N {…} one {…} other {…}}` with `#`
//! and `{arg, select, key {…} other {…}}`.
use serde_json::Value;
use std::sync::OnceLock;

fn data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data: Value = serde_json::from_str(include_str!("../../../assets/locales.json"))
            .expect("generated catalogs");
        // Copy ahead of the v0.4.4 pin, each projected from one qubits commit
        // with per-file SHA-256 hashes: CloudSignInDialog
        // (`tools/import-sign-in-explainer.py`), first run's moments
        // (`tools/import-onboarding-value.py`), Projects Home
        // (`tools/import-onboarding-home.py`), Cloud Computer Screen
        // (`tools/import-cloud-computer-screen.py`), Computer Mode
        // (`tools/import-computer-mode.py`) and the HTML visual editor's
        // block and link controls (`tools/import-html-visual-copy.py`).
        let ahead = [
            include_str!("../../../assets/sign-in-explainer.json"),
            include_str!("../../../assets/onboarding-value.json"),
            include_str!("../../../assets/onboarding-home.json"),
            include_str!("../../../assets/cloud-computer-screen.json"),
            include_str!("../../../assets/computer-mode.json"),
            include_str!("../../../assets/html-visual-copy.json"),
        ]
        .map(|source| serde_json::from_str::<Value>(source).expect("catalog ahead of the pin"));
        for (locale, messages) in ahead.iter().flat_map(|a| a["locales"].as_object().unwrap()) {
            data["catalogs"][locale]
                .as_object_mut()
                .unwrap()
                .extend(messages.as_object().unwrap().clone());
        }
        data
    })
}

include!(concat!(env!("OUT_DIR"), "/generated_locales.rs"));

/// Native-only messages for capabilities the product does not have; product
/// catalogs always take precedence. Every locale file under
/// `assets/native-locales/{locale}.json` is strictly validated at compile time
/// by `crates/po-platform/build.rs` (zero silent English fallback).
fn native() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut catalogs = serde_json::Map::with_capacity(LocaleId::COUNT);
        for (locale_id, raw) in NATIVE_CATALOG_SOURCES {
            let parsed: Value = serde_json::from_str(raw).expect("validated native catalog");
            catalogs.insert(locale_id.code().to_owned(), parsed);
        }
        serde_json::json!({ "catalogs": Value::Object(catalogs) })
    })
}

/// Process-wide active locale stored as a lock-free `LocaleId` index (`u8::MAX`
/// before first read). Production workers (`tokio::spawn`, `cx.background_spawn`,
/// `std::thread::spawn`) all read this directly so background errors never
/// silently revert to English.
static GLOBAL_LOCALE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

// Per-thread override active only in test builds (`#[cfg(test)]` or
// `feature = "test-support"`), keeping parallel unit tests isolated.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_LOCALE: std::cell::Cell<Option<LocaleId>> = const { std::cell::Cell::new(None) };
}

fn initial_locale_id() -> LocaleId {
    std::env::var("PUPPYONE_LOCALE")
        .ok()
        .and_then(|code| LocaleId::from_code(&code))
        .unwrap_or(LocaleId::En)
}

fn global_locale_id() -> LocaleId {
    let raw = GLOBAL_LOCALE.load(std::sync::atomic::Ordering::Relaxed);
    if raw != u8::MAX {
        return LocaleId::from_index(raw as usize);
    }
    let init = initial_locale_id();
    let _ = GLOBAL_LOCALE.compare_exchange(
        u8::MAX,
        init.index() as u8,
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
    );
    LocaleId::from_index(GLOBAL_LOCALE.load(std::sync::atomic::Ordering::Relaxed) as usize)
}

/// The active locale identifier (lock-free, allocation-free).
pub fn current_id() -> LocaleId {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(id) = TEST_LOCALE.with(|c| c.get()) {
        return id;
    }
    global_locale_id()
}

/// The shell publishes the persisted locale here; every view and worker thread
/// reads it through `t`/`tf`. Under test builds, overrides stay thread-local so
/// parallel unit tests never race each other.
pub fn set_current(code: &str) {
    let Some(id) = LocaleId::from_code(code) else {
        return;
    };
    #[cfg(any(test, feature = "test-support"))]
    {
        TEST_LOCALE.with(|c| c.set(Some(id)));
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        GLOBAL_LOCALE.store(id.index() as u8, std::sync::atomic::Ordering::Relaxed);
    }
}
/// `resolveSystemLocale`: first OS language with a production catalog, by
/// exact tag, script (`zh-Hans`), region-less language, else English.
pub fn resolve_system(languages: &[String]) -> &'static str {
    let choices: Vec<&'static str> = Locale::choices().map(|(id, _)| id).collect();
    resolve_among(&choices, languages)
}
fn resolve_among<'a>(choices: &[&'a str], languages: &[String]) -> &'a str {
    for tag in languages {
        let tag = tag.replace('_', "-");
        if let Some(found) = choices.iter().find(|c| c.eq_ignore_ascii_case(&tag)) {
            return found;
        }
        let lower = tag.to_lowercase();
        if lower.starts_with("zh") {
            let traditional = ["hant", "tw", "hk", "mo"].iter().any(|t| lower.contains(t));
            let target = if traditional { "zh-Hant" } else { "zh-Hans" };
            if let Some(found) = choices.iter().find(|c| **c == target) {
                return found;
            }
            continue;
        }
        if lower.starts_with("pt")
            && let Some(found) = choices.iter().find(|c| c.starts_with("pt"))
        {
            return found;
        }
        let language = lower.split('-').next().unwrap_or_default();
        if let Some(found) = choices.iter().find(|c| c.to_lowercase() == language) {
            return found;
        }
    }
    "en"
}
/// The manifest's `productionReady` locales: a locale whose release flag
/// is off is neither offered nor chosen for the system.
fn ready(manifest: &Value) -> impl Iterator<Item = (&str, &str)> {
    manifest["locales"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["productionReady"].as_bool() == Some(true))
        .map(|v| (v["locale"].as_str().unwrap(), v["label"].as_str().unwrap()))
}
/// Catalog id the OS language resolves to.
pub fn system_locale() -> &'static str {
    resolve_system(crate::platform::environment::system_languages())
}
/// Resolve a stored preference (`system` or a locale id) to a catalog id.
pub fn resolve_preference(preference: &str, languages: &[String]) -> &'static str {
    Locale::choices()
        .map(|(id, _)| id)
        .find(|id| *id == preference)
        .unwrap_or_else(|| resolve_system(languages))
}
/// `name` ready to sit inside a sentence of the current locale. Chinese and
/// Japanese sentences put no space around a CJK name but one around a Latin
/// one (`在Trash can上` reads as `在 Trash can 上`), so their templates write
/// `{computer}` with no spaces and this adds them where the name's edge is not
/// CJK. Other locales' templates carry their own spaces: `name` is unchanged.
pub fn cjk_spaced(name: &str) -> String {
    let code = current_code();
    if !(code.starts_with("zh") || code.starts_with("ja")) {
        return name.to_owned();
    }
    fn wide(c: char) -> bool {
        matches!(c,
            '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}')
    }
    let name = name.trim();
    let (Some(first), Some(last)) = (name.chars().next(), name.chars().last()) else {
        return String::new();
    };
    let mut out = String::with_capacity(name.len() + 2);
    if !wide(first) {
        out.push(' ');
    }
    out.push_str(name);
    if !wide(last) {
        out.push(' ');
    }
    out
}
/// The calling thread's locale code (workers inherit it from their spawner).
pub fn current_code() -> String {
    current_id().code().to_owned()
}
pub fn current() -> Locale {
    Locale {
        code: current_id().code().to_owned(),
    }
}
/// `std::thread::spawn` for workers whose errors reach the UI: the worker
/// inherits the spawning thread's locale, since `CURRENT` is per thread.
pub fn spawn<F>(work: F) -> std::thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    // Workers inherit the locale; a panic is recorded and contained so one
    // failing reader cannot take every window down.
    crate::platform::watchdog::spawn_contained("worker", work, |_| {})
}
/// The current locale's messages whose keys start with one of `prefixes`
/// (English where a translation is missing), for bundled product web views.
pub fn messages(prefixes: &[&str]) -> serde_json::Map<String, Value> {
    let locale = current();
    data()["catalogs"]["en"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| prefixes.iter().any(|p| key.starts_with(p)))
        .map(|(key, _)| (key.clone(), Value::String(locale.text(key).to_owned())))
        .collect()
}
/// `bidiIsolate(value)`: an interpolated value isolated from the message's
/// direction (U+2068 … U+2069).
pub fn bidi_isolate(value: &str) -> String {
    if value.starts_with('\u{2068}') && value.ends_with('\u{2069}') {
        return value.to_string();
    }
    format!("\u{2068}{value}\u{2069}")
}

/// How `Intl.NumberFormat` writes numbers in each product language: decimal
/// mark, group separator, the fewest integer digits that are grouped, and
/// where a currency symbol stands. `fixtures/ui/number-format-oracle.json`
/// (`tools/reference-number-format.mjs`, from Intl itself) pins them.
struct NumberStyle {
    decimal: char,
    group: char,
    min_grouped: usize,
    currency: CurrencyPosition,
}
enum CurrencyPosition {
    /// `$20`
    Before,
    /// `$ 20` (no-break space)
    BeforeSpaced,
    /// `20 $` (no-break space)
    After,
}
fn number_style(code: &str) -> NumberStyle {
    let (decimal, group, min_grouped, currency) = match code {
        // Spanish groups only five digits and more.
        "es" => (',', '.', 5, CurrencyPosition::After),
        "pt-BR" => (',', '.', 4, CurrencyPosition::BeforeSpaced),
        // A narrow no-break space.
        "fr" => (',', '\u{202f}', 4, CurrencyPosition::After),
        "de" => (',', '.', 4, CurrencyPosition::After),
        _ => ('.', ',', 4, CurrencyPosition::Before),
    };
    NumberStyle {
        decimal,
        group,
        min_grouped,
        currency,
    }
}
/// `value` at most `max` and at least `min` fraction digits, rounded half
/// away from zero on its shortest decimal form, as Intl's `halfExpand` does.
fn decimal_digits(value: f64, min: usize, max: usize) -> (bool, String, String) {
    let text = format!("{}", value.abs());
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(max)).collect();
    let mut int_len = int.len();
    if frac.as_bytes().get(max).is_some_and(|d| *d >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                int_len += 1;
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let int = String::from_utf8(digits[..int_len].to_vec()).unwrap_or_default();
    let mut frac = String::from_utf8(digits[int_len..].to_vec()).unwrap_or_default();
    while frac.len() > min && frac.ends_with('0') {
        frac.pop();
    }
    while frac.len() < min {
        frac.push('0');
    }
    (value.is_sign_negative(), int, frac)
}
fn grouped(int: &str, style: &NumberStyle) -> String {
    if int.len() < style.min_grouped {
        return int.to_owned();
    }
    let mut out = String::new();
    for (index, digit) in int.chars().enumerate() {
        if index > 0 && (int.len() - index).is_multiple_of(3) {
            out.push(style.group);
        }
        out.push(digit);
    }
    out
}
fn number_in(code: &str, value: f64, min: usize, max: usize) -> (bool, String) {
    let style = number_style(code);
    let (negative, int, frac) = decimal_digits(value, min, max);
    let mut text = grouped(&int, &style);
    if !frac.is_empty() {
        text.push(style.decimal);
        text.push_str(&frac);
    }
    (negative, text)
}
/// `formatNumber(value, {maximumFractionDigits})` in `code`.
pub fn format_decimal_in(code: &str, value: f64, max_fraction: usize) -> String {
    let (negative, text) = number_in(code, value, 0, max_fraction);
    if negative { format!("-{text}") } else { text }
}
/// `formatNumber(value, {style: "percent", maximumFractionDigits: 0})` in
/// `code`: Spanish, French and German set the sign apart with a no-break
/// space.
pub fn format_percent_in(code: &str, value: f64) -> String {
    let (negative, text) = number_in(code, value * 100., 0, 0);
    let sign = if matches!(code, "es" | "fr" | "de") {
        "\u{a0}%"
    } else {
        "%"
    };
    format!("{}{text}{sign}", if negative { "-" } else { "" })
}
/// `format_percent_in` in the current locale.
pub fn format_percent(value: f64) -> String {
    format_percent_in(current_id().code(), value)
}
/// `formatNumber(value)` (`Intl.NumberFormat`) for an integer in the current
/// locale.
pub fn format_number(value: i64) -> String {
    format_decimal_in(&current_code(), value as f64, 0)
}
/// `formatNumber(value, {maximumFractionDigits})` in the current locale.
pub fn format_decimal(value: f64, max_fraction: usize) -> String {
    format_decimal_in(&current_code(), value, max_fraction)
}
/// `formatNumber(amount, {style: "currency", currencyDisplay: "narrowSymbol",
/// maximumFractionDigits: fraction})` in `code`; the currency's minor digits
/// are shown when `fraction` is 2.
pub fn format_currency_in(code: &str, amount: f64, currency: &str, fraction: usize) -> String {
    let (negative, number) = number_in(code, amount, fraction, fraction);
    let symbol = match currency.to_ascii_uppercase().as_str() {
        "USD" => "$".to_owned(),
        "EUR" => "€".to_owned(),
        "GBP" => "£".to_owned(),
        other => other.to_owned(),
    };
    let sign = if negative { "-" } else { "" };
    match number_style(code).currency {
        CurrencyPosition::Before => format!("{sign}{symbol}{number}"),
        CurrencyPosition::BeforeSpaced => format!("{sign}{symbol}\u{a0}{number}"),
        CurrencyPosition::After => format!("{sign}{number}\u{a0}{symbol}"),
    }
}
/// `format_currency_in` in the current locale.
pub fn format_currency(amount: f64, currency: &str, fraction: usize) -> String {
    format_currency_in(&current_code(), amount, currency, fraction)
}

/// Parameter-free message in the current locale (lock-free, zero allocation).
pub fn t(key: &str) -> &'static str {
    text_in(current_id().code(), key)
}
/// Formatted message in the current locale.
pub fn tf(key: &str, args: &[(&str, Arg)]) -> String {
    let code = current_id().code();
    format_message(text_in(code, key), args, code)
}
/// Parameter-free lookup using a compile-time validated [`MsgKey`].
pub fn t_key(key: MsgKey) -> &'static str {
    t(key.as_str())
}
/// Formatted lookup using a compile-time validated [`MsgKey`].
pub fn tf_key(key: MsgKey, args: &[(&str, Arg)]) -> String {
    tf(key.as_str(), args)
}

#[derive(Clone, Debug)]
pub enum Arg {
    Text(String),
    Number(i64),
}
impl From<&str> for Arg {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<String> for Arg {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<usize> for Arg {
    fn from(value: usize) -> Self {
        Self::Number(value as i64)
    }
}
impl From<i64> for Arg {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}
impl From<u32> for Arg {
    fn from(value: u32) -> Self {
        Self::Number(value as i64)
    }
}

#[derive(Clone)]
pub struct Locale {
    pub code: String,
}
impl Default for Locale {
    fn default() -> Self {
        current()
    }
}
impl Locale {
    pub fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
        ready(data())
    }
    pub fn set(&mut self, code: &str) -> bool {
        if Self::choices().any(|(id, _)| id == code) && self.code != code {
            self.code = code.into();
            true
        } else {
            false
        }
    }
    pub fn text(&self, key: &str) -> &'static str {
        text_in(&self.code, key)
    }
    pub fn format(&self, key: &str, args: &[(&str, Arg)]) -> String {
        format_message(self.text(key), args, &self.code)
    }
}

fn text_in(code: &str, key: &str) -> &'static str {
    data()["catalogs"][code][key]
        .as_str()
        .or_else(|| data()["catalogs"]["en"][key].as_str())
        .or_else(|| native()["catalogs"][code][key].as_str())
        .or_else(|| native()["catalogs"]["en"][key].as_str())
        .unwrap_or_else(|| intern(key))
}

/// Missing keys are a projection defect; show the key rather than invent copy.
/// Interned once so repeated renders do not allocate.
fn intern(key: &str) -> &'static str {
    static KEYS: OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> =
        OnceLock::new();
    let mut keys = KEYS.get_or_init(Default::default).lock().unwrap();
    if let Some(found) = keys.get(key) {
        return found;
    }
    let leaked: &'static str = Box::leak(key.to_owned().into_boxed_str());
    keys.insert(leaked);
    leaked
}

fn plural_category(code: &str, n: i64) -> &'static str {
    match code {
        "ja" | "ko" | "zh-Hans" | "zh-Hant" => "other",
        "fr" | "pt-BR" => {
            if n == 0 || n == 1 {
                "one"
            } else {
                "other"
            }
        }
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

/// Render one ICU message. Unknown arguments render as their name so a
/// projection mismatch stays visible.
pub fn format_message(pattern: &str, args: &[(&str, Arg)], code: &str) -> String {
    render(pattern, args, code, None)
}
fn arg<'a>(args: &'a [(&str, Arg)], name: &str) -> Option<&'a Arg> {
    args.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
}
fn render(pattern: &str, args: &[(&str, Arg)], code: &str, hash: Option<i64>) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => {
                let end = matching(&chars, i);
                let body: String = chars[i + 1..end].iter().collect();
                out.push_str(&placeholder(&body, args, code));
                i = end + 1;
            }
            '#' if hash.is_some() => {
                out.push_str(&hash.unwrap().to_string());
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}
fn matching(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    for (j, c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    chars.len() - 1
}
fn placeholder(body: &str, args: &[(&str, Arg)], code: &str) -> String {
    let mut parts = body.splitn(3, ',');
    let name = parts.next().unwrap_or_default().trim();
    let kind = parts.next().map(str::trim);
    let value = arg(args, name);
    match (kind, value) {
        (None, Some(Arg::Text(text))) => text.clone(),
        (None | Some("number"), Some(Arg::Number(n))) => n.to_string(),
        (Some("plural"), Some(Arg::Number(n))) => {
            let options = parts.next().unwrap_or_default();
            let branches = branches(options);
            let exact = format!("={n}");
            let category = plural_category(code, *n);
            branches
                .iter()
                .find(|(k, _)| *k == exact)
                .or_else(|| branches.iter().find(|(k, _)| *k == category))
                .or_else(|| branches.iter().find(|(k, _)| *k == "other"))
                .map(|(_, v)| render(v, args, code, Some(*n)))
                .unwrap_or_default()
        }
        // `{gender, select, female {…} other {…}}`: the exact key, else other.
        (Some("select"), Some(value)) => {
            let key = match value {
                Arg::Text(text) => text.clone(),
                Arg::Number(n) => n.to_string(),
            };
            let branches = branches(parts.next().unwrap_or_default());
            branches
                .iter()
                .find(|(k, _)| *k == key)
                .or_else(|| branches.iter().find(|(k, _)| *k == "other"))
                .map(|(_, v)| render(v, args, code, None))
                .unwrap_or_default()
        }
        (_, Some(Arg::Text(text))) => text.clone(),
        _ => format!("{{{name}}}"),
    }
}
fn branches(options: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = options.chars().collect();
    let mut result = vec![];
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < chars.len() && chars[i] != '{' && !chars[i].is_whitespace() {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect();
        while i < chars.len() && chars[i] != '{' {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let end = matching(&chars, i);
        result.push((key, chars[i + 1..end].iter().collect()));
        i = end + 1;
    }
    result
}

/// A unit of [`relative_past`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    Minute,
    Hour,
    Day,
}
/// `Intl.RelativeTimeFormat(locale, { numeric: "always" }).format(-n, unit)`
/// in the current locale: "2 minutes ago", "2分钟前", "vor 2 Minuten".
pub fn relative_past(n: i64, unit: TimeUnit) -> String {
    relative_past_in(current_id().code(), n, unit)
}
fn relative_past_in(code: &str, n: i64, unit: TimeUnit) -> String {
    use TimeUnit::*;
    let one = plural_category(code, n) == "one";
    let pick = |singular: &'static str, plural: &'static str| if one { singular } else { plural };
    match code {
        "zh-Hans" => format!(
            "{n}{}前",
            match unit {
                Minute => "分钟",
                Hour => "小时",
                Day => "天",
            }
        ),
        "ja" => format!(
            "{n} {}前",
            match unit {
                Minute => "分",
                Hour => "時間",
                Day => "日",
            }
        ),
        "ko" => format!(
            "{n}{} 전",
            match unit {
                Minute => "분",
                Hour => "시간",
                Day => "일",
            }
        ),
        "de" => format!(
            "vor {n} {}",
            match unit {
                Minute => pick("Minute", "Minuten"),
                Hour => pick("Stunde", "Stunden"),
                Day => pick("Tag", "Tagen"),
            }
        ),
        "fr" => format!(
            "il y a {n} {}",
            match unit {
                Minute => pick("minute", "minutes"),
                Hour => pick("heure", "heures"),
                Day => pick("jour", "jours"),
            }
        ),
        "es" => format!(
            "hace {n} {}",
            match unit {
                Minute => pick("minuto", "minutos"),
                Hour => pick("hora", "horas"),
                Day => pick("día", "días"),
            }
        ),
        "pt-BR" => format!(
            "há {n} {}",
            match unit {
                Minute => pick("minuto", "minutos"),
                Hour => pick("hora", "horas"),
                Day => pick("dia", "dias"),
            }
        ),
        _ => format!(
            "{n} {} ago",
            match unit {
                Minute => pick("minute", "minutes"),
                Hour => pick("hour", "hours"),
                Day => pick("day", "days"),
            }
        ),
    }
}

/// Compact localized past relative time for narrow sidebar metadata lines
/// ("5m ago", "4h ago", "3d ago", "4小时前", "4時間前").
pub fn relative_past_short(n: i64, unit: TimeUnit) -> String {
    relative_past_short_in(current_id().code(), n, unit)
}
fn relative_past_short_in(code: &str, n: i64, unit: TimeUnit) -> String {
    use TimeUnit::*;
    match code {
        "zh-Hans" => format!(
            "{n}{}前",
            match unit {
                Minute => "分钟",
                Hour => "小时",
                Day => "天",
            }
        ),
        "ja" => format!(
            "{n}{}前",
            match unit {
                Minute => "分",
                Hour => "時間",
                Day => "日",
            }
        ),
        "ko" => format!(
            "{n}{} 전",
            match unit {
                Minute => "분",
                Hour => "시간",
                Day => "일",
            }
        ),
        "de" => format!(
            "vor {n} {}",
            match unit {
                Minute => "Min.",
                Hour => "Std.",
                Day => "T.",
            }
        ),
        "fr" => format!(
            "il y a {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "j",
            }
        ),
        "es" => format!(
            "hace {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "d",
            }
        ),
        "pt-BR" => format!(
            "há {n} {}",
            match unit {
                Minute => "min",
                Hour => "h",
                Day => "d",
            }
        ),
        _ => format!(
            "{n}{} ago",
            match unit {
                Minute => "m",
                Hour => "h",
                Day => "d",
            }
        ),
    }
}

/// `Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(0, "second")`.
pub fn relative_now() -> &'static str {
    match current_id().code() {
        "zh-Hans" => "现在",
        "ja" => "今",
        "ko" => "지금",
        "de" => "jetzt",
        "fr" => "maintenant",
        "es" => "ahora",
        "pt-BR" => "agora",
        _ => "now",
    }
}
/// `Intl.ListFormat(locale, { type: "conjunction" })` ("3 files and 2
/// searches", "A, B, and C", "A、B和C").
pub fn and_list(items: &[String]) -> String {
    and_list_in(current_id().code(), items)
}
fn and_list_in(code: &str, items: &[String]) -> String {
    // CLDR's standard list patterns: the separator between the items, the
    // one before the last of three or more, and the one between two.
    let (between, last, pair) = match code {
        "zh-Hans" => ("、", "和", "和"),
        "ja" => ("、", "、", "、"),
        "ko" => (", ", " 및 ", " 및 "),
        "de" => (", ", " und ", " und "),
        "fr" => (", ", " et ", " et "),
        "es" => (", ", " y ", " y "),
        "pt-BR" => (", ", " e ", " e "),
        _ => (", ", ", and ", " and "),
    };
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a}{pair}{b}"),
        [rest @ .., end] => format!("{}{last}{end}", rest.join(between)),
    }
}
/// `Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(n, "day")`
/// for today (0) and yesterday (-1).
pub fn relative_day(offset: i64) -> String {
    relative_day_in(current_id().code(), offset).to_owned()
}
fn relative_day_in(code: &str, offset: i64) -> &'static str {
    let (today, yesterday) = match code {
        "zh-Hans" => ("今天", "昨天"),
        "ja" => ("今日", "昨日"),
        "ko" => ("오늘", "어제"),
        "de" => ("heute", "gestern"),
        "fr" => ("aujourd’hui", "hier"),
        "es" => ("hoy", "ayer"),
        "pt-BR" => ("hoje", "ontem"),
        _ => ("today", "yesterday"),
    };
    if offset == 0 { today } else { yesterday }
}
/// `Intl.DateTimeFormat(locale, { month: "short", day: "numeric", year })`:
/// "Oct 23", "10月23日", "23. Okt."; the year only when given.
pub fn month_day(year: Option<i32>, month: u32, day: u32) -> String {
    month_day_in(current_id().code(), year, month, day)
}
fn month_day_in(code: &str, year: Option<i32>, month: u32, day: u32) -> String {
    let short = |names: [&'static str; 12]| names[(month.clamp(1, 12) - 1) as usize];
    match (code, year) {
        ("zh-Hans" | "ja", None) => format!("{month}月{day}日"),
        ("zh-Hans" | "ja", Some(y)) => format!("{y}年{month}月{day}日"),
        ("ko", None) => format!("{month}월 {day}일"),
        ("ko", Some(y)) => format!("{y}년 {month}월 {day}일"),
        ("de", _) => {
            let m = short([
                "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.",
                "Nov.", "Dez.",
            ]);
            year.map_or(format!("{day}. {m}"), |y| format!("{day}. {m} {y}"))
        }
        ("fr", _) => {
            let m = short([
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ]);
            year.map_or(format!("{day} {m}"), |y| format!("{day} {m} {y}"))
        }
        ("es", _) => {
            let m = short([
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
            ]);
            year.map_or(format!("{day} {m}"), |y| format!("{day} {m} {y}"))
        }
        ("pt-BR", _) => {
            let m = short([
                "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.",
                "nov.", "dez.",
            ]);
            year.map_or(format!("{day} de {m}"), |y| format!("{day} de {m} de {y}"))
        }
        _ => {
            let m = short([
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]);
            year.map_or(format!("{m} {day}"), |y| format!("{m} {day}, {y}"))
        }
    }
}

#[cfg(test)]
mod unit_tests {
    /// `fixtures/ui/number-format-oracle.json`: Intl itself, in every
    /// product language.
    #[test]
    fn numbers_and_money_read_as_intl_writes_them() {
        let oracle: serde_json::Value =
            serde_json::from_str(include_str!("../../../fixtures/ui/number-format-oracle.json")).unwrap();
        let mut wrong = Vec::new();
        for case in oracle["cases"].as_array().unwrap() {
            let locale = case["locale"].as_str().unwrap();
            let value = case["value"].as_f64().unwrap();
            let actual = if case["kind"] == "percent" {
                super::format_percent_in(locale, value)
            } else if case["kind"] == "currency" {
                super::format_currency_in(
                    locale,
                    value,
                    case["currency"].as_str().unwrap(),
                    case["fraction"].as_u64().unwrap() as usize,
                )
            } else {
                super::format_decimal_in(locale, value, case["max"].as_u64().unwrap() as usize)
            };
            if actual != case["expected"].as_str().unwrap() {
                wrong.push(format!("{case} -> {actual:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
    #[test]
    fn days_and_dates_follow_intl() {
        use super::{month_day_in, relative_day_in};
        assert_eq!(relative_day_in("en", -1), "yesterday");
        assert_eq!(relative_day_in("zh-Hans", 0), "今天");
        assert_eq!(month_day_in("en", None, 10, 23), "Oct 23");
        assert_eq!(month_day_in("en", Some(2025), 1, 5), "Jan 5, 2025");
        assert_eq!(month_day_in("zh-Hans", None, 10, 23), "10月23日");
        assert_eq!(month_day_in("de", None, 3, 2), "2. März");
        assert_eq!(
            month_day_in("pt-BR", Some(2024), 10, 23),
            "23 de out. de 2024"
        );
    }
    /// `formatList`: Intl's conjunction, however many there are.
    #[test]
    fn lists_join_as_intl_list_format_does() {
        let names = |n: usize| {
            ["A", "B", "C", "D"][..n]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(super::and_list_in("en", &names(0)), "");
        assert_eq!(super::and_list_in("en", &names(1)), "A");
        assert_eq!(super::and_list_in("en", &names(2)), "A and B");
        assert_eq!(super::and_list_in("en", &names(4)), "A, B, C, and D");
        assert_eq!(super::and_list_in("zh-Hans", &names(2)), "A和B");
        assert_eq!(super::and_list_in("zh-Hans", &names(3)), "A、B和C");
        assert_eq!(super::and_list_in("ja", &names(3)), "A、B、C");
        assert_eq!(super::and_list_in("ko", &names(3)), "A, B 및 C");
        assert_eq!(super::and_list_in("de", &names(3)), "A, B und C");
        assert_eq!(super::and_list_in("fr", &names(3)), "A, B et C");
        assert_eq!(super::and_list_in("es", &names(2)), "A y B");
        assert_eq!(super::and_list_in("pt-BR", &names(3)), "A, B e C");
    }
    #[test]
    fn relative_past_follows_intl_relative_time_format() {
        use super::{TimeUnit::*, relative_past_in, relative_past_short_in};
        assert_eq!(relative_past_in("en", 1, Day), "1 day ago");
        assert_eq!(relative_past_in("en", 2, Minute), "2 minutes ago");
        assert_eq!(relative_past_in("zh-Hans", 3, Hour), "3小时前");
        assert_eq!(relative_past_in("de", 1, Day), "vor 1 Tag");
        assert_eq!(relative_past_in("fr", 1, Minute), "il y a 1 minute");
        assert_eq!(relative_past_in("ja", 5, Day), "5 日前");
        assert_eq!(relative_past_short_in("en", 4, Hour), "4h ago");
        assert_eq!(relative_past_short_in("en", 12, Minute), "12m ago");
        assert_eq!(relative_past_short_in("en", 3, Day), "3d ago");
        assert_eq!(relative_past_short_in("zh-Hans", 4, Hour), "4小时前");
        assert_eq!(relative_past_short_in("ja", 5, Day), "5日前");
        assert_eq!(relative_past_short_in("ko", 2, Hour), "2시간 전");
    }
    use super::*;

    /// `settingsVisualArchitecture`: every product locale carries the core
    /// Settings, Typography, Privacy, Local Agents, Agent file activity,
    /// Language and Local Project copy, and none the retired sidebar entries.
    #[test]
    fn core_settings_copy_is_complete_in_every_product_locale() {
        let mut present: Vec<String> = [
            "sidebar.localProject",
            "sidebar.privacy",
            "sidebar.projectInfo",
            "sidebar.localAgents",
            "sidebar.agents",
            "sidebar.createNew",
            "sidebar.typography",
            "general.title",
            "general.detail",
            "localAgents.title",
            "localAgents.detail",
            "localAgents.activeChat.title",
            "localAgents.toggle",
            "localAgents.history.title",
            "localAgents.history.detail",
            "localAgents.history.toggle",
            "localAgentHooks.title",
            "localAgentHooks.manage",
            "localAgentHooks.choose",
            "localAgentHooks.status.installed",
            "appearance.agentFileActivity.title",
        ]
        .map(String::from)
        .into();
        let groups: [(&str, &[&str]); 5] = [
            (
                "typography",
                &[
                    "title",
                    "detail",
                    "textSize.title",
                    "textSize.ariaLabel",
                    "textSize.scale.small",
                    "textSize.scale.medium",
                    "textSize.scale.large",
                    "textSize.useScale",
                    "preview.ariaLabel",
                    "preview.leftSidebar",
                    "preview.editor",
                    "preview.rightSidebar",
                    "preview.chat",
                    "preview.message",
                ],
            ),
            (
                "privacy",
                &[
                    "title",
                    "detail",
                    "productAnalyze.title",
                    "productAnalyze.detail",
                    "productAnalyze.error",
                    "productAnalyze.learnMore",
                ],
            ),
            (
                "appearance.agentFileActivity.permission",
                &[
                    "title",
                    "detail",
                    "accessTitle",
                    "accessDetail",
                    "localOnly",
                    "enable",
                    "enabling",
                    "error",
                ],
            ),
            (
                "language",
                &["selectorLabel", "system", "changing", "changeFailed"],
            ),
            (
                "localProject",
                &[
                    "title",
                    "detail",
                    "name",
                    "path",
                    "mode",
                    "modeLocal",
                    "status",
                    "protected",
                    "recentWorkspace",
                    "unlink.title",
                    "unlink.action",
                    "unlink.progress",
                    "unlink.confirm",
                ],
            ),
        ];
        for (group, keys) in groups {
            present.extend(keys.iter().map(|key| format!("{group}.{key}")));
        }
        let retired = [
            "sidebar.language",
            "sidebar.editor",
            "sidebar.defaultApps",
            "sidebar.localAgentHooks",
        ];
        let catalogs = data()["catalogs"].as_object().unwrap();
        assert_eq!(catalogs.len(), 8);
        for (locale, catalog) in catalogs {
            for key in &present {
                assert!(
                    catalog[format!("settings.{key}")]
                        .as_str()
                        .is_some_and(|text| !text.is_empty()),
                    "{locale}: settings.{key}"
                );
            }
            for key in retired {
                assert!(
                    catalog[format!("settings.{key}")].is_null(),
                    "{locale}: settings.{key}"
                );
            }
        }
    }
    /// `DesktopLocaleService`: the system's first supported language is
    /// chosen (regional tags fall back to their language), the OS is
    /// followed only while the preference is System, an unsupported
    /// preference is not kept, and a locale whose release flag is off is
    /// neither offered nor resolved for the system.
    #[test]
    fn the_system_language_is_followed_only_while_the_preference_is_system() {
        let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve_system(&langs(&["fr-CA", "en-US"])), "fr");
        assert_eq!(
            resolve_preference("system", &langs(&["zh-TW", "es-MX"])),
            "es"
        );
        assert_eq!(resolve_preference("system", &langs(&["ja-JP"])), "ja");
        assert_eq!(resolve_preference("ko", &langs(&["fr-FR"])), "ko");
        assert_eq!(resolve_preference("it", &langs(&["de-DE"])), "de");
        let fr = Locale { code: "fr".into() };
        assert_eq!(fr.text("native.dock.newWindow"), "Nouvelle fenêtre");
        assert_eq!(fr.text("native.menu.file"), "Fichier");
        let mut manifest = data().clone();
        for entry in manifest["locales"].as_array_mut().unwrap() {
            if entry["locale"] == "es" {
                entry["productionReady"] = false.into();
            }
        }
        let choices: Vec<&str> = ready(&manifest).map(|(id, _)| id).collect();
        assert!(!choices.contains(&"es") && choices.contains(&"fr"));
        assert_eq!(resolve_among(&choices, &langs(&["es-MX", "en-US"])), "en");
    }
    #[test]
    fn languages_come_from_product_and_invalid_updates_keep_previous_state() {
        let mut locale = Locale { code: "en".into() };
        assert_eq!(Locale::choices().count(), 8);
        assert!(locale.set("zh-Hans"));
        assert_eq!(locale.text("settings.general.title"), "通用");
        assert!(!locale.set("unknown"));
        assert_eq!(locale.code, "zh-Hans");
        assert!(!locale.set("zh-Hans"));
    }
    #[test]
    fn icu_subset_matches_product_catalog_usage() {
        let en = Locale { code: "en".into() };
        assert_eq!(
            en.format("agent.header.newSession", &[("agent", "Codex".into())]),
            "New Codex session"
        );
        assert_eq!(
            en.format("workspace.node.deleteItems", &[("count", 1usize.into())]),
            "Delete item"
        );
        assert_eq!(
            en.format("workspace.node.deleteItems", &[("count", 3usize.into())]),
            "Delete 3 items"
        );
        assert_eq!(
            en.format("agent.reference.batchResult", &[("count", 0usize.into())]),
            "Added no references."
        );
        let zh = Locale {
            code: "zh-Hans".into(),
        };
        assert!(
            zh.format("workspace.node.deleteItems", &[("count", 1usize.into())])
                .contains('1')
        );
        assert_eq!(format_message("{x}", &[], "en"), "{x}");
        // `select`: the matching branch, else `other`; nested arguments render.
        let select = "{kind, select, folder {Folder {name}} file {File} other {Item}}";
        let kind =
            |k: &str| format_message(select, &[("kind", k.into()), ("name", "docs".into())], "en");
        assert_eq!(kind("folder"), "Folder docs");
        assert_eq!(kind("file"), "File");
        assert_eq!(kind("link"), "Item");
        let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve_system(&langs(&["zh-Hans-CN", "en"])), "zh-Hans");
        assert_eq!(resolve_system(&langs(&["pt-PT"])), "pt-BR");
        assert_eq!(resolve_system(&langs(&["de-AT"])), "de");
        assert_eq!(resolve_system(&langs(&["xx"])), "en");
        assert_eq!(resolve_preference("ja", &[]), "ja");
        // Every native-only message exists in every production locale.
        let en = native()["catalogs"]["en"].as_object().unwrap();
        for (code, _) in Locale::choices() {
            let catalog = native()["catalogs"][code].as_object().unwrap();
            for key in en.keys() {
                assert!(catalog.contains_key(key), "{code} lacks {key}");
            }
        }
    }
    #[test]
    fn workers_inherit_the_spawning_locale() {
        // Runs on its own thread so the per-thread locale does not leak.
        std::thread::spawn(|| {
            set_current("zh-Hans");
            let (tx, rx) = std::sync::mpsc::channel();
            spawn(move || {
                let _ = tx.send(t("native.workspace.nameExists"));
            })
            .join()
            .unwrap();
            assert_eq!(rx.recv().unwrap(), "已存在同名项目。");
            let plain = std::thread::spawn(|| t("native.workspace.nameExists"));
            assert_ne!(plain.join().unwrap(), "已存在同名项目。");
        })
        .join()
        .unwrap();
    }
    #[test]
    fn sign_in_explainer_messages_resolve_in_every_product_locale() {
        let keys = [
            "cloud.auth.explainer.dots",
            "cloud.auth.explainer.cloud.label",
            "cloud.auth.explainer.cloud.title",
            "cloud.auth.explainer.cloud.body",
            "cloud.auth.explainer.share.label",
            "cloud.auth.explainer.share.title",
            "cloud.auth.explainer.share.body",
            "cloud.auth.explainer.submit",
            "cloud.auth.explainer.later",
            "onboarding.value.folder",
            "onboarding.value.scene.dashboard",
            "onboarding.value.scene.changedBy",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    #[test]
    fn onboarding_home_messages_resolve_in_every_product_locale() {
        let keys = [
            "onboarding.agents.cloud",
            "onboarding.agents.connect",
            "onboarding.agents.connected",
            "onboarding.agents.lastActive",
            "onboarding.agents.start",
            "onboarding.agentStart.promptLabel",
            "onboarding.agentStart.promptPlaceholder",
            "onboarding.agentStart.note",
            "onboarding.agentStart.submit",
            "onboarding.sharing.thisMac",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    #[test]
    fn cloud_computer_screen_messages_resolve_in_every_product_locale() {
        let keys = [
            "cloud.sandbox.screen.label",
            "cloud.sandbox.screen.open",
            "cloud.sandbox.screen.preview-note",
            "cloud.sandbox.screen.not-installed",
            "cloud.sandbox.screen.install",
            "cloud.sandbox.screen.install-pending",
            "cloud.sandbox.screen.stream-off",
            "cloud.sandbox.screen.stream-on",
            "cloud.sandbox.screen.unavailable",
            "cloud.sandbox.screen.asleep",
            "cloud.sandbox.screen.wake",
            "cloud.sandbox.screen.connecting",
            "cloud.sandbox.screen.disconnected",
            "cloud.sandbox.screen.retry",
            "cloud.settings.tab.computer",
            "cloud.settings.computer.title",
            "cloud.settings.computer.detail",
            "cloud.settings.computer.desktop",
            "cloud.settings.computer.desktopHelp",
            "cloud.settings.computer.desktopPending",
            "cloud.settings.computer.stream",
            "cloud.settings.computer.streamHelp",
            "cloud.settings.computer.failed",
            "settings.experimental.cloudComputerScreen.title",
            "settings.experimental.cloudComputerScreen.detail",
            "settings.experimental.isolatedAgentSandboxes.title",
            "settings.experimental.isolatedAgentSandboxes.detail",
            "settings.experimental.hiddenHeader.title",
            "settings.experimental.hiddenHeader.detail",
            "cloud.settings.computer.isolatedAgents",
            "cloud.settings.computer.isolatedAgentsHelp",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }
    /// `cloudOpeningFailureClassification`: every message the opening table
    /// names, and the diagnostic copy, exists in every product locale.
    #[test]
    fn cloud_opening_failure_copy_exists_in_every_product_locale() {
        let keys = [
            "message.workspace-start-timeout",
            "message.workspace-preparing",
            "message.workspace-connection-unavailable",
            "message.workspace-open-failed",
            "message.workspace-changed",
            "message.workspace-disk-lost",
            "message.workspace-recovery-required",
            "message.workspace-plan-required",
            "message.workspace-access-denied",
            "message.project-unavailable",
            "message.workspace-not-configured",
            "opening.failedTitle",
            "opening.diagnosticCode",
            "opening.diagnosticRequest",
            "opening.copyDiagnostic",
            "opening.diagnosticCopied",
        ];
        let catalogs = data()["catalogs"].as_object().unwrap();
        assert_eq!(catalogs.len(), 8);
        for (locale, catalog) in catalogs {
            for key in keys {
                assert!(
                    catalog[format!("cloud.{key}")].is_string(),
                    "{locale}: cloud.{key}"
                );
            }
        }
    }
    #[test]
    fn computer_mode_messages_resolve_in_every_product_locale() {
        let keys = [
            "onboarding.computerMode.sectionTitle",
            "onboarding.computerMode.createAction",
            "onboarding.computerMode.thisMacTitle",
            "onboarding.computerMode.thisComputerTitle",
            "onboarding.computerMode.emptyOnDevice",
            "onboarding.computerMode.plainFolders.title",
            "onboarding.computerMode.plainFolders.hint",
            "onboarding.computerMode.status.running",
            "onboarding.computerMode.status.provisioning",
            "onboarding.computerMode.status.asleep",
            "onboarding.computerMode.dialog.title",
            "onboarding.computerMode.dialog.whereLabel",
            "onboarding.computerMode.dialog.cloudTitle",
            "onboarding.computerMode.dialog.cloudDetail",
            "onboarding.computerMode.dialog.cloudUnavailable",
            "onboarding.computerMode.dialog.onDeviceTitle",
            "onboarding.computerMode.dialog.onDeviceDetail",
            "onboarding.computerMode.dialog.runtimeReady",
            "onboarding.computerMode.dialog.runtimeManaged",
            "onboarding.computerMode.dialog.nameLabel",
            "onboarding.computerMode.dialog.defaultName",
            "onboarding.computerMode.dialog.submit",
            "onboarding.computerMode.dialog.submitting",
            "onboarding.computerMode.screen.asleepNote",
            "onboarding.computerMode.screen.wakeAction",
            "onboarding.computerMode.screen.sleepAction",
            "onboarding.computerMode.screen.provisioningNote",
            "onboarding.computerMode.screen.workspaceReadyNote",
            "onboarding.computerMode.screen.startDesktopAction",
            "settings.experimental.computerMode.title",
            "settings.experimental.computerMode.detail",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn space_livery_and_presence_messages_resolve_in_every_product_locale() {
        let keys = [
            "settings.space.livery.title",
            "settings.space.livery.description",
            "settings.space.livery.current",
            "settings.space.livery.currentHint",
            "settings.space.livery.reroll",
            "settings.space.livery.family.camo",
            "settings.space.livery.family.stars",
            "settings.space.livery.family.tartan",
            "settings.space.livery.family.topo",
            "settings.space.livery.family.crackle",
            "settings.space.livery.family.signal",
            "cloud.presence.onSpaceNow",
            "cloud.presence.onlineCount",
            "cloud.presence.you",
            "cloud.presence.working",
            "cloud.presence.online",
            "cloud.presence.viewing",
            "cloud.presence.awayCount",
            "cloud.presence.customizeLivery",
            "puppytwo.place.newCloudMachine",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn ade_files_browser_messages_resolve_in_every_product_locale() {
        let keys = [
            "ade.files.back",
            "ade.files.forward",
            "ade.files.view.icons",
            "ade.files.view.list",
            "ade.files.view.outline",
            "ade.files.search",
            "ade.files.searchPlaceholder",
            "ade.files.col.name",
            "ade.files.col.modified",
            "ade.files.col.size",
            "ade.files.today",
            "ade.files.yesterday",
            "ade.files.itemCount",
            "ade.files.loading",
            "ade.files.emptyFolder",
            "ade.files.noMatches",
            "ade.switch.connectingMachine",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
        assert_eq!(
            Locale {
                code: "zh-Hans".into()
            }
            .text("ade.files.back"),
            "返回"
        );
        assert_ne!(
            Locale {
                code: "pt-BR".into()
            }
            .text("ade.files.back"),
            "Back"
        );
    }

    #[test]
    fn left_sidebar_feature_messages_resolve_in_every_product_locale() {
        let keys = [
            "settings.experimental.groups.leftSidebar",
            "settings.experimental.leftSidebarCardMark.title",
            "settings.experimental.leftSidebarCardMark.detail",
            "settings.experimental.leftSidebarCardMark.badge",
            "settings.experimental.leftSidebarCardMark.minimap",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn ade_new_machine_messages_resolve_in_every_product_locale() {
        let keys = [
            "ade.newMachine.title",
            "ade.newMachine.alreadyYours",
            "ade.newMachine.for",
            "ade.newMachine.justMe",
            "ade.newMachine.justMeDetail",
            "ade.newMachine.teamDetail",
            "ade.newMachine.withScreen",
            "ade.newMachine.withScreenDetail",
            "ade.newMachine.note",
            "ade.newMachine.cancel",
            "ade.newMachine.turnOn",
            "ade.newMachine.turningOn",
            "ade.newMachine.creatingBadge",
            "ade.newMachine.justForYou",
            "ade.newMachine.forTeam",
            "ade.newMachine.withScreenSuffix",
            "ade.newMachine.step.getting",
            "ade.newMachine.step.workspace",
            "ade.newMachine.step.connecting",
            "ade.newMachine.detail.creatingRecord",
            "ade.newMachine.detail.configuringAccess",
            "ade.newMachine.detail.queueing",
            "ade.newMachine.detail.provisioningVm",
            "ade.newMachine.detail.startingServices",
            "ade.newMachine.detail.initializingWorkspace",
            "ade.newMachine.detail.verifyingConnection",
            "ade.newMachine.bootNote",
            "ade.newMachine.keepWorking",
            "ade.newMachine.retry",
            "ade.newMachine.noSpaceAvailable",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn computer_names_sit_in_chinese_sentences_without_stray_spaces() {
        // Runs on its own thread so the per-thread locale does not leak.
        std::thread::spawn(|| {
            set_current("zh-Hans");
            let say = |name: &str| {
                tf(
                    "cloud.agentCompute.status.preparing",
                    &[
                        ("computer", Arg::Text(cjk_spaced(name))),
                        ("agent", Arg::Text("Codex".into())),
                    ],
                )
            };
            assert_eq!(say("这台云电脑"), "正在这台云电脑上准备 Codex");
            assert_eq!(say("Trash can"), "正在 Trash can 上准备 Codex");
            assert_eq!(say("项目 v2"), "正在项目 v2 上准备 Codex");
            set_current("en");
            assert_eq!(cjk_spaced("Trash can"), "Trash can");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn cloud_agent_compute_messages_complete_and_zh_free_of_engineering_jargon() {
        let keys = [
            "cloud.agentCompute.error.signInCloudFirst",
            "cloud.agentCompute.error.startingOrReconnecting",
            "cloud.agentCompute.error.connectionInterrupted",
            "cloud.agentCompute.error.restarting",
            "cloud.agentCompute.error.runtimeUpdating",
            "cloud.agentCompute.error.commandFailed",
            "cloud.agentCompute.error.paused",
            "cloud.agentCompute.error.accessDenied",
            "cloud.agentCompute.error.temporarilyUnavailable",
            "cloud.agentCompute.error.requestFailed",
            "cloud.agentCompute.error.unexpectedResponse",
            "cloud.agentCompute.error.unknownOutcome",
            "cloud.agentCompute.error.billingDisabled",
            "cloud.agentCompute.error.projectLimitReached",
            "cloud.agentCompute.error.startFailed",
            "cloud.agentCompute.error.startTimedOut",
            "cloud.agentCompute.error.streamConnectFailed",
            "cloud.agentCompute.error.localRuntimeFailed",
            "cloud.agentCompute.error.authUrlMissing",
            "cloud.agentCompute.error.authModeUnsupported",
            "cloud.agentCompute.error.authTimedOut",
            "cloud.agentCompute.error.authPortBusy",
            "cloud.agentCompute.error.authCancelled",
            "cloud.agentCompute.error.authMalformedRedirect",
            "cloud.agentCompute.error.authRelayFailed",
            "cloud.agentCompute.error.browserOpenFailed",
            "cloud.agentCompute.error.deviceAuthFailed",
            "cloud.agentCompute.error.authStillLoggedOut",
            "cloud.agentCompute.error.logoutStillSignedIn",
            "cloud.agentCompute.thisComputer",
            "cloud.agentCompute.billing.hosted",
            "cloud.agentCompute.billing.byo",
            "cloud.agentCompute.signIn",
            "cloud.agentCompute.signInAgain",
            "cloud.agentCompute.signedIn",
            "cloud.agentCompute.signedInAs",
            "cloud.agentCompute.setup.firstUseTitle",
            "cloud.agentCompute.setup.firstUseBody",
            "cloud.agentCompute.setup.anotherComputerBody",
            "cloud.agentCompute.setup.signedOutTitle",
            "cloud.agentCompute.setup.signedOutBody",
            "cloud.agentCompute.status.preparing",
            "cloud.agentCompute.status.thenSignIn",
            "cloud.agentCompute.status.thenSend",
            "cloud.agentCompute.status.needsSignIn",
            "cloud.agentCompute.status.signedOut",
            "cloud.agentCompute.status.pasteCode",
            "cloud.agentCompute.status.authorize",
            "cloud.agentCompute.status.openingSignIn",
            "cloud.agentCompute.status.reopen",
            "cloud.agentCompute.status.checkingSignIn",
            "cloud.agentCompute.status.signingOut",
            "cloud.agentCompute.status.noModels",
            "cloud.agentCompute.status.failed",
            "cloud.agentCompute.status.notOffered",
        ];
        // The person never needs our machinery's words: no VM, step numbers,
        // or quota labels in Chinese copy.
        let forbidden_zh = ["VM", "exec", "stream", "HTTP", "Step", "quota"];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
                if code.starts_with("zh") {
                    for term in forbidden_zh {
                        assert!(
                            !value
                                .to_ascii_lowercase()
                                .contains(&term.to_ascii_lowercase()),
                            "Chinese copy for {key} ({code}) contains forbidden term {term}: {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn app_menu_messages_resolve_in_every_product_locale() {
        let keys = [
            "native.menu.about",
            "native.menu.quit",
            "native.menu.services",
            "native.menu.hideApp",
            "native.menu.hideOthers",
            "native.menu.showAll",
            "native.menu.closeWindow",
            "native.menu.edit",
            "native.menu.undo",
            "native.menu.redo",
            "native.menu.cut",
            "native.menu.copy",
            "native.menu.paste",
            "native.menu.pasteAndMatchStyle",
            "native.menu.selectAll",
            "native.menu.view",
            "native.menu.toggleFullScreen",
            "native.menu.window",
            "native.menu.zoom",
            "native.menu.help",
            "native.menu.file",
            "native.menu.settings",
            "native.menu.checkForUpdates",
            "native.menu.theme",
            "native.menu.theme.pack",
            "native.menu.theme.openFolder",
            "native.window.minimize",
            "native.window.maximize",
            "native.window.menu",
            "shell.feedback.label",
            "native.editor.externalDrop.title",
            "native.editor.externalDrop.message",
            "native.editor.externalDrop.cancel",
            "native.editor.externalDrop.openInFileWindow",
            "native.editor.externalDrop.copyToWorkspace",
            "native.markdown.htmlDeferredNotice",
            "native.markdown.htmlDeferredAction",
            "native.start.dropLocalComputer",
            "fileMode.html.chatTooltipComputer",
        ];
        for (code, _) in Locale::choices() {
            let locale = Locale { code: code.into() };
            for key in keys {
                let value = locale.text(key);
                assert_ne!(value, key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    #[test]
    fn typed_msg_keys_and_locale_id_round_trip() {
        for id in LocaleId::ALL {
            assert_eq!(LocaleId::from_code(id.code()), Some(id));
            assert_eq!(LocaleId::from_index(id.index()), id);
        }
        std::thread::spawn(|| {
            set_current("zh-Hans");
            assert_eq!(current_id(), LocaleId::ZhHans);
            assert_eq!(t_key(keys::NATIVE_MENU_VIEW), "视图");
            assert_eq!(
                tf_key(keys::NATIVE_MENU_QUIT, &[("app", "PuppyOne".into())]),
                "退出 PuppyOne"
            );
            assert_eq!(
                tf_key(
                    keys::NATIVE_EDITOR_UPDATED_FROM_DISK_UNDO,
                    &[("shortcut", "Ctrl+Z".into())]
                ),
                "已从磁盘更新 — 按 Ctrl+Z 可撤销"
            );
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    /// Every message the native code names literally exists somewhere: in a
    /// product catalog, the asset projection, or the native catalog. A key
    /// the product dropped shows as itself, so it fails here instead.
    #[test]
    fn every_literal_message_key_resolves() {
        let pattern = regex::Regex::new(
            r#"\b(?:t|tr|tf)\(\s*"([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)+)""#,
        )
        .unwrap();
        let known = |key: &str| {
            data()["catalogs"]["en"][key].is_string() || native()["catalogs"]["en"][key].is_string()
        };
        let mut missing = Vec::new();
        // Every crate's src/ (core/*/src and desktop/*/src).
        let sources_root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let mut dirs: Vec<_> = ["core", "desktop"]
            .iter()
            .flat_map(|layer| std::fs::read_dir(sources_root.join(layer)).unwrap().flatten())
            .map(|krate| krate.path().join("src"))
            .filter(|src| src.is_dir())
            .collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for found in pattern.captures_iter(&source) {
                        let key = &found[1];
                        if !known(key) {
                            missing.push(format!("{}: {key}", path.display()));
                        }
                    }
                }
            }
        }
        missing.sort();
        assert!(
            missing.is_empty(),
            "unknown message keys:\n{}",
            missing.join("\n")
        );
    }
}
