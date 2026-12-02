//! Settings backups: a JSON file, optionally sealed with a password, or a CSV for spreadsheets.
//! Import reads any of these from any version, and also a bare config.json. Unknown fields are
//! ignored and missing ones keep their current value, so old and new versions can trade files.
use crate::{config::{Config, DismissRule}, kinds, patterns};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
use serde_json::{json, Map, Value};
use std::{num::NonZeroU32, path::Path};

pub const FORMAT: &str = "tether-link-settings";
/// Bump only when an older version could no longer read the file correctly.
pub const VERSION: u64 = 1;
pub const ITERATIONS: u32 = 600_000;
const AAD: &[u8] = b"tether-link-settings";
/// Choices that belong to one computer's hardware, so a backup does not carry them to another.
const LOCAL: &[&str] = &["call_mic", "call_speaker", "call_mic_volume"];
const KEEP: usize = 10;

/// The backup as plain JSON. `patterns` is included when given.
pub fn document(cfg: &Config, patterns: Option<&patterns::Book>, app_version: &str, now: i64) -> Value {
    json!({"format": FORMAT, "version": VERSION, "app": app_version, "created": now, "config": cfg,
           "patterns": patterns.map(|p| json!({"groups": p.groups}))})
}

fn derive(password: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut k = [0u8; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(iterations).unwrap_or(NonZeroU32::MIN), salt, password.as_bytes(), &mut k);
    k
}
fn cipher(k: &[u8; 32]) -> Result<aead::LessSafeKey, String> {
    Ok(aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, k).map_err(|_| "encryption is not available")?))
}

/// Seals a backup with a password. The header stays readable so any version can tell what it is.
pub fn seal(doc: &Value, password: &str, iterations: u32) -> Result<Value, String> {
    if password.chars().count() < 8 {
        return Err("Use a password of at least 8 characters".into());
    }
    let rng = SystemRandom::new();
    let (mut salt, mut nonce) = ([0u8; 16], [0u8; 12]);
    rng.fill(&mut salt).and_then(|_| rng.fill(&mut nonce)).map_err(|_| "no random numbers available")?;
    let mut data = serde_json::to_vec(doc).map_err(|e| e.to_string())?;
    cipher(&derive(password, &salt, iterations))?
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(AAD), &mut data)
        .map_err(|_| "could not encrypt")?;
    Ok(json!({"format": FORMAT, "version": VERSION, "app": doc["app"], "created": doc["created"],
              "encrypted": {"cipher": "AES-256-GCM", "kdf": "PBKDF2-SHA256", "iterations": iterations,
                            "salt": STANDARD.encode(salt), "nonce": STANDARD.encode(nonce), "data": STANDARD.encode(data)}}))
}

fn unseal(e: &Value, password: &str) -> Result<Value, String> {
    if e["cipher"] != "AES-256-GCM" || e["kdf"] != "PBKDF2-SHA256" {
        return Err("This backup was encrypted by a newer version of Tether Link. Update to open it.".into());
    }
    if password.is_empty() {
        return Err("password".into());
    }
    let iterations = e["iterations"].as_u64().filter(|n| (1..=20_000_000).contains(n)).ok_or("This backup is damaged")? as u32;
    let b = |k: &str| e[k].as_str().and_then(|s| STANDARD.decode(s).ok()).ok_or("This backup is damaged");
    let (salt, nonce, mut data) = (b("salt")?, b("nonce")?, b("data")?);
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| "This backup is damaged")?;
    let plain = cipher(&derive(password, &salt, iterations))?
        .open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(AAD), &mut data)
        .map_err(|_| "Wrong password, or the file is damaged")?;
    serde_json::from_slice(plain).map_err(|_| "This backup is damaged".into())
}

// ---- CSV ----

fn cell(s: &str) -> String {
    // A spreadsheet would run a leading = + - @ as a formula.
    let s = if s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) || s.starts_with('\'') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}
fn line(cells: &[String]) -> String {
    cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",") + "\r\n"
}

/// Splits CSV text into rows, honouring quotes.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cur, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match (quoted, c) {
            (true, '"') if it.peek() == Some(&'"') => { it.next(); cur.push('"'); }
            (true, '"') => quoted = false,
            (true, c) => cur.push(c),
            (false, '"') if cur.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut cur)),
            (false, '\r') => {}
            (false, '\n') => { row.push(std::mem::take(&mut cur)); rows.push(std::mem::take(&mut row)); }
            (false, c) => cur.push(c),
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

fn after_text(after: i32) -> String {
    match after { -1 => "keep".into(), 0 => "right away".into(), m => m.to_string() }
}
fn after_parse(s: &str) -> Option<i32> {
    match s.trim().to_lowercase().as_str() { "keep" | "never" => Some(-1), "right away" | "now" | "0" => Some(0), m => m.trim_end_matches(" min").parse().ok() }
}

const CSV_HEAD: [&str; 6] = ["type", "name", "value", "kind", "package", "app"];

/// Settings and auto-dismiss rules, one per row.
pub fn to_csv(cfg: &Config) -> String {
    let mut out = String::from("\u{feff}") + &line(&CSV_HEAD.map(String::from));
    if let Value::Object(m) = serde_json::to_value(cfg).unwrap_or_default() {
        for (k, v) in m {
            if k == "auto_dismiss" {
                continue;
            }
            let v = match v { Value::String(s) => s, v => v.to_string() };
            out += &line(&["setting".into(), k, v, String::new(), String::new(), String::new()]);
        }
    }
    for r in &cfg.auto_dismiss {
        let name = if r.kind.is_empty() { "every kind".to_string() } else { kinds::label(&r.kind).to_string() };
        out += &line(&["rule".into(), name, after_text(r.after), r.kind.clone(), r.pkg.clone(), r.app.clone()]);
    }
    out
}

/// Notification patterns for a spreadsheet. Export only.
pub fn patterns_csv(rows: &[Value]) -> String {
    let head = ["App", "Package", "Kind", "Seen", "Dismissed here", "Cleared on phone", "Cleared within 2 min", "Opened here", "Replied here", "Auto-dismissed", "Average minutes before cleared", "Busiest hour"];
    let mut out = String::from("\u{feff}") + &line(&head.map(String::from));
    for r in rows {
        let n = |k: &str| match &r[k] { Value::Number(n) if n.as_i64() != Some(-1) => n.to_string(), _ => String::new() };
        let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
        out += &line(&[s("app"), s("pkg"), s("kindLabel"), n("seen"), n("dismissed"), n("cleared"), n("quick"), n("opened"), n("replied"), n("auto"), n("avgMinutes"), n("busiestHour")]);
    }
    out
}

fn from_csv(text: &str) -> Result<Value, String> {
    let rows = parse_csv(text);
    let head: Vec<String> = rows.first().ok_or("The file is empty")?.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |name: &str| head.iter().position(|h| h == name);
    let (Some(ty), Some(name), Some(value)) = (col("type"), col("name"), col("value")) else {
        return Err("This CSV is not a Tether Link settings file".into());
    };
    let defaults = serde_json::to_value(Config::default()).unwrap_or_default();
    let get = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).map(|s| s.trim().trim_start_matches('\'').to_string()).unwrap_or_default();
    let (mut config, mut rules) = (Map::new(), vec![]);
    for r in &rows[1..] {
        let (t, k, v) = (get(r, Some(ty)), get(r, Some(name)), get(r, Some(value)));
        match t.to_lowercase().as_str() {
            "setting" => {
                // The current version decides each value's type; unknown names are passed on and ignored later.
                let typed = match &defaults[&k] {
                    Value::Bool(_) => v.parse::<bool>().map(Value::from).ok(),
                    Value::Number(_) => v.parse::<i64>().map(Value::from).ok(),
                    _ => Some(Value::from(v)),
                };
                if let Some(x) = typed {
                    config.insert(k, x);
                }
            }
            "rule" => rules.push(json!({"kind": get(r, col("kind")), "pkg": get(r, col("package")), "app": get(r, col("app")), "after": after_parse(&v)})),
            _ => {}
        }
    }
    config.insert("auto_dismiss".into(), Value::Array(rules));
    Ok(json!({"format": FORMAT, "version": VERSION, "config": config}))
}

// ---- import ----

/// What an import found, before it is applied.
pub struct Found {
    pub config: Config,
    pub patterns: Option<patterns::Book>,
    /// Settings that were in the file but could not be used here.
    pub skipped: Vec<String>,
    pub rules_skipped: usize,
    pub newer: bool,
}

/// Reads a backup of any version, a CSV, or a bare config.json, onto the current settings.
/// Err("password") means the file is encrypted and needs one.
pub fn read(text: &str, password: &str, current: &Config) -> Result<Found, String> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let mut doc: Value = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|_| "This file is not a Tether Link backup")?
    } else {
        from_csv(trimmed)?
    };
    if doc["format"] == FORMAT && doc["encrypted"].is_object() {
        doc = unseal(&doc["encrypted"], password)?;
    }
    let newer = doc["version"].as_u64().is_some_and(|v| v > VERSION);
    // A bare config.json from any version is the settings themselves.
    let (incoming, patterns) = if doc["format"] == FORMAT { (doc["config"].clone(), doc["patterns"].clone()) } else { (doc, Value::Null) };
    let Value::Object(incoming) = incoming else { return Err("This file is not a Tether Link backup".into()) };
    let defaults = serde_json::to_value(Config::default()).unwrap_or_default();
    if !incoming.keys().any(|k| defaults.get(k).is_some()) {
        return Err("This file has no Tether Link settings in it".into());
    }

    let mut cfg = serde_json::to_value(current).unwrap_or_default();
    let mut skipped = vec![];
    let mut rules_skipped = 0;
    for (k, v) in incoming {
        if LOCAL.contains(&k.as_str()) || defaults.get(&k).is_none() {
            continue;
        }
        if k == "auto_dismiss" {
            // Each rule on its own, so one this version does not know does not cost the others.
            let mut kept: Vec<DismissRule> = vec![];
            for r in v.as_array().cloned().unwrap_or_default() {
                let ok = serde_json::from_value::<DismissRule>(r).ok().filter(|r| {
                    let mut c = Config::default();
                    c.auto_dismiss = kept.iter().cloned().chain([r.clone()]).collect();
                    c.check().is_ok()
                });
                match ok { Some(r) => kept.push(r), None => rules_skipped += 1 }
            }
            cfg[&k] = serde_json::to_value(kept).unwrap_or_default();
            continue;
        }
        // Each setting on its own, so one bad value is skipped instead of failing the whole file.
        let mut next = cfg.clone();
        next[&k] = v;
        if serde_json::from_value::<Config>(next.clone()).is_ok_and(|c| c.check().is_ok()) {
            cfg = next;
        } else {
            skipped.push(k);
        }
    }
    let config = serde_json::from_value(cfg).map_err(|e| e.to_string())?;
    let patterns = serde_json::from_value::<patterns::Book>(patterns).ok().filter(|p| !p.groups.is_empty());
    Ok(Found { config, patterns, skipped, rules_skipped, newer })
}

// ---- automatic copies ----

/// Keeps one copy of the settings per day, the last ten days, next to the settings themselves.
pub fn snapshot(dir: &Path, cfg: &Config, app_version: &str, now: i64) {
    let folder = dir.join("backups");
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    let day = chrono::DateTime::from_timestamp_millis(now).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default();
    let doc = document(cfg, None, app_version, now);
    let _ = tetherlink_core::identity::write_private(&folder.join(format!("settings-{day}.json")), &serde_json::to_vec_pretty(&doc).unwrap_or_default());
    let mut all = list(dir);
    if all.len() > KEEP {
        all.drain(..KEEP).count();
        for (name, _) in all {
            let _ = std::fs::remove_file(folder.join(name));
        }
    }
}

/// Automatic copies, newest first: (file name, when written in ms).
pub fn list(dir: &Path) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = std::fs::read_dir(dir.join("backups")).into_iter().flatten().flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let ok = name.starts_with("settings-") && name.ends_with(".json");
            let ms = e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
            ok.then_some((name, ms))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// Reads one automatic copy. Only plain names from [`list`] are accepted.
pub fn load(dir: &Path, name: &str) -> Result<String, String> {
    if !list(dir).iter().any(|(n, _)| n == name) {
        return Err("That backup is gone".into());
    }
    std::fs::read_to_string(dir.join("backups").join(name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Config {
        let mut c = Config::default();
        c.theme = "dark".into();
        c.call_mic = "usb-mic".into();
        c.auto_dismiss = vec![
            DismissRule { kind: "promotions".into(), pkg: String::new(), app: String::new(), after: 0 },
            DismissRule { kind: String::new(), pkg: "com.shop".into(), app: "Shop, Inc".into(), after: -1 },
        ];
        c
    }

    #[test]
    fn plain_backup_round_trip_keeps_this_computers_devices() {
        let mut book = patterns::Book::default();
        book.posted(&json!({"key": "a", "pkg": "com.shop", "category": "promo", "time": 1}), 1);
        let text = document(&sample(), Some(&book), "0.5.7", 1).to_string();
        let mut here = Config::default();
        here.call_mic = "built-in".into();
        let f = read(&text, "", &here).unwrap();
        assert_eq!((f.config.theme.as_str(), f.config.call_mic.as_str(), f.config.auto_dismiss.len()), ("dark", "built-in", 2));
        assert_eq!(f.patterns.unwrap().groups.len(), 1);
        assert!(f.skipped.is_empty() && !f.newer);
    }

    #[test]
    fn encrypted_backup_needs_the_right_password() {
        let sealed = seal(&document(&sample(), None, "0.5.7", 1), "correct horse", 1000).unwrap().to_string();
        assert!(!sealed.contains("dark"));
        assert_eq!(read(&sealed, "", &Config::default()).err().as_deref(), Some("password"));
        assert!(read(&sealed, "wrong password", &Config::default()).is_err());
        assert_eq!(read(&sealed, "correct horse", &Config::default()).unwrap().config.theme, "dark");
        assert!(seal(&json!({}), "short", 1000).is_err());
    }

    #[test]
    fn csv_round_trip_and_spreadsheet_safety() {
        let csv = to_csv(&sample());
        assert!(csv.contains("rule,Offers and promotions,right away,promotions,,"));
        assert!(csv.contains("\"Shop, Inc\""));
        let f = read(&csv, "", &Config::default()).unwrap();
        assert_eq!((f.config.theme.as_str(), f.config.auto_dismiss.clone()), ("dark", sample().auto_dismiss));
        assert_eq!(cell("=HYPERLINK(1)"), "\"'=HYPERLINK(1)\"");
        assert_eq!(cell("-1"), "-1");
        assert_eq!(parse_csv("a,\"b \"\"c\"\"\",d\r\n\r\ne,f\n"), vec![vec!["a", "b \"c\"", "d"], vec!["e", "f"]]);
    }

    #[test]
    fn old_new_and_bare_files_are_read_as_far_as_possible() {
        // A bare config.json from an older version, without the newer settings.
        let f = read(r#"{"port": 50000, "theme": "light"}"#, "", &sample()).unwrap();
        assert_eq!((f.config.port, f.config.theme.as_str(), f.config.auto_dismiss.len()), (50000, "light", 2));
        // A newer version's backup: unknown settings and rules are left out, the rest is kept.
        let newer = json!({"format": FORMAT, "version": 9, "config": {"theme": "dark", "hologram": true, "echo_reduce": "max",
            "auto_dismiss": [{"kind": "news", "after": 5}, {"kind": "holograms", "after": 0}]}});
        let f = read(&newer.to_string(), "", &Config::default()).unwrap();
        assert!(f.newer);
        assert_eq!((f.config.theme.as_str(), f.config.echo_reduce.as_str(), f.config.auto_dismiss.len(), f.rules_skipped), ("dark", "normal", 1, 1));
        assert_eq!(f.skipped, vec!["echo_reduce"]);
        let sealed_by_future = json!({"format": FORMAT, "version": 2, "encrypted": {"cipher": "XChaCha", "kdf": "argon2id"}});
        assert!(read(&sealed_by_future.to_string(), "pw", &Config::default()).err().unwrap().contains("newer version"));
        assert!(read("{\"hello\": 1}", "", &Config::default()).is_err());
        assert!(read("name,phone\nAna,555\n", "", &Config::default()).is_err());
    }

    #[test]
    fn automatic_copies_keep_ten() {
        let d = std::env::temp_dir().join(format!("tl-bak-{}", std::process::id()));
        std::fs::create_dir_all(d.join("backups")).unwrap();
        for i in 0..12 {
            std::fs::write(d.join("backups").join(format!("settings-2026-01-{:02}.json", i + 1)), "{}").unwrap();
        }
        snapshot(&d, &sample(), "0.5.7", 1_800_000_000_000);
        let l = list(&d);
        assert_eq!(l.len(), 10);
        assert!(l[0].0.starts_with("settings-2027"));
        assert!(load(&d, "../config.json").is_err());
        assert!(read(&load(&d, &l[0].0).unwrap(), "", &Config::default()).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }
}
