//! SQLite-backed command history for zshrs.
//!
//! **zshrs-original infrastructure with strong C-zsh ancestry.** C
//! zsh keeps history in a flat file (`Src/hist.c::savehistfile()`)
//! and an in-memory linked list of `Histent` entries. zshrs
//! replaces both with a SQLite database for two reasons: (1) FTS5
//! full-text search makes fzf-style fuzzy matching microsecond-
//! latency vs zsh's `O(N)` linear scan, (2) frequency / recency /
//! per-directory tracking can layer on top of the same row without
//! parallel files. The interactive surface (the `fc` builtin,
//! `$HISTFILE` semantics, `setopt SHARE_HISTORY` etc.) preserves
//! the C source's behavior — we just swap the storage backend.
//!
//! Features:
//! - Persistent history across sessions
//! - Frequency and recency tracking
//! - FTS5 full-text search for fzf-style matching
//! - Per-directory history context
//! - Deduplication with timestamp updates

use rusqlite::{params, Connection};
use std::io::Read;
use std::io::Write as _;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// SQLite-backed history engine.
/// Replaces the in-memory `histent` doubly-linked list +
/// `histfile` flat-file pair from Src/hist.c — same logical
/// history but with FTS5 search, frequency tracking, and
/// per-directory context.
pub struct HistoryEngine {
    /// `conn` field.
    conn: Connection,
    /// Whether finished commands are appended to the flat text mirror at
    /// `text_path()`. Only the on-disk engine writes it; an in-memory
    /// engine must never touch the user's `$ZSHRS_HOME`.
    mirror_text: bool,
}

/// One history record.
/// Port of `struct histent` from Src/zsh.h (`text` / `stim` /
/// `ftim` fields) plus zshrs additions (`exit_code`, `cwd`,
/// `frequency`, `duration_ms`) the SQLite schema captures from
/// the `precmd`/`preexec` hooks.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    /// `id` field.
    pub id: i64,
    /// `command` field.
    pub command: String,
    /// `timestamp` field.
    pub timestamp: i64,
    /// `duration_ms` field.
    pub duration_ms: Option<i64>,
    /// `exit_code` field.
    pub exit_code: Option<i32>,
    /// `cwd` field.
    pub cwd: Option<String>,
    /// `frequency` field.
    pub frequency: u32,
}

impl HistoryEngine {
    /// `new` — see implementation.
    pub fn new() -> rusqlite::Result<Self> {
        let path = Self::db_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }

        // Open (and materialize the WAL/SHM side files) with the low fds held,
        // so sqlite's descriptors land above the script's range. sqlite caches
        // the fd NUMBER internally, so this cannot be fixed up after the open —
        // it has to land high in the first place. See crate::lowfd.
        let _lowfd = crate::lowfd::LowFdGuard::new();
        let conn = Connection::open(&path)?;
        // Many shells (one per pane) share this file. The default rollback
        // journal + FULL sync made every writer take an exclusive lock and
        // fsync twice, so a burst of concurrent commands stalled each other
        // for up to the busy timeout (measured: 16 writers, p95 90 ms, max
        // 1.8 s per command). WAL lets readers (autosuggest, search) run
        // beside a writer and NORMAL sync drops the per-commit fsync.
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.pragma_update(None, "synchronous", "NORMAL").ok();
        crate::startup_trace::mark("hist: sqlite open");
        // c:Src/utils.c:2007-2010 — every descriptor the shell takes for
        // itself is recorded as `FDT_INTERNAL`. SQLite never hands back a
        // descriptor, so the registration cannot ride along with the open
        // the way `movefd` does; sweep for it instead.
        crate::lowfd::register_internal_fds();
        let engine = Self { conn, mirror_text: true };
        engine.init_schema()?;
        crate::startup_trace::mark("hist: init_schema");
        // The exact row count is a `SELECT COUNT(*)` — a full table scan that
        // costs ~37 ms on a 775k-row / 1.2 GB history and ran on EVERY shell
        // start purely to fill in this log line (measured with
        // `ZSHRS_STARTUP_TRACE=1`: it was the single largest item in
        // time-to-first-prompt). `MAX(rowid)` answers from the b-tree's
        // rightmost leaf instead — O(depth), and equal to the count until rows
        // are deleted, which is why it is reported as an ESTIMATE. Callers
        // that need the true number (the `--doctor` report, `fc -l` bounds)
        // still call `count()`.
        let est = engine.count_estimate().unwrap_or(0);
        crate::startup_trace::mark("hist: count estimate");
        let db_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        tracing::info!(
            entries_est = est,
            db_bytes = db_size,
            path = %path.display(),
            "history: sqlite opened"
        );

        // Rehydrate the flat text mirror from the sqlite index when
        // the text file is missing or stale (size 0 with a populated
        // db). Cheap: one-shot chronological dump, no FTS / no joins.
        crate::startup_trace::mark("hist: metadata + log");
        if let Err(e) = engine.rehydrate_text_if_stale() {
            tracing::warn!(?e, "history: failed to rehydrate text mirror; continuing");
        }
        crate::startup_trace::mark("hist: rehydrate_text_if_stale");
        Ok(engine)
    }
    /// `in_memory` — see implementation.
    pub fn in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let engine = Self { conn, mirror_text: false };
        engine.init_schema()?;
        Ok(engine)
    }

    /// `$ZSHRS_HOME/zshrs_history.db` — sqlite index that powers FTS5
    /// search, frequency tracking, dedup. Hidden under `.db` so the
    /// user-facing artifact is the flat-text mirror at
    /// `zshrs_history` (see `text_path`), zsh-compatible so muscle
    /// memory + `cat` / `grep` / external history tools all keep
    /// working.
    ///
    /// The daemon owns its OWN history db at `~/.zshrs/history.db`
    /// (different schema, daemon-only writer); shells append to it via
    /// `history_append` IPC. This shell-side db is the fallback path
    /// used when the daemon is absent.
    pub fn db_path() -> PathBuf {
        Self::root().join("zshrs_history.db")
    }

    /// `$ZSHRS_HOME/zshrs_history` — flat text mirror, one line per
    /// command in zsh extended-history format:
    ///
    /// ```text
    /// : <unix_ts>:<duration>;<command>
    /// ```
    ///
    /// A newline inside a multi-line command is written as a backslash
    /// followed by the newline, so one record can span several physical
    /// lines (`zsh/Src/hist.c:savehistfile`). Each record is appended
    /// once, by `update_last`, when the command has finished and its
    /// duration is known; the file is never rewritten in place, so
    /// concurrent shells cannot clobber each other's records. The sqlite
    /// index at `zshrs_history.db` is the query side; a missing or empty
    /// text file is rehydrated from it on open.
    pub fn text_path() -> PathBuf {
        Self::root().join("zshrs_history")
    }

    fn root() -> PathBuf {
        if let Some(custom) = std::env::var_os("ZSHRS_HOME") {
            PathBuf::from(custom)
        } else {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".zshrs")
        }
    }

    fn init_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(r#"
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY,
                command TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                duration_ms INTEGER,
                exit_code INTEGER,
                cwd TEXT,
                frequency INTEGER DEFAULT 1
            );

            CREATE INDEX IF NOT EXISTS idx_history_timestamp ON history(timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_history_cwd ON history(cwd);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_history_command ON history(command);

            CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
                command,
                content='history',
                content_rowid='id',
                tokenize='trigram'
            );

            CREATE TRIGGER IF NOT EXISTS history_ai AFTER INSERT ON history BEGIN
                INSERT INTO history_fts(rowid, command) VALUES (new.id, new.command);
            END;

            CREATE TRIGGER IF NOT EXISTS history_ad AFTER DELETE ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, command) VALUES('delete', old.id, old.command);
            END;

            CREATE TRIGGER IF NOT EXISTS history_au AFTER UPDATE OF command ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, command) VALUES('delete', old.id, old.command);
                INSERT INTO history_fts(rowid, command) VALUES (new.id, new.command);
            END;
        "#)?;
        self.migrate_fts_update_trigger()?;
        Ok(())
    }

    /// The FTS index only covers `command`, so `history_au` must only
    /// re-index when that column changes. Databases created before this
    /// had `AFTER UPDATE ON history`, which deleted and re-inserted the
    /// row's trigram entries on every `update_last` (duration/exit stamp
    /// at each prompt) and every dedup bump in `add` (timestamp,
    /// frequency, cwd). Replace that trigger once; the schema is left
    /// untouched when it is already current, so concurrent shells do not
    /// rewrite it on every open.
    fn migrate_fts_update_trigger(&self) -> rusqlite::Result<()> {
        let sql: Option<String> = self
            .conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = 'history_au'",
                [],
                |row| row.get(0),
            )
            .ok();
        if sql.is_some_and(|s| s.contains("UPDATE OF command")) {
            return Ok(());
        }
        self.conn.execute_batch(r#"
            BEGIN IMMEDIATE;
            DROP TRIGGER IF EXISTS history_au;
            CREATE TRIGGER history_au AFTER UPDATE OF command ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, command) VALUES('delete', old.id, old.command);
                INSERT INTO history_fts(rowid, command) VALUES (new.id, new.command);
            END;
            COMMIT;
        "#)
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// Add a command to history, updating frequency if it already exists
    pub fn add(&self, command: &str, cwd: Option<&str>) -> rusqlite::Result<i64> {
        let command = command.trim();
        if command.is_empty() || command.starts_with(' ') {
            return Ok(0);
        }

        let now = Self::now();

        // Try to update existing entry
        let updated = self.conn.execute(
            "UPDATE history SET timestamp = ?1, frequency = frequency + 1, cwd = COALESCE(?2, cwd)
             WHERE command = ?3",
            params![now, cwd, command],
        )?;

        if updated > 0 {
            // Return the existing ID
            let id: i64 = self.conn.query_row(
                "SELECT id FROM history WHERE command = ?1",
                params![command],
                |row| row.get(0),
            )?;
            return Ok(id);
        }

        // Insert new entry
        self.conn.execute(
            "INSERT INTO history (command, timestamp, cwd) VALUES (?1, ?2, ?3)",
            params![command, now, cwd],
        )?;

        Ok(self.conn.last_insert_rowid())
    }

    /// Update the duration and exit code of the last command
    pub fn update_last(&self, id: i64, duration_ms: i64, exit_code: i32) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE history SET duration_ms = ?1, exit_code = ?2 WHERE id = ?3",
            params![duration_ms, exit_code, id],
        )?;

        if !self.mirror_text {
            return Ok(());
        }
        // Append the finished command to the flat text mirror, once, now
        // that its duration is known. Best-effort: a failed write must not
        // fail the sqlite update. The command is looked up by id because
        // `add` may have deduplicated onto an existing row.
        if let Ok((ts, command)) = self.conn.query_row(
            "SELECT timestamp, command FROM history WHERE id = ?1",
            params![id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        ) {
            let duration_secs = (duration_ms / 1000).max(0);
            if let Err(e) = append_text_line(ts, duration_secs, &command) {
                tracing::warn!(?e, "history: text mirror append failed");
            }
        }
        Ok(())
    }

    /// If the text mirror is missing or empty but the sqlite db has
    /// entries, dump the db chronologically into the text file. Used
    /// by `new()` after the first-time rename migration so users get
    /// the full backlog in the user-facing text file from day one.
    fn rehydrate_text_if_stale(&self) -> rusqlite::Result<()> {
        let text = Self::text_path();
        let text_size = std::fs::metadata(&text).map(|m| m.len()).unwrap_or(0);
        if text_size > 0 {
            return Ok(());
        }
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?;
        if count == 0 {
            return Ok(());
        }
        let mut stmt = self.conn.prepare(
            "SELECT timestamp, COALESCE(duration_ms, 0), command \
             FROM history ORDER BY timestamp ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&text)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let mut w = std::io::BufWriter::new(file);
        let mut written: u64 = 0;
        for row in rows {
            let (ts, dur_ms, cmd) = row?;
            let line = format_text_line(ts, (dur_ms / 1000).max(0), &cmd);
            w.write_all(line.as_bytes())
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            written += 1;
        }
        w.flush()
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        tracing::info!(
            entries = written,
            path = %text.display(),
            "history: rehydrated text mirror from sqlite index"
        );
        Ok(())
    }

    /// Search history with FTS5 (fuzzy/substring matching)
    pub fn search(&self, query: &str, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        if query.is_empty() {
            return self.recent(limit);
        }

        // Escape special FTS5 characters and use prefix matching
        let escaped = query.replace('"', "\"\"");
        let fts_query = format!("\"{}\"*", escaped);

        let mut stmt = self.conn.prepare(
            r#"SELECT h.id, h.command, h.timestamp, h.duration_ms, h.exit_code, h.cwd, h.frequency
               FROM history h
               JOIN history_fts f ON h.id = f.rowid
               WHERE history_fts MATCH ?1
               ORDER BY h.frequency DESC, h.timestamp DESC
               LIMIT ?2"#,
        )?;

        let entries = stmt.query_map(params![fts_query, limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            })
        })?;

        entries.collect()
    }

    /// Search history with prefix matching (for up-arrow completion)
    pub fn search_prefix(&self, prefix: &str, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        if prefix.is_empty() {
            return self.recent(limit);
        }

        let mut stmt = self.conn.prepare(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               WHERE command LIKE ?1 || '%' ESCAPE '\'
               ORDER BY timestamp DESC
               LIMIT ?2"#,
        )?;

        // Escape SQL LIKE special chars
        let escaped = prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");

        let entries = stmt.query_map(params![escaped, limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            })
        })?;

        entries.collect()
    }

    /// Case-SENSITIVE prefix probe for the per-keystroke ZLE paths
    /// (autosuggest, up-arrow search). Uses GLOB, which is case-sensitive and
    /// therefore eligible for the SQLite prefix optimization over
    /// `idx_history_command` (BINARY collation). `search_prefix`'s LIKE is
    /// case-insensitive by default and CANNOT use that index — at 500k+ rows
    /// it full-scans, which is far too slow to run on every keystroke.
    pub fn search_prefix_cs(
        &self,
        prefix: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<HistoryEntry>> {
        if prefix.is_empty() {
            return self.recent(limit);
        }

        let mut stmt = self.conn.prepare_cached(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               WHERE command GLOB ?1
               ORDER BY timestamp DESC
               LIMIT ?2"#,
        )?;

        // Escape GLOB metachars via character classes ('[' first — the
        // replacement brackets must not themselves get re-escaped).
        let escaped = prefix
            .replace('[', "[[]")
            .replace('*', "[*]")
            .replace('?', "[?]");
        let pattern = format!("{escaped}*");

        let entries = stmt.query_map(params![pattern, limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            })
        })?;

        entries.collect()
    }

    /// Get recent history entries
    pub fn recent(&self, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               ORDER BY timestamp DESC
               LIMIT ?1"#,
        )?;

        let entries = stmt.query_map(params![limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            })
        })?;

        entries.collect()
    }

    /// Get history for a specific directory
    pub fn for_directory(&self, cwd: &str, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               WHERE cwd = ?1
               ORDER BY frequency DESC, timestamp DESC
               LIMIT ?2"#,
        )?;

        let entries = stmt.query_map(params![cwd, limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            })
        })?;

        entries.collect()
    }

    /// Remove every history record whose command satisfies `drop`, from the sqlite index and
    /// from the text file (which is the authoritative store and is rewritten whole, keeping
    /// the other records byte for byte). Returns how many commands were dropped.
    pub fn forget(&self, drop: &dyn Fn(&str) -> bool) -> std::io::Result<usize> {
        let io = |e: rusqlite::Error| std::io::Error::other(e.to_string());
        let mut ids = Vec::new();
        {
            let mut q = self.conn.prepare("SELECT id, command FROM history").map_err(io)?;
            let rows = q
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(io)?;
            for row in rows.flatten() {
                if drop(&row.1) {
                    ids.push(row.0);
                }
            }
        }
        for id in &ids {
            self.delete(*id).map_err(io)?;
        }
        let path = Self::text_path();
        let Ok(text) = std::fs::read_to_string(&path) else { return Ok(ids.len()) };
        let mut kept = String::new();
        let mut record = String::new();
        let mut command = String::new();
        let mut flush = |record: &mut String, command: &mut String, kept: &mut String| {
            if !record.is_empty() && !drop(&unescape_text_command(command.trim_end_matches('\n'))) {
                kept.push_str(record);
            }
            record.clear();
            command.clear();
        };
        for line in text.split_inclusive('\n') {
            let starts_record = line.strip_prefix(": ").is_some_and(|r| {
                r.split_once(';').is_some_and(|(head, _)| {
                    head.split_once(':').is_some_and(|(a, b)| {
                        !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.trim_start_matches('-').bytes().all(|c| c.is_ascii_digit())
                    })
                })
            });
            let continues = record.ends_with("\\\n");
            if starts_record && !continues {
                flush(&mut record, &mut command, &mut kept);
                command.push_str(line.split_once(';').map_or("", |(_, c)| c));
            } else {
                command.push_str(line);
            }
            record.push_str(line);
        }
        flush(&mut record, &mut command, &mut kept);
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, kept)?;
        std::fs::rename(&tmp, &path)?;
        Ok(ids.len())
    }

    /// Delete a history entry
    pub fn delete(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Clear all history
    pub fn clear(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    /// Get total history count
    pub fn count(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
    }

    /// Row-count ESTIMATE that does not scan the table.
    ///
    /// `MAX(rowid)` is resolved by descending to the rightmost leaf of the
    /// rowid b-tree, so it is independent of table size where `COUNT(*)` is
    /// linear in it (37 ms at 775k rows). It equals the true count for an
    /// append-only history and over-reports by the number of deleted rows
    /// otherwise — good enough for a log line, never used for arithmetic on
    /// history events.
    pub fn count_estimate(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT IFNULL(MAX(rowid), 0) FROM history", [], |row| {
                row.get(0)
            })
    }

    /// Get entry by index from end (0 = most recent, like !-1)
    pub fn get_by_offset(&self, offset: usize) -> rusqlite::Result<Option<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               ORDER BY timestamp DESC
               LIMIT 1 OFFSET ?1"#,
        )?;

        let mut rows = stmt.query(params![offset as i64])?;
        if let Some(row) = rows.next()? {
            Ok(Some(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            }))
        } else {
            Ok(None)
        }
    }

    /// Get entry by absolute history number (like !123)
    pub fn get_by_number(&self, num: i64) -> rusqlite::Result<Option<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT id, command, timestamp, duration_ms, exit_code, cwd, frequency
               FROM history
               WHERE id = ?1"#,
        )?;

        let mut rows = stmt.query(params![num])?;
        if let Some(row) = rows.next()? {
            Ok(Some(HistoryEntry {
                id: row.get(0)?,
                command: row.get(1)?,
                timestamp: row.get(2)?,
                duration_ms: row.get(3)?,
                exit_code: row.get(4)?,
                cwd: row.get(5)?,
                frequency: row.get(6)?,
            }))
        } else {
            Ok(None)
        }
    }
}

// ---------------------------------------------------------------------
// Interactive-session sink — the SQLite index is zshrs's DEFAULT
// history store; the flat $HISTFILE path in ported hist.rs stays fully
// functional for users who override via HISTFILE/SAVEHIST. `hend()`
// (src/ported/hist.rs) calls `history_sqlite_add` for every accepted
// interactive line (same accept policy as the $HISTFILE write:
// HIST_TMPSTORE / HIST_NOWRITE excluded); `preprompt()`
// (src/ported/utils.rs) calls `history_sqlite_finish` right after
// execode returns to stamp duration + exit status and append the text
// mirror record. Non-interactive runs (`-c`, scripts) never reach it,
// as zsh records no history for them (c:Src/hist.c:1120). Thread-local because
// rusqlite::Connection is !Sync; the interactive loop is
// single-threaded on the main thread.
// ---------------------------------------------------------------------

thread_local! {
    /// Lazily-opened engine for the interactive loop. Outer Option =
    /// "tried to open yet?", inner Option = open result (None when the
    /// db can't be opened — sink becomes a no-op, never an error).
    static SESSION_HISTORY: std::cell::RefCell<Option<Option<HistoryEngine>>> =
        const { std::cell::RefCell::new(None) };
    /// Row id + start instant of the line whose command is currently
    /// executing, armed by `history_sqlite_add`, consumed by
    /// `history_sqlite_finish`.
    static HIST_PENDING: std::cell::Cell<Option<(i64, std::time::Instant)>> =
        const { std::cell::Cell::new(None) };
}

pub fn with_session_engine<R>(f: impl FnOnce(&HistoryEngine) -> R) -> Option<R> {
    SESSION_HISTORY.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(HistoryEngine::new().ok());
        }
        slot.as_ref().unwrap().as_ref().map(f)
    })
}

/// Whether this shell may write `$HISTFILE`. `$HISTFILE` is zsh's file:
/// zshrs keeps its own history in the SQLite index + text mirror and
/// writes `$HISTFILE` only in `--zsh` mode, where it stands in for zsh.
/// Sharing the file let zshrs's writes clobber zsh's history. `--fish` runs
/// in zsh's mode with fish's personality, and fish keeps its own history: it
/// neither reads `$HISTFILE` as its history nor writes it.
pub fn histfile_writable() -> bool {
    crate::IS_ZSH_MODE.load(std::sync::atomic::Ordering::Relaxed) && !crate::extensions::emulation_startup::fish_mode()
}

/// Whether `path` names the file `$HISTFILE` points at. Compared through
/// `canonicalize` when both exist, so `~/x` vs a symlinked spelling of
/// the same file still matches.
pub fn is_histfile(path: &str) -> bool {
    let Some(hf) = crate::ported::params::getsparam("HISTFILE").filter(|h| !h.is_empty()) else {
        return false;
    };
    if hf == path {
        return true;
    }
    match (std::fs::canonicalize(&hf), std::fs::canonicalize(path)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// One unit of work for the history writer thread.
enum WriterJob {
    /// A line was accepted at `at`.
    Add { line: String, cwd: Option<String>, at: std::time::Instant },
    /// The command armed by the last `Add` finished at `at`.
    Finish { exit_code: i32, at: std::time::Instant },
    /// Reply on the channel once every earlier job is done.
    Flush(std::sync::mpsc::Sender<()>),
}

/// Sender to the shell's history writer thread, started on first use.
/// `None` inside means the thread could not start and writes stay inline.
static HISTORY_WRITER: std::sync::OnceLock<Option<std::sync::Mutex<std::sync::mpsc::Sender<WriterJob>>>> =
    std::sync::OnceLock::new();

/// The writer owns its own connection, opened here on the calling (main)
/// thread so sqlite's descriptors land where `lowfd` puts them. Every sqlite
/// write the prompt used to wait for (the UNIQUE-index probe, the FTS5
/// trigram insert, the duration update, two commits) now runs beside it.
fn history_writer() -> Option<&'static std::sync::Mutex<std::sync::mpsc::Sender<WriterJob>>> {
    HISTORY_WRITER
        .get_or_init(|| {
            let engine = HistoryEngine::new().ok()?;
            let (tx, rx) = std::sync::mpsc::channel::<WriterJob>();
            crate::signal_thread::spawn_with(
                std::thread::Builder::new().name("history-writer".into()),
                move || {
                    let mut pending: Option<(i64, std::time::Instant)> = None;
                    for job in rx {
                        match job {
                            WriterJob::Add { line, cwd, at } => {
                                pending = engine.add(&line, cwd.as_deref()).ok().map(|id| (id, at));
                            }
                            WriterJob::Finish { exit_code, at } => {
                                if let Some((id, start)) = pending.take() {
                                    let dur = at.duration_since(start).as_millis() as i64;
                                    let _ = engine.update_last(id, dur, exit_code);
                                }
                            }
                            WriterJob::Flush(done) => {
                                let _ = done.send(());
                            }
                        }
                    }
                })
                .ok()?;
            Some(std::sync::Mutex::new(tx))
        })
        .as_ref()
}

fn send_writer_job(job: WriterJob) -> bool {
    history_writer()
        .and_then(|tx| tx.lock().ok().map(|tx| tx.send(job).is_ok()))
        .unwrap_or(false)
}

/// Wait (bounded) for the writer to drain, so a shell that exits right after
/// its last command still records it.
pub fn history_sqlite_flush() {
    if HISTORY_WRITER.get().is_none_or(|w| w.is_none()) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if send_writer_job(WriterJob::Flush(tx)) {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
    }
}

/// Append an accepted interactive line to the SQLite history index
/// (+ text mirror) and arm the pending row for `history_sqlite_finish`.
/// The write happens on the history writer thread; the prompt does not wait.
pub fn history_sqlite_add(line: &str) {
    let cwd = std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().to_string());
    let at = std::time::Instant::now();
    if send_writer_job(WriterJob::Add { line: line.to_string(), cwd: cwd.clone(), at }) {
        HIST_PENDING.with(|p| p.set(Some((-1, at))));
        return;
    }
    let id = with_session_engine(|e| e.add(line, cwd.as_deref()).ok()).flatten();
    if let Some(id) = id {
        HIST_PENDING.with(|p| p.set(Some((id, at))));
    }
}

/// Stamp duration + exit status onto the row `history_sqlite_add`
/// armed. No-op when nothing is pending.
pub fn history_sqlite_finish(exit_code: i32) {
    let Some((id, start)) = HIST_PENDING.with(|p| p.take()) else {
        return;
    };
    let at = std::time::Instant::now();
    // id -1 marks a line the writer thread owns.
    if id == -1 && send_writer_job(WriterJob::Finish { exit_code, at }) {
        return;
    }
    let dur = at.duration_since(start).as_millis() as i64;
    let _ = with_session_engine(|e| e.update_last(id, dur, exit_code));
}

/// Detect whether `path` is a sqlite database by sniffing the magic
/// header (first 16 bytes start with `SQLite format 3\0`). Errors /
/// short files / unknown content all return false (safe default —
/// leave unknown content alone).
fn is_sqlite_file(path: &std::path::Path) -> bool {
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut header = [0u8; 16];
    if f.read_exact(&mut header).is_err() {
        return false;
    }
    &header == b"SQLite format 3\0"
}

/// The inverse of the escaping [`format_text_line`] applies: `\\` is a backslash and a
/// backslash before a newline is the newline.
fn unescape_text_command(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.peek() {
                Some('\\') | Some('\n') => out.push(it.next().unwrap_or('\\')),
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Format one zsh-extended-history line:
///
/// ```text
/// : <unix_ts>:<duration>;<command>\n
/// ```
///
/// Multi-line commands escape literal `\n` to the two-character
/// sequence `\\n` so each entry stays on a single line; the unescape
/// is the inverse done at read time. Matches what zsh writes when
/// `EXTENDED_HISTORY` is set (zsh/Src/hist.c:savehistfile).
fn format_text_line(ts: i64, duration_secs: i64, command: &str) -> String {
    let escaped = command.replace('\\', "\\\\").replace('\n', "\\\n");
    format!(": {}:{};{}\n", ts, duration_secs, escaped)
}

/// Append one line to `$ZSHRS_HOME/zshrs_history`.
fn append_text_line(ts: i64, duration_secs: i64, command: &str) -> std::io::Result<()> {
    let path = HistoryEngine::text_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let line = format_text_line(ts, duration_secs, command);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    f.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `f` with `ZSHRS_HOME` pointed at a fresh temp dir, restoring the
    /// previous value afterwards. Caller holds `global_state_lock`.
    fn with_private_home(f: impl FnOnce(&std::path::Path)) {
        let dir = tempfile::tempdir().unwrap();
        let prev = std::env::var_os("ZSHRS_HOME");
        unsafe { std::env::set_var("ZSHRS_HOME", dir.path()) };
        f(dir.path());
        match prev {
            Some(v) => unsafe { std::env::set_var("ZSHRS_HOME", v) },
            None => unsafe { std::env::remove_var("ZSHRS_HOME") },
        }
    }

    #[test]
    fn text_mirror_appends_each_finished_command_once() {
        let _g = crate::test_util::global_state_lock();
        with_private_home(|home| {
            let engine = HistoryEngine {
                conn: Connection::open_in_memory().unwrap(),
                mirror_text: true,
            };
            engine.init_schema().unwrap();
            let multi = "for i in 1; do\n print $i\ndone";
            // A multi-line record spans three physical lines. The old
            // in-place rewrite of "the last line" re-wrote the whole record
            // over only its final line, duplicating the rest.
            let id = engine.add(multi, None).unwrap();
            engine.update_last(id, 1500, 0).unwrap();
            let id = engine.add("print two", None).unwrap();
            engine.update_last(id, 0, 0).unwrap();
            // A repeat deduplicates onto the first row. It must append its
            // own record, not overwrite `print two`, which is last on disk.
            let id = engine.add(multi, None).unwrap();
            engine.update_last(id, 0, 0).unwrap();

            let text = std::fs::read_to_string(home.join("zshrs_history")).unwrap();
            let bodies: Vec<&str> = text
                .lines()
                .map(|l| if l.starts_with(": ") { l.split_once(';').unwrap().1 } else { l })
                .collect();
            assert_eq!(
                bodies,
                [
                    "for i in 1; do\\",
                    " print $i\\",
                    "done",
                    "print two",
                    "for i in 1; do\\",
                    " print $i\\",
                    "done",
                ],
                "mirror was:\n{text}"
            );
            assert!(text.starts_with(": ") && text.lines().next().unwrap().contains(":1;"));
        });
    }

    /// A database created with the old `AFTER UPDATE ON history` trigger is
    /// migrated on open: stamping duration/exit then changes only the
    /// `history` row (no FTS delete + re-insert), a dedup bump likewise,
    /// and editing `command` itself still re-indexes the row.
    #[test]
    fn fts_update_trigger_fires_only_on_command_change() {
        let engine = HistoryEngine {
            conn: Connection::open_in_memory().unwrap(),
            mirror_text: false,
        };
        engine.init_schema().unwrap();
        engine
            .conn
            .execute_batch(
                "DROP TRIGGER history_au;
                 CREATE TRIGGER history_au AFTER UPDATE ON history BEGIN
                     INSERT INTO history_fts(history_fts, rowid, command) VALUES('delete', old.id, old.command);
                     INSERT INTO history_fts(rowid, command) VALUES (new.id, new.command);
                 END;",
            )
            .unwrap();
        engine.init_schema().unwrap();

        let id = engine.add("print alpha", None).unwrap();
        let before = engine.conn.total_changes();
        engine.update_last(id, 1200, 0).unwrap();
        assert_eq!(engine.conn.total_changes() - before, 1, "update_last touched FTS");

        let before = engine.conn.total_changes();
        assert_eq!(engine.add("print alpha", None).unwrap(), id);
        assert_eq!(engine.conn.total_changes() - before, 1, "dedup bump touched FTS");

        engine
            .conn
            .execute("UPDATE history SET command = 'print beta' WHERE id = ?1", params![id])
            .unwrap();
        let hits: i64 = engine
            .conn
            .query_row(
                "SELECT count(*) FROM history_fts WHERE history_fts MATCH '\"beta\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 1, "command edit was not re-indexed");
    }

    #[test]
    fn in_memory_engine_never_writes_text_mirror() {
        let _g = crate::test_util::global_state_lock();
        with_private_home(|home| {
            let engine = HistoryEngine::in_memory().unwrap();
            let id = engine.add("print scratch", None).unwrap();
            engine.update_last(id, 0, 0).unwrap();
            assert!(!home.join("zshrs_history").exists());
        });
    }

    #[test]
    fn forget_drops_matches_from_index_and_text_file() {
        let _g = crate::test_util::global_state_lock();
        with_private_home(|home| {
            let engine = HistoryEngine::new().unwrap();
            for c in ["echo keep", "echo secret", "ls -la"] {
                engine.add(c, None).unwrap();
            }
            let text = home.join("zshrs_history");
            std::fs::write(
                &text,
                ": 1:0;echo keep\n: 2:0;echo secret\n: 3:0;echo multi\\\nline secret\n: 4:0;ls -la\n",
            )
            .unwrap();
            let n = engine.forget(&|c| c.contains("secret")).unwrap();
            assert_eq!(n, 1);
            assert_eq!(
                std::fs::read_to_string(&text).unwrap(),
                ": 1:0;echo keep\n: 4:0;ls -la\n"
            );
            assert_eq!(engine.search("secret", 10).unwrap().len(), 0);
            assert_eq!(engine.search("keep", 10).unwrap().len(), 1);
        });
    }

    #[test]
    fn test_add_and_search() {
        let _g = crate::test_util::global_state_lock();
        let engine = HistoryEngine::in_memory().unwrap();

        engine.add("ls -la", Some("/home/user")).unwrap();
        engine.add("cd /tmp", Some("/home/user")).unwrap();
        engine.add("echo hello", Some("/tmp")).unwrap();

        // Use prefix search for short queries (trigram FTS5 needs 3+ chars)
        let results = engine.search_prefix("ls", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].command, "ls -la");
    }

    #[test]
    fn test_frequency_tracking() {
        let _g = crate::test_util::global_state_lock();
        let engine = HistoryEngine::in_memory().unwrap();

        engine.add("git status", None).unwrap();
        engine.add("git status", None).unwrap();
        engine.add("git status", None).unwrap();

        let results = engine.recent(10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].frequency, 3);
    }

    #[test]
    fn test_prefix_search() {
        let _g = crate::test_util::global_state_lock();
        let engine = HistoryEngine::in_memory().unwrap();

        engine.add("git status", None).unwrap();
        engine.add("git commit -m 'test'", None).unwrap();
        engine.add("grep foo bar", None).unwrap();

        let results = engine.search_prefix("git", 10).unwrap();
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn test_directory_history() {
        let _g = crate::test_util::global_state_lock();
        let engine = HistoryEngine::in_memory().unwrap();

        engine.add("make build", Some("/project")).unwrap();
        engine.add("cargo test", Some("/project")).unwrap();
        engine.add("ls", Some("/tmp")).unwrap();

        let results = engine.for_directory("/project", 10).unwrap();
        assert_eq!(results.len(), 2);
    }

    // ========================================================
    // format_text_line — zsh EXTENDED_HISTORY line emission
    // ========================================================

    #[test]
    fn format_text_line_emits_canonical_prefix() {
        let line = format_text_line(1_700_000_000, 5, "echo hi");
        assert_eq!(line, ": 1700000000:5;echo hi\n");
    }

    #[test]
    fn format_text_line_zero_duration_still_renders() {
        let line = format_text_line(0, 0, "true");
        assert_eq!(line, ": 0:0;true\n");
    }

    #[test]
    fn format_text_line_escapes_literal_backslash() {
        // `\` doubles so the inverse unescape recovers the original.
        let line = format_text_line(1, 0, r"\n");
        // Source `\n` → escaped `\\n`.
        assert!(
            line.ends_with(";\\\\n\n"),
            "expected backslash-escape, got: {:?}",
            line
        );
    }

    #[test]
    fn format_text_line_escapes_embedded_newline_to_backslash_newline() {
        // Multi-line commands escape literal newlines so each
        // logical entry stays on one disk line for read-back.
        let line = format_text_line(2, 1, "line1\nline2");
        // After replacement: `\\\n` = backslash then newline.
        assert!(
            line.contains("line1\\\nline2"),
            "expected escaped newline, got: {:?}",
            line
        );
        // Still terminates with one trailing real newline.
        assert!(line.ends_with('\n'));
    }

    #[test]
    fn format_text_line_handles_empty_command() {
        let line = format_text_line(42, 7, "");
        assert_eq!(line, ": 42:7;\n");
    }

    #[test]
    fn format_text_line_negative_duration_round_trips() {
        // Defensive: negative durations are unusual but represent
        // "duration unknown" sentinels in some pre-commit paths.
        let line = format_text_line(100, -1, "foo");
        assert_eq!(line, ": 100:-1;foo\n");
    }

    #[test]
    fn format_text_line_only_terminating_newline_present() {
        // Exactly one trailing `\n` regardless of command bytes.
        let line = format_text_line(1, 1, "abc");
        let nls = line.matches('\n').count();
        assert_eq!(nls, 1);
    }

    // ========================================================
    // is_sqlite_file — magic-header sniff
    // ========================================================

    #[test]
    fn is_sqlite_file_true_for_real_header() {
        let _g = crate::test_util::global_state_lock();
        let tmp = std::env::temp_dir().join("zshrs_history_sqlite_magic.bin");
        std::fs::write(&tmp, b"SQLite format 3\0extra junk after").unwrap();
        assert!(is_sqlite_file(&tmp));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn is_sqlite_file_false_for_plain_text() {
        let _g = crate::test_util::global_state_lock();
        let tmp = std::env::temp_dir().join("zshrs_history_text_not_db.txt");
        std::fs::write(&tmp, b": 1700000000:5;ls -la\n").unwrap();
        assert!(!is_sqlite_file(&tmp));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn is_sqlite_file_false_for_short_file() {
        let _g = crate::test_util::global_state_lock();
        let tmp = std::env::temp_dir().join("zshrs_history_short.bin");
        std::fs::write(&tmp, b"abc").unwrap();
        // Less than 16 bytes — `read_exact` fails → false.
        assert!(!is_sqlite_file(&tmp));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn is_sqlite_file_false_for_missing_path() {
        let _g = crate::test_util::global_state_lock();
        assert!(!is_sqlite_file(std::path::Path::new(
            "/nonexistent/zshrs/sqlite/magic.db"
        )));
    }

    #[test]
    fn is_sqlite_file_false_for_almost_matching_header() {
        // 16 bytes but not the magic — must reject.
        let _g = crate::test_util::global_state_lock();
        let tmp = std::env::temp_dir().join("zshrs_history_fake_magic.bin");
        std::fs::write(&tmp, b"SQLite format 4\0").unwrap();
        assert!(!is_sqlite_file(&tmp));
        let _ = std::fs::remove_file(&tmp);
    }

    // ========================================================
    // HistoryEntry / engine — semantic coverage
    // ========================================================

    #[test]
    fn search_prefix_respects_limit() {
        let _g = crate::test_util::global_state_lock();
        let engine = HistoryEngine::in_memory().unwrap();
        for n in 0..5 {
            engine.add(&format!("git-{}", n), None).unwrap();
        }
        let results = engine.search_prefix("git-", 2).unwrap();
        assert!(results.len() <= 2, "limit not honored: {}", results.len());
    }
}
