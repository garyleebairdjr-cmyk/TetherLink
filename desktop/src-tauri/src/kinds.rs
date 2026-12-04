//! Sorts phone notifications into kinds, and decides when auto-dismiss rules clear them.
//! Android gives a category and a channel only sometimes, so the app and the words help too.
use crate::config::DismissRule;
use serde_json::Value;
use std::collections::HashMap;

/// Key, name and a short note. Order is the order shown in Settings.
pub const KINDS: &[(&str, &str, &str)] = &[
    ("codes", "Sign-in codes", "One-time codes and verification texts."),
    ("messages", "Messages", "Texts and chat apps. Replying through Google Messages may stop working once its notification is gone."),
    ("calls", "Calls and voicemail", "Missed calls and voicemail."),
    ("email", "Email", ""),
    ("social", "Social", "Likes, follows, comments and posts."),
    ("deliveries", "Orders and deliveries", "Shipping, delivery and ride updates."),
    ("promotions", "Offers and promotions", "Sales, deals, coupons and suggestions."),
    ("calendar", "Calendar and reminders", "Events, reminders and alarms."),
    ("news", "News", ""),
    ("media", "Music and video", ""),
    ("system", "Phone and system", "Updates, battery, backups and other phone housekeeping."),
    ("other", "Everything else", ""),
];

pub fn label(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("Everything else", |k| k.1)
}

const SMS_APPS: &[&str] = &["com.google.android.apps.messaging", "com.samsung.android.messaging", "com.android.mms"];
const CHAT_APPS: &[&str] = &[
    "com.whatsapp", "com.whatsapp.w4b", "org.telegram.messenger", "org.thoughtcrime.securesms", "com.facebook.orca", "com.discord", "com.Slack",
    "com.microsoft.teams", "com.viber.voip", "jp.naver.line.android", "com.google.android.apps.dynamite", "com.skype.raider", "com.kakao.talk", "com.wire",
    "im.vector.app", "com.snapchat.android",
];
const DIALERS: &[&str] = &["com.google.android.dialer", "com.samsung.android.dialer", "com.android.dialer", "com.android.server.telecom", "com.android.phone", "com.google.android.apps.googlevoice"];
const MAIL_APPS: &[&str] = &["com.google.android.gm", "com.microsoft.office.outlook", "com.samsung.android.email.provider", "com.yahoo.mobile.client.android.mail", "ch.protonmail.android", "com.fsck.k9", "me.proton.android.mail"];
const SOCIAL_APPS: &[&str] = &[
    "com.facebook.katana", "com.instagram.android", "com.twitter.android", "com.zhiliaoapp.musically", "com.reddit.frontpage", "com.linkedin.android",
    "com.pinterest", "com.tumblr", "org.joinmastodon.android", "xyz.blueskyweb.app", "com.instagram.barcelona", "com.nextdoor",
];
const SHOP_APPS: &[&str] = &[
    "com.amazon.mShop.android.shopping", "com.ups.mobile.android", "com.fedex.ida.android", "gov.usps.mobile", "com.dhl.exp.dhlmobile", "com.dd.doordash",
    "com.ubercab", "com.ubercab.eats", "com.instacart.client", "me.lyft.android", "com.grubhub.android", "com.contextlogic.wish", "com.einnovation.temu",
];
const CALENDAR_APPS: &[&str] = &["com.google.android.calendar", "com.samsung.android.calendar", "com.google.android.deskclock", "com.sec.android.app.clockpackage", "com.google.android.apps.tasks", "com.google.android.keep"];
const NEWS_APPS: &[&str] = &["com.google.android.apps.magazines", "flipboard.app", "com.cnn.mobile.android.phone", "bbc.mobile.news.ww", "com.nytimes.android", "com.apple.android.news", "com.foxnews.android", "com.microsoft.amp.apps.bingnews"];
const MEDIA_APPS: &[&str] = &["com.spotify.music", "com.google.android.apps.youtube.music", "com.google.android.youtube", "com.netflix.mediaclient", "com.amazon.mp3", "com.pandora.android", "com.soundcloud.android", "au.com.shiftyjelly.pocketcasts", "com.google.android.apps.podcasts", "tv.twitch.android.app"];

fn has(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// A run of 4 to 8 digits that stands alone, like 482913 or G-482913, but not 1,250.00.
fn code_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let joined = |j: Option<&u8>| j.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'.' || *c == b',' || *c == b'/' || *c == b':');
            // A full stop or comma after the digits ends a sentence unless a digit follows ("482913." but not "1,250.00").
            let after = b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'/' || (matches!(c, b'.' | b',' | b':') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())));
            if (4..=8).contains(&(i - start)) && !joined(start.checked_sub(1).and_then(|j| b.get(j))) && !after {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// What kind of notification this is; one of [`KINDS`].
pub fn kind(n: &Value) -> &'static str {
    let s = |k: &str| n[k].as_str().unwrap_or("").to_lowercase();
    let (pkg_raw, cat, chan) = (n["pkg"].as_str().unwrap_or(""), s("category"), s("channel"));
    let text = format!("{} {}", s("title"), s("text"));
    let pkg = |list: &[&str]| list.contains(&pkg_raw);
    if has(&text, &["code", "otp", "passcode", "verif", "one-time", "one time", "2fa", "two-factor", "sign-in", "login", "log in", "pin "]) && code_number(&text) {
        return "codes";
    }
    if cat == "call" || cat == "missed_call" || pkg(DIALERS) || has(&chan, &["voicemail", "missed"]) {
        return "calls";
    }
    if cat == "msg" || pkg(SMS_APPS) || pkg(CHAT_APPS) {
        return "messages";
    }
    if cat == "email" || pkg(MAIL_APPS) {
        return "email";
    }
    if cat == "promo" || cat == "recommendation" {
        return "promotions";
    }
    if has(&text, &["out for delivery", "delivered", "has shipped", "shipped", "on its way", "on the way", "arriving", "tracking", "your order", "your package", "your driver", "picked up", "order is ready"])
        || has(&chan, &["order", "delivery", "shipment", "tracking", "trip", "ride"])
    {
        return "deliveries";
    }
    if has(&chan, &["promo", "marketing", "offer", "deal", "recommend", "suggest", "campaign"])
        || has(&text, &["% off", "sale ends", "flash sale", "limited time", "coupon", "promo code", "deal of the day", "free shipping", "don't miss", "last chance"])
    {
        return "promotions";
    }
    if cat == "social" || pkg(SOCIAL_APPS) {
        return "social";
    }
    if pkg(SHOP_APPS) {
        return "promotions";
    }
    if matches!(cat.as_str(), "event" | "reminder" | "alarm" | "stopwatch") || pkg(CALENDAR_APPS) || has(&chan, &["reminder", "calendar", "event"]) {
        return "calendar";
    }
    if pkg(NEWS_APPS) || has(&chan, &["news", "breaking", "headline"]) {
        return "news";
    }
    if cat == "transport" || pkg(MEDIA_APPS) {
        return "media";
    }
    if matches!(cat.as_str(), "sys" | "status" | "service" | "progress" | "err" | "location_sharing" | "workout")
        || pkg_raw == "android"
        || pkg_raw.starts_with("com.android.")
        || pkg_raw.starts_with("com.google.android.gms")
        || pkg_raw.starts_with("com.samsung.android.lool")
        || pkg_raw == "com.android.vending"
    {
        return "system";
    }
    "other"
}

/// The rule for this app and kind: app and kind, then app, then kind.
pub fn rule_for<'a>(rules: &'a [DismissRule], pkg: &str, kind: &str) -> Option<&'a DismissRule> {
    rules.iter().find(|r| r.pkg == pkg && r.kind == kind)
        .or_else(|| rules.iter().find(|r| r.pkg == pkg && r.kind.is_empty()))
        .or_else(|| rules.iter().find(|r| r.pkg.is_empty() && r.kind == kind))
}

/// When this notification should be dismissed, in ms; None keeps it.
pub fn due(rules: &[DismissRule], n: &Value) -> Option<i64> {
    let r = rule_for(rules, n["pkg"].as_str().unwrap_or(""), kind(n))?;
    (r.after >= 0).then(|| n["time"].as_i64().unwrap_or(0) + r.after as i64 * 60_000)
}

/// Asked to dismiss, by key and post time; a notification the phone will not clear is asked again only after a while.
#[derive(Default)]
pub struct Sweeper {
    asked: HashMap<String, (i64, i64)>,
}
impl Sweeper {
    /// Keys to dismiss now.
    pub fn sweep(&mut self, notifs: &[Value], rules: &[DismissRule], now: i64) -> Vec<String> {
        self.asked.retain(|k, _| notifs.iter().any(|n| n["key"] == k.as_str()));
        if rules.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for n in notifs {
            let (Some(key), time) = (n["key"].as_str(), n["time"].as_i64().unwrap_or(0)) else { continue };
            if !due(rules, n).is_some_and(|d| d <= now) {
                continue;
            }
            if self.asked.get(key).is_some_and(|&(t, at)| t == time && now - at < 600_000) {
                continue;
            }
            self.asked.insert(key.to_string(), (time, now));
            out.push(key.to_string());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn n(pkg: &str, cat: &str, chan: &str, title: &str, text: &str) -> Value {
        json!({"key": format!("{pkg}|{title}"), "pkg": pkg, "category": cat, "channel": chan, "title": title, "text": text, "time": 1_000})
    }
    fn rule(kind: &str, pkg: &str, after: i32) -> DismissRule {
        DismissRule { kind: kind.into(), pkg: pkg.into(), app: String::new(), after }
    }

    #[test]
    fn kinds_from_category_app_channel_and_words() {
        assert_eq!(kind(&n("com.google.android.apps.messaging", "msg", "", "Bank", "Your verification code is 482913")), "codes");
        assert_eq!(kind(&n("com.google.android.apps.messaging", "msg", "", "Ana", "Dinner at 7?")), "messages");
        assert_eq!(kind(&n("com.whatsapp", "", "", "Ana", "hi")), "messages");
        assert_eq!(kind(&n("com.google.android.dialer", "", "", "Missed call", "Ana")), "calls");
        assert_eq!(kind(&n("com.google.android.gm", "email", "", "Boss", "Re: plan")), "email");
        assert_eq!(kind(&n("com.amazon.mShop.android.shopping", "", "", "Delivered", "Your package was delivered")), "deliveries");
        assert_eq!(kind(&n("com.amazon.mShop.android.shopping", "", "", "Deal", "Save 30% off today")), "promotions");
        assert_eq!(kind(&n("com.some.shop", "", "marketing_push", "Hey", "New arrivals")), "promotions");
        assert_eq!(kind(&n("com.instagram.android", "social", "", "ana liked your photo", "")), "social");
        assert_eq!(kind(&n("com.google.android.calendar", "event", "", "Standup", "in 10 minutes")), "calendar");
        assert_eq!(kind(&n("com.spotify.music", "transport", "", "Song", "Artist")), "media");
        assert_eq!(kind(&n("com.android.vending", "", "", "Apps updated", "3 apps")), "system");
        assert_eq!(kind(&n("com.example.app", "", "", "Hello", "World")), "other");
    }

    #[test]
    fn numbers_that_are_not_codes() {
        assert!(!code_number("total 1,250.00 at 10:30"));
        assert!(!code_number("call 5551234567"));
        assert!(code_number("g-482913 is your code"));
        assert!(code_number("your code is 482913."));
        assert_eq!(kind(&n("com.example.bank", "", "", "Sign-in code", "Your code is 482913. Don't share it.")), "codes");
        assert_eq!(kind(&n("com.bank", "", "", "Login", "New login from Chrome")), "other");
    }

    #[test]
    fn most_specific_rule_wins_and_keep_is_an_exception() {
        let rules = [rule("promotions", "", 0), rule("", "com.shop", -1), rule("promotions", "com.other", 60)];
        let promo = |pkg: &str| n(pkg, "promo", "", "Sale", "Big sale");
        assert_eq!(due(&rules, &promo("com.any")), Some(1_000));
        assert_eq!(due(&rules, &promo("com.shop")), None);
        assert_eq!(due(&rules, &promo("com.other")), Some(1_000 + 3_600_000));
        assert_eq!(due(&rules, &n("com.any", "", "", "Hi", "there")), None);
    }

    #[test]
    fn sweeps_when_due_and_does_not_nag() {
        let rules = [rule("promotions", "", 5)];
        let list = [n("com.shop", "promo", "", "Sale", "Big sale")];
        let mut s = Sweeper::default();
        assert!(s.sweep(&list, &rules, 1_000).is_empty());
        assert_eq!(s.sweep(&list, &rules, 1_000 + 300_000).len(), 1);
        assert!(s.sweep(&list, &rules, 1_000 + 310_000).is_empty());
        assert_eq!(s.sweep(&list, &rules, 1_000 + 920_000).len(), 1);
        // A key that comes back with a new time is a new notification.
        let mut again = list[0].clone();
        again["time"] = json!(2_000_000);
        assert_eq!(s.sweep(&[again], &rules, 2_000_000 + 300_000).len(), 1);
    }
}
