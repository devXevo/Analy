use crate::collector::Sample;
use crate::config::Config;
use crate::theme::{self, Theme};
use anyhow::Result;
use chrono::{DateTime, Local};
use rusqlite::{params, Connection};
use std::path::Path;

pub struct Store {
    pub conn: Connection,
    // Session row is inserted/updated in the DB on every sample, so a crash
    // loses at most one poll interval -- flush() only drops the pointer.
    open: Option<OpenSession>,
    // Single-sample sessions whose prune DELETE failed (e.g. SQLITE_BUSY),
    // remembered so a later close retries instead of losing the deletion
    // when `open` is replaced by the next session.
    pending_prune: Vec<i64>,
}

struct OpenSession {
    id: i64,
    exe_path: String,
    last_ts: DateTime<Local>,
    samples: u32,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS preferences (
               key TEXT PRIMARY KEY,
               value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS apps (
               id INTEGER PRIMARY KEY,
               exe_path TEXT UNIQUE NOT NULL,
               exe_name TEXT NOT NULL,
               category TEXT NOT NULL DEFAULT 'Uncategorized',
               first_seen TEXT NOT NULL,
               last_seen TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
               id INTEGER PRIMARY KEY,
               app_id INTEGER NOT NULL REFERENCES apps(id),
               title TEXT,
               started_at TEXT NOT NULL,
               ended_at TEXT NOT NULL,
               seconds INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_sessions_time ON sessions(started_at);",
        )?;
        Ok(Store {
            conn,
            open: None,
            pending_prune: Vec::new(),
        })
    }

    pub fn load_theme(&self) -> Result<&'static Theme> {
        use rusqlite::OptionalExtension;
        let saved: Option<String> = self
            .conn
            .query_row("SELECT value FROM preferences WHERE key='theme'", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(saved
            .as_deref()
            .and_then(theme::find)
            .unwrap_or(&theme::THEMES[0]))
    }

    pub fn save_theme(&self, theme: &Theme) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO preferences (key,value) VALUES ('theme',?1)",
            [theme.name],
        )?;
        Ok(())
    }

    pub fn ingest(&mut self, s: &Sample, cfg: &Config) -> Result<()> {
        if s.idle_secs > cfg.idle_after_secs {
            self.close_open();
            return Ok(());
        }
        let now = s.ts.format("%Y-%m-%dT%H:%M:%S").to_string();
        let category = cfg.category_for(&s.exe_name);
        self.conn.execute(
            "INSERT INTO apps (exe_path, exe_name, category, first_seen, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(exe_path) DO UPDATE SET category = excluded.category, last_seen = excluded.last_seen",
            params![s.exe_path, s.exe_name, category, now],
        )?;
        let app_id: i64 = self.conn.query_row(
            "SELECT id FROM apps WHERE exe_path = ?1",
            params![s.exe_path],
            |r| r.get(0),
        )?;

        // Window must cover the configured poll interval (min 10s, else a
        // poll_secs=30 config would fragment and prune every session).
        let window = (cfg.poll_secs as i64 * 2).max(10);
        let extend = match &self.open {
            Some(o) => o.exe_path == s.exe_path && (s.ts - o.last_ts).num_seconds() <= window,
            None => false,
        };
        let title: Option<&str> = if cfg.store_titles {
            Some(&s.title)
        } else {
            None
        };
        if extend {
            let o = self.open.as_mut().expect("extend implies open session");
            self.conn.execute(
                "UPDATE sessions SET ended_at = ?1, title = ?2,
                   seconds = CAST((julianday(?1) - julianday(started_at)) * 86400 + 0.5 AS INTEGER)
                 WHERE id = ?3",
                params![now, title, o.id],
            )?;
            o.last_ts = s.ts;
            o.samples += 1;
        } else {
            self.close_open();
            self.conn.execute(
                "INSERT INTO sessions (app_id, title, started_at, ended_at, seconds)
                 VALUES (?1, ?2, ?3, ?3, 0)",
                params![app_id, title, now],
            )?;
            self.open = Some(OpenSession {
                id: self.conn.last_insert_rowid(),
                exe_path: s.exe_path.clone(),
                last_ts: s.ts,
                samples: 1,
            });
        }
        Ok(())
    }

    /// Drop the open session, deleting its row if it was seen for a single
    /// poll only, so one-off glances don't inflate app counts. Sample count,
    /// not the (float-derived) seconds value, decides: a genuine two-poll
    /// session can truncate to 0s and must be preserved.
    fn close_open(&mut self) {
        // Retry prunes remembered from earlier failures first.
        let pending = std::mem::take(&mut self.pending_prune);
        for id in pending {
            if self
                .conn
                .execute("DELETE FROM sessions WHERE id = ?1", params![id])
                .is_err()
            {
                self.pending_prune.push(id);
            }
        }
        // If this session's prune DELETE fails (e.g. SQLITE_BUSY), remember
        // its id for the next close instead of losing the deletion when
        // `open` is replaced. Errors are not propagated: crashing the TUI
        // over a cosmetic 0s-row prune is worse than the row surviving.
        if let Some(o) = &self.open {
            if o.samples < 2
                && self
                    .conn
                    .execute("DELETE FROM sessions WHERE id = ?1", params![o.id])
                    .is_err()
                && !self.pending_prune.contains(&o.id)
            {
                self.pending_prune.push(o.id);
            }
        }
        self.open = None;
    }

    /// Session-boundary event from the collector (host foreground): close the
    /// current session without recording anything.
    pub fn close_session(&mut self) {
        self.close_open();
    }

    pub fn flush(&mut self) {
        self.close_open();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample(exe: &str, ts: chrono::DateTime<Local>) -> Sample {
        Sample {
            exe_path: format!(r"C:\Apps\{exe}"),
            exe_name: exe.into(),
            title: String::new(),
            idle_secs: 0,
            ts,
        }
    }

    #[test]
    fn single_poll_glance_leaves_no_zero_second_session() {
        let dir = std::env::temp_dir().join("win-analytics-test-store");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        let cfg = Config::default();
        let t0 = Local.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
        store.ingest(&sample("glance.exe", t0), &cfg).unwrap();
        store
            .ingest(&sample("real.exe", t0 + chrono::Duration::seconds(2)), &cfg)
            .unwrap();
        store
            .ingest(&sample("real.exe", t0 + chrono::Duration::seconds(4)), &cfg)
            .unwrap();
        store.flush();
        let names: Vec<String> = {
            let mut stmt = store
                .conn
                .prepare(
                    "SELECT a.exe_name FROM sessions s JOIN apps a ON a.id=s.app_id \
                     ORDER BY s.started_at",
                )
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(names, ["real.exe"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_secs_30_samples_extend_one_session() {
        let dir = std::env::temp_dir().join("win-analytics-test-store30");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        let cfg = Config {
            poll_secs: 30,
            ..Config::default()
        };
        let t0 = Local.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
        for off in [0, 30, 60] {
            store
                .ingest(&sample("real.exe", t0 + chrono::Duration::seconds(off)), &cfg)
                .unwrap();
        }
        store.flush();
        let (count, secs): (i64, i64) = store
            .conn
            .query_row("SELECT COUNT(*), COALESCE(SUM(seconds),0) FROM sessions", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((count, secs), (1, 60));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_prune_is_preserved_and_retried_on_next_close() {
        let dir = std::env::temp_dir().join("win-analytics-test-store-retry");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let mut store = Store::open(&db).unwrap();
        let cfg = Config::default();
        let t0 = Local.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
        store.ingest(&sample("glance.exe", t0), &cfg).unwrap();
        assert!(store.open.is_some());

        // Hold an exclusive lock so the pruning DELETE fails with SQLITE_BUSY.
        let other = Connection::open(&db).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        store.close_session();
        assert!(
            store.pending_prune.len() == 1,
            "failed DELETE must remember the session for retry"
        );

        other.execute_batch("ROLLBACK;").unwrap();
        drop(other);
        // The next ingest's close retries the remembered prune, even though
        // the failed-prune session is no longer in `open`.
        store
            .ingest(&sample("real.exe", t0 + chrono::Duration::seconds(2)), &cfg)
            .unwrap();
        assert!(
            store.pending_prune.is_empty(),
            "ingest must retry the remembered prune"
        );
        store
            .ingest(&sample("real.exe", t0 + chrono::Duration::seconds(4)), &cfg)
            .unwrap();
        store.flush();
        let count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "only the real session survives");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
