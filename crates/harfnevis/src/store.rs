//! The archive: transcripts and their timed segments in SQLite, with full-text search.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use crate::engine::lock;
use crate::text::{Segment, search_key};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,             -- file, live, dictation, watch, meeting
    title TEXT NOT NULL,
    lang TEXT NOT NULL DEFAULT '',  -- asked for; the recognized one when done
    duration REAL NOT NULL DEFAULT 0,
    created INTEGER NOT NULL DEFAULT (unixepoch()),
    status TEXT NOT NULL,           -- queued, working, done, error
    error TEXT NOT NULL DEFAULT '',
    media TEXT,                     -- path of the recording, if there still is one
    owned INTEGER NOT NULL,         -- the recording is our copy: delete it with the item
    export TEXT NOT NULL DEFAULT '' -- formats to write next to a watched file
);
CREATE TABLE IF NOT EXISTS segments (
    id INTEGER PRIMARY KEY,
    item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    start REAL NOT NULL,
    end REAL NOT NULL,
    text TEXT NOT NULL,
    para INTEGER NOT NULL,
    words TEXT NOT NULL,
    key TEXT NOT NULL,
    UNIQUE (item, n)
);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(key, content='segments', content_rowid='id', tokenize='unicode61');
CREATE TRIGGER IF NOT EXISTS segments_ai AFTER INSERT ON segments BEGIN
    INSERT INTO search(rowid, key) VALUES (new.id, new.key);
END;
CREATE TRIGGER IF NOT EXISTS segments_ad AFTER DELETE ON segments BEGIN
    INSERT INTO search(search, rowid, key) VALUES ('delete', old.id, old.key);
END;
CREATE TRIGGER IF NOT EXISTS segments_au AFTER UPDATE ON segments BEGIN
    INSERT INTO search(search, rowid, key) VALUES ('delete', old.id, old.key);
    INSERT INTO search(rowid, key) VALUES (new.id, new.key);
END;
";

pub struct Store {
    db: Mutex<Connection>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub duration: f32,
    pub created: i64,
    pub status: String,
    pub error: String,
    /// The start of the text.
    pub preview: String,
    pub has_media: bool,
    #[serde(skip)]
    pub media: Option<PathBuf>,
    #[serde(skip)]
    pub owned: bool,
    #[serde(skip)]
    pub export: String,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    pub item: i64,
    pub title: String,
    pub created: i64,
    pub n: i64,
    pub start: f32,
    pub text: String,
}

pub struct NewItem<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub lang: &'a str,
    pub media: Option<&'a Path>,
    pub owned: bool,
    pub export: &'a str,
}

const COLUMNS: &str = "id, kind, title, lang, duration, created, status, error, media, owned, export,
    (SELECT substr(group_concat(text, ' '), 1, 240) FROM (SELECT text FROM segments WHERE item = items.id ORDER BY n LIMIT 6))";

fn item(r: &Row) -> rusqlite::Result<Item> {
    let media: Option<String> = r.get(8)?;
    Ok(Item {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        lang: r.get(3)?,
        duration: r.get(4)?,
        created: r.get(5)?,
        status: r.get(6)?,
        error: r.get(7)?,
        has_media: media.is_some(),
        media: media.map(PathBuf::from),
        owned: r.get(9)?,
        export: r.get(10)?,
        preview: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        db.execute_batch(SCHEMA)?;
        Ok(Store { db: Mutex::new(db) })
    }

    /// Work that was interrupted when the app closed starts again.
    pub fn requeue_interrupted(&self) -> Result<()> {
        lock(&self.db).execute("UPDATE items SET status = 'queued' WHERE status = 'working'", [])?;
        Ok(())
    }

    pub fn add(&self, n: &NewItem, status: &str) -> Result<i64> {
        let db = lock(&self.db);
        db.execute(
            "INSERT INTO items (kind, title, lang, media, owned, export, status) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![n.kind, n.title, n.lang, n.media.map(|p| p.to_string_lossy()), n.owned, n.export, status],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn get(&self, id: i64) -> Result<Option<Item>> {
        Ok(lock(&self.db).query_row(&format!("SELECT {COLUMNS} FROM items WHERE id = ?"), [id], item).optional()?)
    }

    /// Newest first; `before`: only items older than this id.
    pub fn list(&self, before: Option<i64>, limit: u32) -> Result<Vec<Item>> {
        let db = lock(&self.db);
        let mut q = db.prepare(&format!("SELECT {COLUMNS} FROM items WHERE id < ? ORDER BY id DESC LIMIT ?"))?;
        let rows = q.query_map(params![before.unwrap_or(i64::MAX), limit], item)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes the oldest waiting item to work on it.
    pub fn next_queued(&self) -> Result<Option<Item>> {
        let id: Option<i64> = lock(&self.db)
            .query_row("UPDATE items SET status = 'working', error = '' WHERE id = (SELECT min(id) FROM items WHERE status = 'queued') RETURNING id", [], |r| r.get(0))
            .optional()?;
        id.map_or(Ok(None), |id| self.get(id))
    }

    pub fn has_media(&self, path: &Path) -> Result<bool> {
        Ok(lock(&self.db).query_row("SELECT EXISTS (SELECT 1 FROM items WHERE media = ?)", [path.to_string_lossy()], |r| r.get(0))?)
    }

    pub fn queue(&self, id: i64, lang: &str) -> Result<()> {
        lock(&self.db).execute("UPDATE items SET status = 'queued', lang = ? WHERE id = ?", params![lang, id])?;
        Ok(())
    }

    /// Transcribes an item again.
    pub fn requeue(&self, id: i64, lang: &str) -> Result<bool> {
        let n = lock(&self.db).execute("UPDATE items SET status = 'queued', error = '', lang = ? WHERE id = ? AND media IS NOT NULL AND status IN ('done', 'error')", params![lang, id])?;
        Ok(n > 0)
    }

    pub fn fail(&self, id: i64, error: &str) -> Result<()> {
        lock(&self.db).execute("UPDATE items SET status = 'error', error = ? WHERE id = ?", params![error, id])?;
        Ok(())
    }

    /// Stores the result, replacing an earlier one.
    pub fn finish(&self, id: i64, lang: &str, duration: f32, segs: &[Segment]) -> Result<()> {
        let mut db = lock(&self.db);
        let tx = db.transaction()?;
        let updated = tx.execute("UPDATE items SET status = 'done', error = '', lang = ?, duration = ? WHERE id = ?", params![lang, duration, id])?;
        if updated > 0 {
            tx.execute("DELETE FROM segments WHERE item = ?", [id])?;
            let mut q = tx.prepare("INSERT INTO segments (item, n, start, end, text, para, words, key) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?;
            for (n, s) in segs.iter().enumerate() {
                q.execute(params![id, n as i64, s.start, s.end, s.text, s.para, serde_json::to_string(&s.words)?, search_key(&s.text)])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn segments(&self, id: i64) -> Result<Vec<Segment>> {
        let db = lock(&self.db);
        let mut q = db.prepare("SELECT start, end, text, para, words FROM segments WHERE item = ? ORDER BY n")?;
        let rows = q.query_map([id], |r| {
            Ok(Segment { start: r.get(0)?, end: r.get(1)?, text: r.get(2)?, para: r.get(3)?, words: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default() })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A correction by hand. The word times no longer match the text, so they go.
    pub fn edit_segment(&self, id: i64, n: i64, text: &str) -> Result<bool> {
        let changed = lock(&self.db).execute("UPDATE segments SET text = ?, key = ?, words = '[]' WHERE item = ? AND n = ?", params![text, search_key(text), id, n])?;
        Ok(changed > 0)
    }

    pub fn rename(&self, id: i64, title: &str) -> Result<bool> {
        Ok(lock(&self.db).execute("UPDATE items SET title = ? WHERE id = ?", params![title, id])? > 0)
    }

    pub fn set_media(&self, id: i64, media: Option<&Path>) -> Result<()> {
        lock(&self.db).execute("UPDATE items SET media = ? WHERE id = ?", params![media.map(|p| p.to_string_lossy()), id])?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<bool> {
        Ok(lock(&self.db).execute("DELETE FROM items WHERE id = ?", [id])? > 0)
    }

    /// Segments that have all the words of `query` (the last one may be unfinished).
    pub fn search(&self, query: &str) -> Result<Vec<Hit>> {
        let words: Vec<String> = search_key(query).split(' ').filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let db = lock(&self.db);
        let mut q = db.prepare(
            "SELECT i.id, i.title, i.created, s.n, s.start, s.text FROM search
             JOIN segments s ON s.id = search.rowid JOIN items i ON i.id = s.item
             WHERE search MATCH ? ORDER BY i.id DESC, s.n LIMIT 200",
        )?;
        let rows = q.query_map([words.join(" ") + "*"], |r| Ok(Hit { item: r.get(0)?, title: r.get(1)?, created: r.get(2)?, n: r.get(3)?, start: r.get(4)?, text: r.get(5)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(text: &str) -> Segment {
        Segment { start: 1.0, end: 2.0, text: text.into(), para: false, words: vec![] }
    }

    #[test]
    fn archive_round_trip() {
        let s = Store::open(Path::new(":memory:")).unwrap();
        let new = NewItem { kind: "file", title: "جلسه", lang: "", media: Some(Path::new("a.ogg")), owned: true, export: "" };
        let id = s.add(&new, "queued").unwrap();
        assert_eq!(s.next_queued().unwrap().unwrap().id, id);
        assert!(s.next_queued().unwrap().is_none());
        s.finish(id, "fa", 3.0, &[seg("سلام می‌شود گفت"), seg("کتاب خوب")]).unwrap();
        assert_eq!(s.get(id).unwrap().unwrap().preview, "سلام می‌شود گفت کتاب خوب");
        // Arabic letters, a space for the half-space, an unfinished word
        assert_eq!(s.search("مي شو").unwrap()[0].n, 0);
        assert!(s.search("\" OR *").unwrap().is_empty());
        assert!(s.edit_segment(id, 1, "دفتر خوب").unwrap());
        assert!(s.search("كتاب").unwrap().is_empty());
        assert_eq!(s.search("دفتر").unwrap().len(), 1);
        assert!(s.requeue(id, "fa").unwrap());
        assert!(s.delete(id).unwrap());
        assert!(s.search("دفتر").unwrap().is_empty() && s.segments(id).unwrap().is_empty());
    }
}
