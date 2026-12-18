//! SQLite learning store (`slopflow.db`): dictations (training-data rows) and the confusion
//! pairs of the personal mumble model. Privacy: sensitive contexts are refused at insert.

use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::contracts::{ConfusionPair, DictationContext, DictationRecord, Millis};
use crate::text::{normalize_for_compare, phonetic_key};

pub type Result<T> = std::result::Result<T, LearningError>;

#[derive(Debug, thiserror::Error)]
pub enum LearningError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

const SCHEMA_VERSION: i64 = 1;
const DAY_MS: u64 = 86_400_000;

/// Result of a purge: rows removed and the clip files (relative paths) they referenced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub dictations: usize,
    pub confusions: usize,
    pub clips: Vec<String>,
}

pub struct LearningStore {
    conn: Connection,
}

fn i(m: Millis) -> i64 {
    i64::try_from(m).unwrap_or(i64::MAX)
}

fn scope_key(scope: Option<&str>) -> String {
    scope.map(|s| s.trim().to_lowercase()).unwrap_or_default()
}

fn confusion_from_row(r: &Row<'_>) -> rusqlite::Result<ConfusionPair> {
    let scope: String = r.get("app_scope_key")?;
    Ok(ConfusionPair {
        id: r.get("id")?,
        heard: r.get("heard")?,
        intended: r.get("intended")?,
        phonetic_signature: r.get("phonetic_signature")?,
        app_scope: if scope.is_empty() { None } else { Some(scope) },
        confidence: r.get::<_, f64>("confidence")? as f32,
        count: r.get::<_, i64>("count")? as u32,
        last_seen: r.get::<_, i64>("last_seen")? as Millis,
        approved: r.get::<_, i64>("approved")? != 0,
    })
}

fn json_col<T: serde::de::DeserializeOwned>(r: &Row<'_>, name: &str) -> rusqlite::Result<T> {
    let s: String = r.get(name)?;
    serde_json::from_str(&s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn dictation_from_row(r: &Row<'_>) -> rusqlite::Result<DictationRecord> {
    Ok(DictationRecord {
        id: r.get("id")?,
        created_at: r.get::<_, i64>("created_at")? as Millis,
        mic: json_col(r, "mic_json")?,
        stats: json_col(r, "stats_json")?,
        raw_asr: r.get("raw_asr")?,
        cleaned: r.get("cleaned")?,
        pasted: r.get("pasted")?,
        verified: r.get("verified")?,
        process_name: r.get("process_name")?,
        window_title: r.get("window_title")?,
        category: json_col(r, "category_json")?,
        raw_wav: r.get("raw_wav")?,
        conditioned_wav: r.get("conditioned_wav")?,
        asr_model_id: r.get("asr_model_id")?,
        cleanup_model_id: r.get("cleanup_model_id")?,
        mode: json_col(r, "mode_json")?,
        latency: json_col(r, "latency_json")?,
    })
}

impl LearningStore {
    /// Open (creating if needed) the database at `path`, enable WAL and run migrations.
    /// Idempotent: reopening an existing database is safe.
    pub fn open(path: &Path) -> Result<LearningStore> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let conn = Connection::open(path)?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
        let store = LearningStore { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        let v = self.schema_version()?;
        if v < 1 {
            self.conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS dictations (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    created_at INTEGER NOT NULL,
                    mic_json TEXT NOT NULL,
                    stats_json TEXT NOT NULL,
                    raw_asr TEXT NOT NULL,
                    cleaned TEXT NOT NULL,
                    pasted TEXT NOT NULL,
                    verified TEXT,
                    process_name TEXT NOT NULL,
                    window_title TEXT NOT NULL,
                    category_json TEXT NOT NULL,
                    raw_wav TEXT,
                    conditioned_wav TEXT,
                    asr_model_id TEXT NOT NULL,
                    cleanup_model_id TEXT,
                    mode_json TEXT NOT NULL,
                    latency_json TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_dictations_created ON dictations(created_at);
                 CREATE TABLE IF NOT EXISTS confusions (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    heard TEXT NOT NULL,
                    intended TEXT NOT NULL,
                    phonetic_signature TEXT NOT NULL,
                    app_scope_key TEXT NOT NULL DEFAULT '',
                    confidence REAL NOT NULL,
                    count INTEGER NOT NULL,
                    last_seen INTEGER NOT NULL,
                    approved INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(heard, intended, app_scope_key)
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        debug_assert!(v <= SCHEMA_VERSION);
        Ok(())
    }

    /// Schema version stored in the database.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    // ---- dictations ----

    /// Store a dictation. Returns `Ok(None)` and stores NOTHING when the context is sensitive
    /// (password field, private window, excluded app). `rec.id` is ignored.
    pub fn insert_dictation(
        &self,
        rec: &DictationRecord,
        ctx: &DictationContext,
    ) -> Result<Option<i64>> {
        if ctx.is_sensitive() {
            return Ok(None);
        }
        self.conn.execute(
            "INSERT INTO dictations (created_at, mic_json, stats_json, raw_asr, cleaned, pasted,
                verified, process_name, window_title, category_json, raw_wav, conditioned_wav,
                asr_model_id, cleanup_model_id, mode_json, latency_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                i(rec.created_at),
                serde_json::to_string(&rec.mic)?,
                serde_json::to_string(&rec.stats)?,
                rec.raw_asr,
                rec.cleaned,
                rec.pasted,
                rec.verified,
                rec.process_name,
                rec.window_title,
                serde_json::to_string(&rec.category)?,
                rec.raw_wav,
                rec.conditioned_wav,
                rec.asr_model_id,
                rec.cleanup_model_id,
                serde_json::to_string(&rec.mode)?,
                serde_json::to_string(&rec.latency)?,
            ],
        )?;
        Ok(Some(self.conn.last_insert_rowid()))
    }

    /// Record the verified final text. Returns false if the id does not exist.
    pub fn set_verified(&self, id: i64, text: &str) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE dictations SET verified = ?1 WHERE id = ?2",
            params![text, id],
        )?;
        Ok(n > 0)
    }

    pub fn get_dictation(&self, id: i64) -> Result<Option<DictationRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM dictations WHERE id = ?1",
                params![id],
                dictation_from_row,
            )
            .optional()?)
    }

    /// Newest first.
    pub fn list_dictations(&self, limit: usize, offset: usize) -> Result<Vec<DictationRecord>> {
        let mut st = self.conn.prepare(
            "SELECT * FROM dictations ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = st
            .query_map(params![limit as i64, offset as i64], dictation_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn count_dictations(&self) -> Result<usize> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM dictations", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    // ---- confusions ----

    /// Insert or reinforce a confusion. `heard` is stored normalized (lower case, no
    /// punctuation); `intended` is kept verbatim (case matters). Re-seeing a pair increments
    /// `count` and raises `confidence`. Returns the row id.
    pub fn upsert_confusion(
        &self,
        heard: &str,
        intended: &str,
        app_scope: Option<&str>,
        now: Millis,
    ) -> Result<i64> {
        let heard_n = normalize_for_compare(heard);
        let intended = intended.trim();
        let scope = scope_key(app_scope);
        let sig = phonetic_key(&heard_n);
        let tx = self.conn.unchecked_transaction()?;
        let existing: Option<(i64, f64)> = tx
            .query_row(
                "SELECT id, confidence FROM confusions
                 WHERE heard = ?1 AND intended = ?2 AND app_scope_key = ?3",
                params![heard_n, intended, scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let id = match existing {
            Some((id, conf)) => {
                let new_conf = (conf + (1.0 - conf) * 0.35).min(0.99);
                tx.execute(
                    "UPDATE confusions SET count = count + 1, confidence = ?1,
                        last_seen = MAX(last_seen, ?2) WHERE id = ?3",
                    params![new_conf, i(now), id],
                )?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO confusions (heard, intended, phonetic_signature, app_scope_key,
                        confidence, count, last_seen, approved)
                     VALUES (?1, ?2, ?3, ?4, 0.4, 1, ?5, 0)",
                    params![heard_n, intended, sig, scope, i(now)],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.commit()?;
        Ok(id)
    }

    /// Newest-seen first.
    pub fn list_confusions(&self) -> Result<Vec<ConfusionPair>> {
        let mut st = self
            .conn
            .prepare("SELECT * FROM confusions ORDER BY last_seen DESC, id DESC")?;
        let rows = st
            .query_map([], confusion_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Approve (confidence raised to at least 0.9) or un-approve a pair. False if missing.
    pub fn approve_confusion(&self, id: i64, approved: bool) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE confusions SET approved = ?1,
                confidence = CASE WHEN ?1 = 1 AND confidence < 0.9 THEN 0.9 ELSE confidence END
             WHERE id = ?2",
            params![i64::from(approved), id],
        )?;
        Ok(n > 0)
    }

    pub fn delete_confusion(&self, id: i64) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM confusions WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    // ---- retention ----

    fn clips_of(&self, where_sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<String>> {
        let sql = format!("SELECT raw_wav, conditioned_wav FROM dictations WHERE {where_sql}");
        let mut st = self.conn.prepare(&sql)?;
        let mut out = Vec::new();
        let mut rows = st.query(args)?;
        while let Some(r) = rows.next()? {
            for c in 0..2 {
                if let Some(p) = r.get::<_, Option<String>>(c)? {
                    out.push(p);
                }
            }
        }
        Ok(out)
    }

    /// Delete ALL learned data (dictations and confusions) and compact the file.
    pub fn purge_all(&self) -> Result<PurgeReport> {
        let clips = self.clips_of("1=1", &[])?;
        let dictations = self.conn.execute("DELETE FROM dictations", [])?;
        let confusions = self.conn.execute("DELETE FROM confusions", [])?;
        self.conn.execute_batch("VACUUM;")?;
        Ok(PurgeReport {
            dictations,
            confusions,
            clips,
        })
    }

    /// Delete dictations older than `days` (0 = keep forever). Confusions are kept.
    pub fn purge_older_than(&self, days: u32, now: Millis) -> Result<PurgeReport> {
        if days == 0 {
            return Ok(PurgeReport::default());
        }
        let cutoff = i(now.saturating_sub(u64::from(days) * DAY_MS));
        let clips = self.clips_of("created_at < ?1", &[&cutoff])?;
        let dictations = self.conn.execute(
            "DELETE FROM dictations WHERE created_at < ?1",
            params![cutoff],
        )?;
        Ok(PurgeReport {
            dictations,
            confusions: 0,
            clips,
        })
    }

    /// Write verified rows (oldest first) as JSON lines for the trainer. Returns the count.
    pub fn export_jsonl(&self, out: &mut impl Write) -> Result<usize> {
        let mut st = self.conn.prepare(
            "SELECT * FROM dictations WHERE verified IS NOT NULL ORDER BY created_at ASC, id ASC",
        )?;
        let rows = st.query_map([], dictation_from_row)?;
        let mut n = 0;
        for r in rows {
            let r = r?;
            let line = serde_json::json!({
                "id": r.id,
                "createdAt": r.created_at,
                "rawAsr": r.raw_asr,
                "cleaned": r.cleaned,
                "pasted": r.pasted,
                "verified": r.verified,
                "processName": r.process_name,
                "category": r.category,
                "rawWav": r.raw_wav,
                "conditionedWav": r.conditioned_wav,
                "asrModelId": r.asr_model_id,
            });
            serde_json::to_writer(&mut *out, &line)?;
            out.write_all(b"\n")?;
            n += 1;
        }
        Ok(n)
    }
}

/// Which clip files to delete so the folder fits `cap_bytes`: oldest (smallest mtime) first
/// until the remaining total is at most the cap. Pure.
pub fn clips_to_delete(files: &[(PathBuf, u64, Millis)], cap_bytes: u64) -> Vec<PathBuf> {
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= cap_bytes {
        return Vec::new();
    }
    let mut sorted: Vec<&(PathBuf, u64, Millis)> = files.iter().collect();
    sorted.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    let mut out = Vec::new();
    for f in sorted {
        if total <= cap_bytes {
            break;
        }
        total -= f.1;
        out.push(f.0.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{AppCategory, AudioStats, MicProfile, QualityMode, StageLatency};

    fn rec(created: Millis, raw: &str) -> DictationRecord {
        DictationRecord {
            id: 0,
            created_at: created,
            mic: MicProfile::default(),
            stats: AudioStats {
                duration_ms: 1234,
                snr_db: 11.5,
                ..Default::default()
            },
            raw_asr: raw.into(),
            cleaned: format!("{raw}."),
            pasted: format!("{raw}."),
            verified: None,
            process_name: "code.exe".into(),
            window_title: "main.rs".into(),
            category: AppCategory::CodeEditor,
            raw_wav: Some(format!("raw/{created}.wav")),
            conditioned_wav: None,
            asr_model_id: "parakeet".into(),
            cleanup_model_id: Some("qwen".into()),
            mode: QualityMode::default(),
            latency: StageLatency {
                asr_ms: 120,
                mic_ready_ms: Some(300),
                ..Default::default()
            },
        }
    }

    fn open() -> (tempfile::TempDir, LearningStore) {
        let d = tempfile::tempdir().unwrap();
        let s = LearningStore::open(&d.path().join("sub").join("slopflow.db")).unwrap();
        (d, s)
    }

    #[test]
    fn open_is_idempotent_and_sets_version() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.db");
        let s = LearningStore::open(&p).unwrap();
        assert_eq!(s.schema_version().unwrap(), 1);
        s.upsert_confusion("a b", "ab", None, 1).unwrap();
        drop(s);
        let s = LearningStore::open(&p).unwrap();
        assert_eq!(s.schema_version().unwrap(), 1);
        assert_eq!(s.list_confusions().unwrap().len(), 1);
    }

    #[test]
    fn wal_mode_enabled() {
        let (_d, s) = open();
        let mode: String = s
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
    }

    #[test]
    fn insert_and_roundtrip_dictation() {
        let (_d, s) = open();
        let id = s
            .insert_dictation(&rec(100, "hello"), &DictationContext::default())
            .unwrap()
            .unwrap();
        let got = s.get_dictation(id).unwrap().unwrap();
        let mut want = rec(100, "hello");
        want.id = id;
        assert_eq!(got, want);
    }

    #[test]
    fn sensitive_contexts_store_nothing() {
        let (_d, s) = open();
        for ctx in [
            DictationContext {
                is_password: true,
                ..Default::default()
            },
            DictationContext {
                is_private: true,
                ..Default::default()
            },
            DictationContext {
                is_excluded: true,
                ..Default::default()
            },
        ] {
            assert_eq!(s.insert_dictation(&rec(1, "secret"), &ctx).unwrap(), None);
        }
        assert_eq!(s.count_dictations().unwrap(), 0);
    }

    #[test]
    fn set_verified_and_missing() {
        let (_d, s) = open();
        let id = s
            .insert_dictation(&rec(1, "x"), &DictationContext::default())
            .unwrap()
            .unwrap();
        assert!(s.set_verified(id, "final").unwrap());
        assert_eq!(
            s.get_dictation(id).unwrap().unwrap().verified.as_deref(),
            Some("final")
        );
        assert!(!s.set_verified(9999, "x").unwrap());
    }

    #[test]
    fn list_dictations_paging_newest_first() {
        let (_d, s) = open();
        for t in [10, 30, 20] {
            s.insert_dictation(&rec(t, &format!("r{t}")), &DictationContext::default())
                .unwrap();
        }
        let all = s.list_dictations(10, 0).unwrap();
        assert_eq!(
            all.iter().map(|r| r.created_at).collect::<Vec<_>>(),
            [30, 20, 10]
        );
        let page = s.list_dictations(1, 1).unwrap();
        assert_eq!(page[0].created_at, 20);
    }

    #[test]
    fn upsert_confusion_increments_and_raises_confidence() {
        let (_d, s) = open();
        let a = s
            .upsert_confusion("Slop Cards", "Slopcards", None, 100)
            .unwrap();
        let b = s
            .upsert_confusion("slop cards!", "Slopcards", None, 200)
            .unwrap();
        assert_eq!(a, b);
        let c = &s.list_confusions().unwrap()[0];
        assert_eq!(c.heard, "slop cards");
        assert_eq!(c.count, 2);
        assert_eq!(c.last_seen, 200);
        assert!(c.confidence > 0.4 && c.confidence < 0.99);
        assert!(!c.approved);
        assert!(!c.phonetic_signature.is_empty());
        assert_eq!(c.app_scope, None);
    }

    #[test]
    fn confusion_scopes_are_distinct_and_lowercased() {
        let (_d, s) = open();
        s.upsert_confusion("henly", "Henley", None, 1).unwrap();
        s.upsert_confusion("henly", "Henley", Some("Code.EXE"), 2)
            .unwrap();
        let l = s.list_confusions().unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].app_scope.as_deref(), Some("code.exe"));
    }

    #[test]
    fn confidence_is_capped() {
        let (_d, s) = open();
        for t in 0..50 {
            s.upsert_confusion("a", "b", None, t).unwrap();
        }
        let c = &s.list_confusions().unwrap()[0];
        assert!(c.confidence <= 0.99);
        assert_eq!(c.count, 50);
    }

    #[test]
    fn last_seen_never_goes_backwards() {
        let (_d, s) = open();
        s.upsert_confusion("a", "b", None, 500).unwrap();
        s.upsert_confusion("a", "b", None, 100).unwrap();
        assert_eq!(s.list_confusions().unwrap()[0].last_seen, 500);
    }

    #[test]
    fn approve_and_delete_confusion() {
        let (_d, s) = open();
        let id = s.upsert_confusion("a", "b", None, 1).unwrap();
        assert!(s.approve_confusion(id, true).unwrap());
        let c = &s.list_confusions().unwrap()[0];
        assert!(c.approved && c.confidence >= 0.9);
        assert!(s.approve_confusion(id, false).unwrap());
        assert!(!s.list_confusions().unwrap()[0].approved);
        assert!(s.delete_confusion(id).unwrap());
        assert!(!s.delete_confusion(id).unwrap());
        assert!(!s.approve_confusion(id, true).unwrap());
    }

    #[test]
    fn purge_all_reports_and_empties() {
        let (_d, s) = open();
        s.insert_dictation(&rec(1, "a"), &DictationContext::default())
            .unwrap();
        s.upsert_confusion("a", "b", None, 1).unwrap();
        let rep = s.purge_all().unwrap();
        assert_eq!(rep.dictations, 1);
        assert_eq!(rep.confusions, 1);
        assert_eq!(rep.clips, vec!["raw/1.wav".to_string()]);
        assert_eq!(s.count_dictations().unwrap(), 0);
        assert!(s.list_confusions().unwrap().is_empty());
    }

    #[test]
    fn purge_older_than_respects_cutoff_and_zero() {
        let (_d, s) = open();
        let day = DAY_MS;
        s.insert_dictation(&rec(day, "old"), &DictationContext::default())
            .unwrap();
        s.insert_dictation(&rec(9 * day, "new"), &DictationContext::default())
            .unwrap();
        s.upsert_confusion("a", "b", None, 1).unwrap();
        assert_eq!(
            s.purge_older_than(0, 10 * day).unwrap(),
            PurgeReport::default()
        );
        let rep = s.purge_older_than(5, 10 * day).unwrap();
        assert_eq!(rep.dictations, 1);
        assert_eq!(rep.clips.len(), 1);
        assert_eq!(s.count_dictations().unwrap(), 1);
        assert_eq!(s.list_confusions().unwrap().len(), 1);
        // now < days*DAY must not underflow
        assert_eq!(s.purge_older_than(100, 5).unwrap().dictations, 0);
    }

    #[test]
    fn export_jsonl_verified_only() {
        let (_d, s) = open();
        let a = s
            .insert_dictation(&rec(1, "one"), &DictationContext::default())
            .unwrap()
            .unwrap();
        s.insert_dictation(&rec(2, "two"), &DictationContext::default())
            .unwrap();
        s.set_verified(a, "One!").unwrap();
        let mut buf = Vec::new();
        assert_eq!(s.export_jsonl(&mut buf).unwrap(), 1);
        let text = String::from_utf8(buf).unwrap();
        assert_eq!(text.lines().count(), 1);
        let v: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(v["rawAsr"], "one");
        assert_eq!(v["verified"], "One!");
        assert_eq!(v["category"], "codeEditor");
    }

    #[test]
    fn clips_to_delete_oldest_first_until_under_cap() {
        let f = |n: &str, size: u64, m: Millis| (PathBuf::from(n), size, m);
        let files = vec![f("c", 40, 30), f("a", 40, 10), f("b", 40, 20)];
        assert!(clips_to_delete(&files, 120).is_empty());
        assert_eq!(clips_to_delete(&files, 100), vec![PathBuf::from("a")]);
        assert_eq!(
            clips_to_delete(&files, 50),
            vec![PathBuf::from("a"), PathBuf::from("b")]
        );
        assert_eq!(clips_to_delete(&files, 0).len(), 3);
        assert!(clips_to_delete(&[], 0).is_empty());
    }
}
