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
CREATE TABLE IF NOT EXISTS outbox(cid TEXT PRIMARY KEY, thread INTEGER, text TEXT NOT NULL, mode TEXT NOT NULL, state TEXT NOT NULL, error TEXT NOT NULL DEFAULT '', date INTEGER NOT NULL);
";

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
        self.db.execute_batch("DELETE FROM peers; DELETE FROM outbox; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
    fn clear_cache(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN; DELETE FROM messages; DELETE FROM threads; DELETE FROM meta; COMMIT;")?;
        Ok(())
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
        let mut s = self.db.prepare("SELECT json FROM threads ORDER BY date DESC")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|j| Ok(serde_json::from_str(&j?)?)).collect()
    }
    pub fn unread(&self) -> Result<i64> {
        Ok(self.db.query_row("SELECT COALESCE(SUM(unread),0) FROM threads", [], |r| r.get(0))?)
    }
    /// Newest `limit` messages, oldest first.
    pub fn messages(&self, thread: i64, limit: i64) -> Result<Vec<Message>> {
        let mut s = self
            .db
            .prepare("SELECT json FROM messages WHERE thread=? ORDER BY date DESC, kind DESC, id DESC LIMIT ?")?;
        let rows = s.query_map(params![thread, limit], |r| r.get::<_, String>(0))?;
        let mut v: Vec<Message> = rows.map(|j| Ok(serde_json::from_str(&j?)?)).collect::<Result<_>>()?;
        v.reverse();
        Ok(v)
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
    fn removed_threads_drop_their_messages() {
        let mut s = Store::memory().unwrap();
        s.apply(&batch(vec![m("sms", 1, 1, 1), m("sms", 2, 2, 2)], 2, 0)).unwrap();
        s.set_threads(&[Thread { id: 2, unread: 3, ..Default::default() }]).unwrap();
        assert!(s.messages(1, 9).unwrap().is_empty());
        assert_eq!((s.messages(2, 9).unwrap().len(), s.unread().unwrap()), (1, 3));
    }
}
