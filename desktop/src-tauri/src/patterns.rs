//! How phone notifications are handled, per app and kind, so Settings can suggest auto-dismiss rules.
//! Only counts and times are kept, never titles or text.
use crate::{config::DismissRule, kinds};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

/// Cleared within this long counts as cleared quickly.
const QUICK_MS: i64 = 120_000;
/// Enough seen to suggest anything.
const ENOUGH: u32 = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    pub app: String,
    pub seen: u32,
    /// Dismissed from this computer by hand.
    pub dismissed: u32,
    /// Gone from the phone without being used here: cleared on the phone, or withdrawn by the app.
    pub cleared: u32,
    /// Of those, gone within two minutes.
    pub quick: u32,
    /// Opened from this computer.
    pub opened: u32,
    pub replied: u32,
    /// Cleared by an auto-dismiss rule.
    pub auto: u32,
    /// Total time the cleared ones stayed, for an average.
    pub lived_ms: u64,
    pub last: i64,
    /// Arrivals by hour of the day, local time.
    pub hours: Vec<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Recent {
    time: i64,
    group: String,
    acted: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub groups: BTreeMap<String, Tally>,
    recent: HashMap<String, Recent>,
    #[serde(skip)]
    dirty: bool,
}

/// Key for an app and kind.
fn group(pkg: &str, kind: &str) -> String {
    format!("{pkg}|{kind}")
}
fn split(g: &str) -> (&str, &str) {
    g.rsplit_once('|').unwrap_or((g, "other"))
}

impl Book {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join("patterns.json")
    }
    pub fn load(dir: &Path) -> Self {
        std::fs::read(Self::file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&mut self, dir: &Path) {
        if self.dirty && tetherlink_core::identity::write_private(&Self::file(dir), &serde_json::to_vec(self).unwrap_or_default()).is_ok() {
            self.dirty = false;
        }
    }
    pub fn clear(&mut self) {
        *self = Self { dirty: true, ..Default::default() };
    }
    fn tally(&mut self, g: &str) -> &mut Tally {
        self.dirty = true;
        self.groups.entry(g.to_string()).or_default()
    }

    /// A notification arrived. The phone repeats them on every connect, so a key and time already seen is skipped.
    pub fn posted(&mut self, n: &Value, hour: usize) {
        let (Some(key), time) = (n["key"].as_str(), n["time"].as_i64().unwrap_or(0)) else { return };
        if self.recent.get(key).is_some_and(|r| r.time == time) {
            return;
        }
        let g = group(n["pkg"].as_str().unwrap_or(""), kinds::kind(n));
        let t = self.tally(&g);
        t.app = n["app"].as_str().unwrap_or("").chars().take(100).collect();
        t.seen += 1;
        t.last = t.last.max(time);
        t.hours.resize(24, 0);
        t.hours[hour.min(23)] += 1;
        self.recent.insert(key.to_string(), Recent { time, group: g, acted: false });
        if self.recent.len() > 2000 {
            let mut times: Vec<i64> = self.recent.values().map(|r| r.time).collect();
            times.sort_unstable();
            let cut = times[times.len() - 1500];
            self.recent.retain(|_, r| r.time >= cut);
        }
    }

    /// Something was done to it from this computer: dismiss, open, reply or auto.
    pub fn acted(&mut self, key: &str, how: &str) -> Option<String> {
        let r = self.recent.get_mut(key)?;
        let first = !r.acted;
        r.acted = true;
        let g = r.group.clone();
        let t = self.tally(&g);
        match how {
            "dismiss" if first => t.dismissed += 1,
            "auto" if first => t.auto += 1,
            "open" => t.opened += 1,
            "reply" => t.replied += 1,
            _ => {}
        }
        Some(g)
    }

    /// It left the phone. Only counts when nothing here touched it.
    pub fn removed(&mut self, key: &str, now: i64) {
        let Some(r) = self.recent.get(key).cloned() else { return };
        if r.acted {
            return;
        }
        if let Some(r) = self.recent.get_mut(key) { r.acted = true; }
        let lived = (now - r.time).max(0);
        let t = self.tally(&r.group);
        t.cleared += 1;
        t.lived_ms += lived as u64;
        if lived < QUICK_MS {
            t.quick += 1;
        }
    }

    /// Rows for Settings, busiest first, each with the rule in force and a suggestion.
    pub fn rows(&self, rules: &[DismissRule]) -> Vec<Value> {
        let mut v: Vec<_> = self.groups.iter().collect();
        v.sort_by(|a, b| b.1.seen.cmp(&a.1.seen).then(a.0.cmp(b.0)));
        v.into_iter().map(|(g, t)| row(g, t, rules)).collect()
    }
    pub fn row_for(&self, g: &str, rules: &[DismissRule]) -> Option<Value> {
        self.groups.get(g).map(|t| row(g, t, rules))
    }
}

fn row(g: &str, t: &Tally, rules: &[DismissRule]) -> Value {
    let (pkg, kind) = split(g);
    let busiest = t.hours.iter().enumerate().max_by_key(|h| h.1).filter(|h| *h.1 > 0).map(|h| h.0);
    json!({"pkg": pkg, "kind": kind, "kindLabel": kinds::label(kind), "app": t.app, "seen": t.seen, "dismissed": t.dismissed, "cleared": t.cleared,
           "quick": t.quick, "opened": t.opened, "replied": t.replied, "auto": t.auto, "last": t.last,
           "avgMinutes": if t.cleared > 0 { (t.lived_ms / t.cleared as u64 / 60_000) as i64 } else { -1 }, "busiestHour": busiest,
           "rule": kinds::rule_for(rules, pkg, kind).map(|r| json!({"after": r.after, "kind": r.kind, "pkg": r.pkg})),
           "suggest": suggest(kind, t)})
}

/// An auto-dismiss time this history points to, with the reason in plain words. None when it is not clear.
pub fn suggest(kind: &str, t: &Tally) -> Option<Value> {
    // Calls and messages matter too much to guess about.
    if matches!(kind, "calls" | "messages") {
        return None;
    }
    let used = t.opened + t.replied;
    if kind == "codes" && t.seen >= 3 && used == 0 {
        return Some(json!({"after": 15, "reason": format!("{} codes so far. A code is only useful for a few minutes.", t.seen)}));
    }
    // Ones still on the phone count against a suggestion: they were left alone.
    if t.seen < ENOUGH || used * 10 > t.seen {
        return None;
    }
    let gone = t.dismissed + t.cleared;
    if gone * 10 < t.seen * 8 {
        return None;
    }
    let fast = t.dismissed + t.quick;
    let avg = if t.cleared > 0 { t.lived_ms / t.cleared as u64 / 60_000 } else { 0 };
    let none = if used == 0 { "opened none" } else { "rarely opened any" };
    if fast * 10 >= t.seen * 8 {
        return Some(json!({"after": 0, "reason": format!("You cleared {gone} of {} and {none}, usually within two minutes.", t.seen)}));
    }
    let (after, when) = if avg < 60 { (60, "within an hour") } else if avg < 240 { (240, "within a few hours") } else { (1440, "within a day") };
    Some(json!({"after": after, "reason": format!("You cleared {gone} of {} and {none}, usually {when}.", t.seen)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn promo(key: &str, time: i64) -> Value {
        json!({"key": key, "pkg": "com.shop", "app": "Shop", "category": "promo", "title": "Sale", "text": "x", "time": time})
    }

    #[test]
    fn repeats_on_reconnect_are_not_counted_twice() {
        let mut b = Book::default();
        b.posted(&promo("a", 1), 9);
        b.posted(&promo("a", 1), 9);
        b.posted(&promo("a", 2), 21);
        let t = &b.groups["com.shop|promotions"];
        assert_eq!((t.seen, t.hours[9], t.hours[21], t.app.as_str()), (2, 1, 1, "Shop"));
    }

    #[test]
    fn what_was_done_is_counted_once() {
        let mut b = Book::default();
        b.posted(&promo("a", 0), 0);
        b.acted("a", "dismiss");
        b.acted("a", "dismiss");
        b.removed("a", 1_000);
        b.posted(&promo("b", 0), 0);
        b.removed("b", 30_000);
        b.posted(&promo("c", 0), 0);
        b.removed("c", 600_000);
        let t = &b.groups["com.shop|promotions"];
        assert_eq!((t.dismissed, t.cleared, t.quick, t.lived_ms), (1, 2, 1, 630_000));
    }

    #[test]
    fn suggestions_follow_the_history() {
        let t = |seen, dismissed, cleared, quick, opened, lived_ms| Tally { seen, dismissed, cleared, quick, opened, lived_ms, ..Default::default() };
        assert_eq!(suggest("promotions", &t(10, 6, 3, 3, 0, 0)).unwrap()["after"], 0);
        assert_eq!(suggest("promotions", &t(10, 0, 9, 1, 0, 9 * 30 * 60_000)).unwrap()["after"], 60);
        assert_eq!(suggest("promotions", &t(10, 0, 9, 0, 0, 9 * 600 * 60_000)).unwrap()["after"], 1440);
        // Opened often, left alone, too few, or too important.
        assert!(suggest("promotions", &t(10, 9, 0, 0, 3, 0)).is_none());
        assert!(suggest("promotions", &t(10, 3, 0, 0, 0, 0)).is_none());
        assert!(suggest("promotions", &t(3, 3, 0, 0, 0, 0)).is_none());
        assert!(suggest("messages", &t(50, 50, 0, 0, 0, 0)).is_none());
        assert_eq!(suggest("codes", &t(3, 0, 0, 0, 0, 0)).unwrap()["after"], 15);
    }

    #[test]
    fn saved_and_loaded() {
        let d = std::env::temp_dir().join(format!("tl-pat-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut b = Book::default();
        b.posted(&promo("a", 5), 3);
        b.save(&d);
        let again = Book::load(&d);
        assert_eq!(again.groups, b.groups);
        assert_eq!(again.rows(&[])[0]["kindLabel"], "Offers and promotions");
        std::fs::remove_dir_all(d).unwrap();
    }
}
