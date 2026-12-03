//! Local cache of what the phone has sent. Plain SQLite, readable only by the user.
use crate::{identity::Fingerprint, pairing::b64, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Part {
    pub id: i64,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Message {
    pub kind: String,
    pub id: i64,
    pub thread: i64,
    pub date: i64,
    pub out: bool,
    pub sender: String,
    pub body: String,
    pub rcs: bool,
    pub read: bool,
    pub status: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Thread {
    pub id: i64,
    pub title: String,
    pub addresses: Vec<String>,
    pub group: bool,
    pub snippet: String,
    pub date: i64,
    pub unread: i64,
    pub sms: bool,
    /// RCS chats stored without numbers: who has written lately; not always everyone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Batch {
    pub messages: Vec<Message>,
    pub sms: i64,
    pub mms: i64,
    pub more: bool,
    pub reset: bool,
    pub epoch: String,
}

pub struct Store {
    db: Connection,
}

const SCHEMA: &str = "
PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS peers(fp TEXT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS threads(id INTEGER PRIMARY KEY, date INTEGER NOT NULL, unread INTEGER NOT NULL, json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS messages(kind TEXT, id INTEGER, thread INTEGER NOT NULL, date INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY(kind,id));
CREATE INDEX IF NOT EXISTS by_thread ON messages(thread, date);
-- Deleted on this computer only. They stay on the phone and are hidden from every view here.
CREATE TABLE IF NOT EXISTS hidden_messages(kind TEXT, id INTEGER, PRIMARY KEY(kind,id));
-- A deleted chat hides everything up to that moment; a newer message brings it back.
CREATE TABLE IF NOT EXISTS hidden_threads(thread INTEGER PRIMARY KEY, before INTEGER NOT NULL);
-- Marked read on this computer up to this time; the phone keeps its own read state.
CREATE TABLE IF NOT EXISTS read_threads(thread INTEGER PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS outbox(cid TEXT PRIMARY KEY, thread INTEGER, text TEXT NOT NULL, mode TEXT NOT NULL, state TEXT NOT NULL, error TEXT NOT NULL DEFAULT '', date INTEGER NOT NULL);
-- Video-call contacts: other Tether Link installs. Never the phone link's `peers`, and never wiped
-- with it. `addrs` is where they were last reachable directly, one host:port per line.
CREATE TABLE IF NOT EXISTS contacts_v(fp TEXT PRIMARY KEY, cert BLOB NOT NULL, name TEXT NOT NULL, added INTEGER NOT NULL, verified INTEGER NOT NULL DEFAULT 0, addrs TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS call_log_v(id INTEGER PRIMARY KEY, fp TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL, dir TEXT NOT NULL, kind TEXT NOT NULL, result TEXT NOT NULL);
";

/// A logged video call: (contact fp, start, end, dir, kind, result).
pub type VCallRow = (String, i64, i64, String, String, String);

/// A video-call contact.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VContact {
    pub fp: String,
    #[serde(skip)]
    pub cert: Vec<u8>,
    pub name: String,
    pub added: i64,
    /// The user compared safety numbers.
    pub verified: bool,
    pub addrs: Vec<String>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        // Create it private first; SQLite gives its side files the same mode.
        if !path.exists() {
            crate::identity::write_private(path, b"")?;
        }
        Self::init(Connection::open(path)?)
    }
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }
    fn meta(&self, k: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT v FROM meta WHERE k=?", [k], |r| r.get(0)).optional()?)
    }

    pub fn peer(&self) -> Result<Option<(String, String)>> {
        Ok(self.db.query_row("SELECT fp,name FROM peers", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }
    pub fn is_paired(&self, fp: &Fingerprint) -> Result<bool> {
        Ok(self.peer()?.is_some_and(|(f, _)| f == b64(fp)))
    }
    /// One phone at a time: pairing a different phone clears the old one's data.
    pub fn pair(&mut self, fp: &Fingerprint, name: &str) -> Result<()> {
        if !self.is_paired(fp)? {
            self.wipe()?;
        }
        self.db.execute("INSERT OR REPLACE INTO peers VALUES(?,?)", params![b64(fp), name])?;
        Ok(())
    }
    /// Removes the pairing and every cached message.
    pub fn wipe(&mut self) -> Result<()> {
        self.clear_cache()?;
        self.db.execute_batch("DELETE FROM peers; DELETE FROM outbox; DELETE FROM hidden_messages; DELETE FROM hidden_threads; DELETE FROM read_threads; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
    fn clear_cache(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN; DELETE FROM messages; DELETE FROM threads; DELETE FROM meta; COMMIT;")?;
        Ok(())
    }

    // ---- video-call contacts ----
    pub fn vcontacts(&self) -> Result<Vec<VContact>> {
        let mut st = self.db.prepare("SELECT fp,cert,name,added,verified,addrs FROM contacts_v ORDER BY name COLLATE NOCASE")?;
        let v = st.query_map([], |r| {
            Ok(VContact { fp: r.get(0)?, cert: r.get(1)?, name: r.get(2)?, added: r.get(3)?, verified: r.get::<_, i64>(4)? != 0,
                addrs: r.get::<_, String>(5)?.lines().map(String::from).collect() })
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    pub fn vcontact(&self, fp: &Fingerprint) -> Result<Option<VContact>> {
        Ok(self.vcontacts()?.into_iter().find(|c| c.fp == b64(fp)))
    }
    /// Adds a contact, or refreshes its certificate and addresses. The name is kept if it exists.
    pub fn vcontact_add(&mut self, cert: &[u8], name: &str, addrs: &[String], now: i64) -> Result<()> {
        let fp = b64(&crate::identity::fingerprint(cert));
        self.db.execute("INSERT INTO contacts_v(fp,cert,name,added,addrs) VALUES(?,?,?,?,?) ON CONFLICT(fp) DO UPDATE SET cert=excluded.cert, addrs=excluded.addrs",
            params![fp, cert, name, now, addrs.join("\n")])?;
        Ok(())
    }
    pub fn vcontact_rename(&mut self, fp: &Fingerprint, name: &str) -> Result<bool> {
        Ok(self.db.execute("UPDATE contacts_v SET name=? WHERE fp=?", params![name, b64(fp)])? > 0)
    }
    pub fn vcontact_verified(&mut self, fp: &Fingerprint, yes: bool) -> Result<bool> {
        Ok(self.db.execute("UPDATE contacts_v SET verified=? WHERE fp=?", params![yes as i64, b64(fp)])? > 0)
    }
    pub fn vcontact_addrs(&mut self, fp: &Fingerprint, addrs: &[String]) -> Result<()> {
        self.db.execute("UPDATE contacts_v SET addrs=? WHERE fp=?", params![addrs.join("\n"), b64(fp)])?;
        Ok(())
    }
    /// Removes the contact and its call history.
    pub fn vcontact_remove(&mut self, fp: &Fingerprint) -> Result<bool> {
        self.db.execute("DELETE FROM call_log_v WHERE fp=?", [b64(fp)])?;
        Ok(self.db.execute("DELETE FROM contacts_v WHERE fp=?", [b64(fp)])? > 0)
    }
    pub fn vcall_log(&mut self, fp: &Fingerprint, start: i64, end: i64, dir: &str, kind: &str, result: &str) -> Result<()> {
        self.db.execute("INSERT INTO call_log_v(fp,start,end,dir,kind,result) VALUES(?,?,?,?,?,?)", params![b64(fp), start, end, dir, kind, result])?;
        self.db.execute("DELETE FROM call_log_v WHERE id NOT IN (SELECT id FROM call_log_v ORDER BY start DESC LIMIT 200)", [])?;
        Ok(())
    }
    /// Recent video calls, newest first: (contact fp, start, end, dir, kind, result).
    pub fn vcalls(&self) -> Result<Vec<VCallRow>> {
        let mut st = self.db.prepare("SELECT fp,start,end,dir,kind,result FROM call_log_v ORDER BY start DESC LIMIT 200")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// (sms, mms, epoch)
    pub fn cursors(&self) -> Result<(i64, i64, String)> {
        let n = |k| -> Result<i64> { Ok(self.meta(k)?.and_then(|v| v.parse().ok()).unwrap_or(0)) };
        Ok((n("sms")?, n("mms")?, self.meta("epoch")?.unwrap_or_default()))
    }

    /// Stores a batch and its cursors together; returns the messages that are new here.
    pub fn apply(&mut self, b: &Batch) -> Result<Vec<Message>> {
        let tx = self.db.transaction()?;
        if b.reset {
            // Conversations are kept: the phone always sends the complete list separately.
            tx.execute_batch("DELETE FROM messages; DELETE FROM meta;")?;
        }
        let mut fresh = vec![];
        for m in &b.messages {
            let known = tx
                .query_row("SELECT 1 FROM messages WHERE kind=? AND id=?", params![m.kind, m.id], |_| Ok(()))
                .optional()?
                .is_some();
            put(&tx, m)?;
            if !known {
                fresh.push(m.clone());
            }
        }
        for (k, v) in [("sms", b.sms.to_string()), ("mms", b.mms.to_string()), ("epoch", b.epoch.clone())] {
            tx.execute("INSERT OR REPLACE INTO meta VALUES(?,?)", params![k, v])?;
        }
        tx.commit()?;
        Ok(fresh)
    }

    pub fn set_threads(&mut self, ts: &[Thread]) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM threads", [])?;
        for t in ts {
            tx.execute(
                "INSERT OR REPLACE INTO threads VALUES(?,?,?,?)",
                params![t.id, t.date, t.unread, serde_json::to_string(t)?],
            )?;
        }
        // Conversations deleted on the phone disappear here too.
        tx.execute("DELETE FROM messages WHERE thread NOT IN (SELECT id FROM threads)", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the cached history strictly before `before`, down to the page's oldest
    /// message (or to the beginning when `end`), so deletions on the phone are followed.
    pub fn apply_page(&mut self, thread: i64, before: i64, page: &[Message], end: bool) -> Result<()> {
        let oldest = if end { i64::MIN } else { page.iter().map(|m| m.date).min().unwrap_or(before) };
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM messages WHERE thread=? AND date<? AND date>=?",
            params![thread, before, oldest],
        )?;
        for m in page.iter().filter(|m| m.thread == thread) {
            put(&tx, m)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn threads(&self) -> Result<Vec<Thread>> {
        let mut s = self.db.prepare(
            "SELECT t.json, t.date <= COALESCE(r.at, -1) FROM threads t LEFT JOIN hidden_threads h ON h.thread=t.id LEFT JOIN read_threads r ON r.thread=t.id \
             WHERE h.thread IS NULL OR t.date>h.before ORDER BY t.date DESC",
        )?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?;
        rows.map(|x| {
            let (j, read) = x?;
            let mut t: Thread = serde_json::from_str(&j)?;
            if read {
                t.unread = 0;
            }
            Ok(t)
        })
        .collect()
    }
    pub fn unread(&self) -> Result<i64> {
        Ok(self.db.query_row(
            "SELECT COALESCE(SUM(CASE WHEN t.date <= COALESCE(r.at, -1) THEN 0 ELSE t.unread END),0) FROM threads t \
             LEFT JOIN hidden_threads h ON h.thread=t.id LEFT JOIN read_threads r ON r.thread=t.id WHERE h.thread IS NULL OR t.date>h.before",
            [],
            |r| r.get(0),
        )?)
    }
    /// Newest `limit` messages, oldest first.
    pub fn messages(&self, thread: i64, limit: i64) -> Result<Vec<Message>> {
        let mut s = self
            .db
            .prepare(
                "SELECT m.json FROM messages m WHERE m.thread=?1 \
                 AND NOT EXISTS(SELECT 1 FROM hidden_messages x WHERE x.kind=m.kind AND x.id=m.id) \
                 AND m.date > COALESCE((SELECT before FROM hidden_threads WHERE thread=?1), -9223372036854775808) \
                 ORDER BY m.date DESC, m.kind DESC, m.id DESC LIMIT ?2",
            )?;
        let rows = s.query_map(params![thread, limit], |r| r.get::<_, String>(0))?;
        let mut v: Vec<Message> = rows.map(|j| Ok(serde_json::from_str(&j?)?)).collect::<Result<_>>()?;
        v.reverse();
        Ok(v)
    }

    /// Hides messages on this computer. `undo` shows them again.
    pub fn hide_messages(&mut self, ids: &[(String, i64)], undo: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        for (k, i) in ids {
            let sql = if undo { "DELETE FROM hidden_messages WHERE kind=? AND id=?" } else { "INSERT OR IGNORE INTO hidden_messages VALUES(?,?)" };
            tx.execute(sql, params![k, i])?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Hides chats on this computer up to now; returns what was hidden before, for undo.
    pub fn hide_threads(&mut self, ids: &[i64], now: i64) -> Result<Vec<(i64, Option<i64>)>> {
        let tx = self.db.transaction()?;
        let mut was = vec![];
        for i in ids {
            let old: Option<i64> = tx.query_row("SELECT before FROM hidden_threads WHERE thread=?", [i], |r| r.get(0)).ok();
            // Up to the chat's newest message too, in case the phone's clock is ahead.
            let newest: i64 = tx.query_row("SELECT COALESCE(MAX(date),0) FROM messages WHERE thread=?", [i], |r| r.get(0))?;
            let top: i64 = tx.query_row("SELECT COALESCE(MAX(date),0) FROM threads WHERE id=?", [i], |r| r.get(0))?;
            tx.execute("INSERT OR REPLACE INTO hidden_threads VALUES(?,?)", params![i, now.max(newest).max(top)])?;
            was.push((*i, old));
        }
        tx.commit()?;
        Ok(was)
    }
    /// Marks chats read (or unread again) on this computer, up to their newest message.
    pub fn mark_read(&mut self, ids: &[i64], read: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        for i in ids {
            if read {
                tx.execute("INSERT OR REPLACE INTO read_threads SELECT id, date FROM threads WHERE id=?", [i])?;
            } else {
                tx.execute("DELETE FROM read_threads WHERE thread=?", [i])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn unhide_threads(&mut self, was: &[(i64, Option<i64>)]) -> Result<()> {
        let tx = self.db.transaction()?;
        for (i, old) in was {
            match old {
                Some(b) => tx.execute("INSERT OR REPLACE INTO hidden_threads VALUES(?,?)", params![i, b])?,
                None => tx.execute("DELETE FROM hidden_threads WHERE thread=?", [i])?,
            };
        }
        tx.commit()?;
        Ok(())
    }

    pub fn outbox_add(&self, cid: &str, thread: i64, text: &str, mode: &str, date: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO outbox(cid,thread,text,mode,state,date) VALUES(?,?,?,?,'pending',?)",
            params![cid, thread, text, mode, date],
        )?;
        Ok(())
    }
    pub fn outbox_set(&self, cid: &str, state: &str, error: &str) -> Result<()> {
        self.db.execute("UPDATE outbox SET state=?, error=? WHERE cid=?", params![state, error, cid])?;
        Ok(())
    }
    pub fn outbox_pending(&self) -> Result<Vec<String>> {
        let mut s = self.db.prepare("SELECT cid FROM outbox WHERE state='pending'")?;
        let rows = s.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    /// Recent sends that did not simply succeed.
    pub fn outbox_problems(&self, thread: i64, since: i64) -> Result<Vec<serde_json::Value>> {
        let mut s = self.db.prepare(
            "SELECT cid,text,mode,state,error,date FROM outbox WHERE thread=? AND date>? AND state IN ('pending','failed','unknown') ORDER BY date",
        )?;
        let rows = s.query_map(params![thread, since], |r| {
            Ok(serde_json::json!({"cid": r.get::<_,String>(0)?, "text": r.get::<_,String>(1)?, "mode": r.get::<_,String>(2)?,
                "state": r.get::<_,String>(3)?, "error": r.get::<_,String>(4)?, "date": r.get::<_,i64>(5)?}))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn outbox_dismiss(&self, cid: &str) -> Result<()> {
        self.db.execute("DELETE FROM outbox WHERE cid=?", [cid])?;
        Ok(())
    }
}

fn put(tx: &rusqlite::Transaction, m: &Message) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO messages VALUES(?,?,?,?,?)",
        params![m.kind, m.id, m.thread, m.date, serde_json::to_string(m)?],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(kind: &str, id: i64, thread: i64, date: i64) -> Message {
        Message { kind: kind.into(), id, thread, date, body: format!("{kind}{id}"), ..Default::default() }
    }
    fn batch(ms: Vec<Message>, sms: i64, mms: i64) -> Batch {
        Batch { messages: ms, sms, mms, epoch: "e".into(), ..Default::default() }
    }
    fn t(id: i64, date: i64) -> Thread {
        Thread { id, date, unread: 1, ..Default::default() }
    }
    #[test]
    fn deleting_here_hides_and_survives_sync() {
        let mut s = Store::memory().unwrap();
        s.set_threads(&[t(5, 20), t(6, 30)]).unwrap();
        s.apply(&batch(vec![m("sms", 1, 5, 10), m("mms", 2, 5, 20), m("sms", 3, 6, 30)], 3, 2)).unwrap();
        s.hide_messages(&[("sms".into(), 1)], false).unwrap();
        assert_eq!(s.messages(5, 9).unwrap().iter().map(|x| x.id).collect::<Vec<_>>(), [2]);
        // The phone sends it again in a page: still hidden.
        s.apply_page(5, 99, &[m("sms", 1, 5, 10), m("mms", 2, 5, 20)], true).unwrap();
        assert_eq!(s.messages(5, 9).unwrap().len(), 1);
        s.hide_messages(&[("sms".into(), 1)], true).unwrap();
        assert_eq!(s.messages(5, 9).unwrap().len(), 2);

        let was = s.hide_threads(&[5, 6], 25).unwrap();
        // Thread 6's newest message is later than "now"; it is hidden all the same.
        assert!(s.threads().unwrap().is_empty());
        assert_eq!(s.unread().unwrap(), 0);
        assert!(s.messages(5, 9).unwrap().is_empty());
        s.set_threads(&[t(5, 20), t(6, 30)]).unwrap();
        assert!(s.threads().unwrap().is_empty(), "a sync of the same chats keeps them hidden");
        // A new message in chat 5 brings it back, with only the new message.
        s.apply(&batch(vec![m("sms", 9, 5, 40)], 9, 2)).unwrap();
        s.set_threads(&[t(5, 40), t(6, 30)]).unwrap();
        assert_eq!(s.threads().unwrap().iter().map(|x| x.id).collect::<Vec<_>>(), [5]);
        assert_eq!(s.messages(5, 9).unwrap().iter().map(|x| x.id).collect::<Vec<_>>(), [9]);
        s.unhide_threads(&was).unwrap();
        assert_eq!(s.threads().unwrap().len(), 2);
        assert_eq!(s.messages(5, 9).unwrap().len(), 3);
        s.mark_read(&[5], true).unwrap();
        assert_eq!((s.unread().unwrap(), s.threads().unwrap().iter().find(|x| x.id == 5).unwrap().unread), (1, 0));
        s.set_threads(&[t(5, 50), t(6, 30)]).unwrap(); // a newer message
        assert_eq!(s.unread().unwrap(), 2);
        s.mark_read(&[5, 6], true).unwrap();
        assert_eq!(s.unread().unwrap(), 0);
        s.mark_read(&[6], false).unwrap();
        assert_eq!(s.unread().unwrap(), 1);
        s.wipe().unwrap();
        s.set_threads(&[t(6, 30)]).unwrap();
        assert_eq!(s.threads().unwrap().len(), 1, "unpairing forgets what was hidden");
    }
    #[test]
    fn same_id_in_sms_and_mms_are_different_messages() {
        let mut s = Store::memory().unwrap();
        s.apply(&batch(vec![m("sms", 1, 5, 10), m("mms", 1, 5, 11)], 1, 1)).unwrap();
        assert_eq!(s.messages(5, 10).unwrap().len(), 2);
    }
    #[test]
    fn repeated_batch_is_harmless_and_updates() {
        let mut s = Store::memory().unwrap();
        assert_eq!(s.apply(&batch(vec![m("sms", 1, 5, 10)], 1, 0)).unwrap().len(), 1);
        let mut again = m("sms", 1, 5, 10);
        again.status = "sent".into();
        assert!(s.apply(&batch(vec![again], 1, 0)).unwrap().is_empty());
        let v = s.messages(5, 10).unwrap();
        assert_eq!((v.len(), v[0].status.as_str()), (1, "sent"));
    }
    #[test]
    fn cursors_survive_and_reset_clears() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("db");
        Store::open(&p).unwrap().apply(&batch(vec![m("sms", 7, 1, 1)], 7, 3)).unwrap();
        let mut s = Store::open(&p).unwrap();
        assert_eq!(s.cursors().unwrap(), (7, 3, "e".into()));
        s.apply(&Batch { reset: true, epoch: "f".into(), ..Default::default() }).unwrap();
        assert_eq!(s.cursors().unwrap(), (0, 0, "f".into()));
        assert!(s.messages(1, 9).unwrap().is_empty());
    }
    #[test]
    fn reset_batch_keeps_the_conversation_list() {
        // The phone announces conversations before its first (reset) batch.
        let mut s = Store::memory().unwrap();
        s.set_threads(&[Thread { id: 1, ..Default::default() }]).unwrap();
        s.apply(&Batch { messages: vec![m("sms", 1, 1, 1)], reset: true, epoch: "e".into(), sms: 1, ..Default::default() }).unwrap();
        assert_eq!((s.threads().unwrap().len(), s.messages(1, 9).unwrap().len()), (1, 1));
    }
    #[test]
    fn page_follows_deletions_without_touching_newer_messages() {
        let mut s = Store::memory().unwrap();
        s.apply(&batch((1..=6).map(|i| m("sms", i, 1, i * 10)).collect(), 6, 0)).unwrap();
        // Phone deleted 4; page covers 3..5, older ones not included.
        s.apply_page(1, 60, &[m("sms", 5, 1, 50), m("sms", 3, 1, 30)], false).unwrap();
        let ids: Vec<_> = s.messages(1, 99).unwrap().iter().map(|m| m.id).collect();
        assert_eq!(ids, [1, 2, 3, 5, 6]);
        s.apply_page(1, 30, &[m("sms", 2, 1, 20)], true).unwrap();
        let ids: Vec<_> = s.messages(1, 99).unwrap().iter().map(|m| m.id).collect();
        assert_eq!(ids, [2, 3, 5, 6]);
    }
    #[test]
    fn new_phone_wipes_old_data() {
        let mut s = Store::memory().unwrap();
        s.pair(&[1; 32], "a").unwrap();
        s.apply(&batch(vec![m("sms", 1, 1, 1)], 1, 0)).unwrap();
        s.pair(&[1; 32], "renamed").unwrap();
        assert_eq!(s.messages(1, 9).unwrap().len(), 1);
        s.pair(&[2; 32], "b").unwrap();
        assert!(s.messages(1, 9).unwrap().is_empty());
        assert!(!s.is_paired(&[1; 32]).unwrap() && s.is_paired(&[2; 32]).unwrap());
    }
    #[test]
    fn a_060_database_opens_with_nothing_lost_and_video_contacts_survive_unpair() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cache.db");
        {
            // The 0.6.0 schema, exactly as it was, with some data.
            let db = Connection::open(&p).unwrap();
            db.execute_batch(&SCHEMA[..SCHEMA.find("-- Video-call contacts").unwrap()]).unwrap();
            db.execute("INSERT INTO peers VALUES('cGhvbmU','Phone')", []).unwrap();
            db.execute("INSERT INTO threads VALUES(1,5,0,'{\"id\":1}')", []).unwrap();
            db.execute("INSERT INTO messages VALUES('sms',1,1,5,'{\"kind\":\"sms\",\"id\":1,\"thread\":1,\"date\":5}')", []).unwrap();
            assert!(db.prepare("SELECT 1 FROM contacts_v").is_err());
        }
        let mut s = Store::open(&p).unwrap();
        assert_eq!(s.peer().unwrap(), Some(("cGhvbmU".into(), "Phone".into())));
        assert_eq!((s.threads().unwrap().len(), s.messages(1, 9).unwrap().len()), (1, 1));
        let id = crate::identity::Identity::generate().unwrap();
        s.vcontact_add(&id.cert, "Sam Rivera", &["192.0.2.7:47111".into()], 10).unwrap();
        s.vcontact_add(&id.cert, "ignored, the name is kept", &["192.0.2.8:47111".into()], 11).unwrap();
        s.vcall_log(&id.fingerprint(), 1, 2, "out", "video", "answered").unwrap();
        let c = s.vcontact(&id.fingerprint()).unwrap().unwrap();
        assert_eq!((c.name.as_str(), c.addrs.clone(), c.cert == id.cert), ("Sam Rivera", vec!["192.0.2.8:47111".to_string()], true));
        // Unpairing the phone (or pairing another one) wipes the phone's data, never the video contacts.
        s.wipe().unwrap();
        drop(s);
        let mut s = Store::open(&p).unwrap();
        assert!(s.peer().unwrap().is_none());
        assert_eq!((s.vcontacts().unwrap().len(), s.vcalls().unwrap().len()), (1, 1));
        assert!(s.vcontact_rename(&id.fingerprint(), "Sam").unwrap() && s.vcontact_verified(&id.fingerprint(), true).unwrap());
        assert!(s.vcontact_remove(&id.fingerprint()).unwrap());
        assert!(s.vcontacts().unwrap().is_empty() && s.vcalls().unwrap().is_empty());
    }
    #[test]
    fn removed_threads_drop_their_messages() {
        let mut s = Store::memory().unwrap();
        s.apply(&batch(vec![m("sms", 1, 1, 1), m("sms", 2, 2, 2)], 2, 0)).unwrap();
        s.set_threads(&[Thread { id: 2, unread: 3, ..Default::default() }]).unwrap();
        assert!(s.messages(1, 9).unwrap().is_empty());
        assert_eq!((s.messages(2, 9).unwrap().len(), s.unread().unwrap()), (1, 3));
    }
}
