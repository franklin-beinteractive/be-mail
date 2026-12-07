//! Local AI data: `%APPDATA%\BE-Mail\ai.db` (dev build: `ai-dev.db`).
//!
//! Kept apart from `cache.db` so "wipe AI data" is one file and the offline
//! cache never depends on it. Holds the index of sent mail (style examples),
//! the analysis and draft per incoming message, style profiles, the AI
//! settings and the usage log for the monthly limit.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard, OnceLock};

static DB: OnceLock<Mutex<Connection>> = OnceLock::new();

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS kv (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sent (
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    sent_at    TEXT NOT NULL,
    subject    TEXT NOT NULL DEFAULT '',
    body       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (account_id, message_id)
);
CREATE TABLE IF NOT EXISTS sent_to (
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    address    TEXT NOT NULL,
    domain     TEXT NOT NULL,
    sent_at    TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id, address)
);
CREATE INDEX IF NOT EXISTS idx_sent_to_address ON sent_to (account_id, address, sent_at DESC);
CREATE INDEX IF NOT EXISTS idx_sent_to_domain ON sent_to (account_id, domain, sent_at DESC);
CREATE TABLE IF NOT EXISTS sent_state (
    account_id  TEXT PRIMARY KEY,
    newest      TEXT,
    full_done   INTEGER NOT NULL DEFAULT 0,
    synced_at   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS analysis (
    account_id      TEXT NOT NULL,
    message_id      TEXT NOT NULL,
    conversation_id TEXT,
    status          TEXT NOT NULL,
    reason          TEXT NOT NULL DEFAULT '',
    summary         TEXT NOT NULL DEFAULT '',
    task_json       TEXT,
    suspicious      INTEGER NOT NULL DEFAULT 0,
    known           INTEGER NOT NULL DEFAULT 0,
    model           TEXT NOT NULL DEFAULT '',
    created_at      TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id)
);
CREATE TABLE IF NOT EXISTS draft (
    account_id      TEXT NOT NULL,
    message_id      TEXT NOT NULL,
    conversation_id TEXT,
    body            TEXT NOT NULL,
    model           TEXT NOT NULL DEFAULT '',
    state           TEXT NOT NULL DEFAULT 'ready',
    created_at      TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id)
);
CREATE TABLE IF NOT EXISTS style (
    account_id   TEXT NOT NULL,
    scope_key    TEXT NOT NULL,
    profile_json TEXT,
    notes        TEXT NOT NULL DEFAULT '',
    sample_count INTEGER NOT NULL DEFAULT 0,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (account_id, scope_key)
);
CREATE TABLE IF NOT EXISTS usage (
    id         INTEGER PRIMARY KEY,
    at         TEXT NOT NULL,
    model      TEXT NOT NULL,
    purpose    TEXT NOT NULL,
    input      INTEGER NOT NULL,
    output     INTEGER NOT NULL,
    cache_read INTEGER NOT NULL,
    cost_usd   REAL NOT NULL
);
"#;

fn db() -> Result<MutexGuard<'static, Connection>> {
    if DB.get().is_none() {
        let dir = crate::config::data_dir()?;
        std::fs::create_dir_all(&dir).context("Kon de datamap niet aanmaken")?;
        // A dev build gets its own file so testing never touches real data.
        let name = if cfg!(debug_assertions) { "ai-dev.db" } else { "ai.db" };
        let conn = Connection::open(dir.join(name)).context("Kon ai.db niet openen")?;
        init(&conn)?;
        let _ = DB.set(Mutex::new(conn));
    }
    Ok(DB
        .get()
        .expect("ai db was just set")
        .lock()
        .unwrap_or_else(|e| e.into_inner()))
}

fn init(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // Wiping AI data should really remove the mail text from the file.
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.execute_batch(SCHEMA).context("Kon het AI-schema niet aanmaken")?;
    Ok(())
}

pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A Graph or IMAP date as sortable UTC ("2026-12-07T09:30:00Z").
pub fn norm_date(s: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|_| s.to_string())
}

pub fn days_ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn domain_of(address: &str) -> String {
    address.rsplit_once('@').map(|(_, d)| d.to_lowercase()).unwrap_or_default()
}

// ---- Settings ----

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSettings {
    /// Master switch for the background work (triage + automatic drafts).
    /// On-demand buttons only need an API key.
    pub enabled: bool,
    /// Accounts whose new mail is processed in the background.
    pub accounts: Vec<String>,
    /// Analyse every new mail in the inbox.
    pub triage: bool,
    /// Write a draft for mail that needs a reply from a known contact.
    pub auto_drafts: bool,
    /// Model for drafts: "claude-opus-5-5" or "claude-sonnet-5-5".
    pub draft_model: String,
    /// Background work stops for the month once this is spent (dollars).
    pub monthly_limit_usd: f64,
    /// Addresses ("piet@x.nl") or domains ("x.nl" / "@x.nl") never sent to AI.
    pub exclude: Vec<String>,
    /// Sent mails to an address (last 12 months) before it counts as known.
    pub known_min_sent: u32,
    /// Language for summaries, reasons and task texts ("nl" | "en"); the
    /// frontend keeps it in step with the app language.
    pub lang: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            accounts: Vec::new(),
            triage: true,
            auto_drafts: true,
            draft_model: crate::claude::MODEL_OPUS.into(),
            monthly_limit_usd: 10.0,
            exclude: Vec::new(),
            known_min_sent: 2,
            lang: "nl".into(),
        }
    }
}

impl AiSettings {
    pub fn is_excluded(&self, address: &str) -> bool {
        let address = address.trim().to_lowercase();
        let domain = domain_of(&address);
        self.exclude.iter().any(|e| {
            let e = e.trim().to_lowercase();
            if e.is_empty() {
                return false;
            }
            if e.contains('@') && !e.starts_with('@') {
                e == address
            } else {
                let d = e.trim_start_matches('@');
                domain == d || domain.ends_with(&format!(".{d}"))
            }
        })
    }

    pub fn draft_model(&self) -> &str {
        if self.draft_model == crate::claude::MODEL_SONNET {
            crate::claude::MODEL_SONNET
        } else {
            crate::claude::MODEL_OPUS
        }
    }
}

pub fn settings() -> AiSettings {
    let Ok(conn) = db() else { return AiSettings::default() };
    conn.query_row("SELECT value FROM kv WHERE key = 'settings'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

pub fn save_settings(s: &AiSettings) -> Result<()> {
    let json = serde_json::to_string(s)?;
    db()?.execute(
        "INSERT INTO kv (key, value) VALUES ('settings', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![json],
    )?;
    Ok(())
}

// ---- Sent-mail index ----

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentMail {
    pub message_id: String,
    pub sent_at: String,
    pub subject: String,
    pub body: String,
}

pub fn has_sent(account: &str, message_id: &str) -> bool {
    let Ok(conn) = db() else { return false };
    conn.query_row(
        "SELECT 1 FROM sent WHERE account_id = ?1 AND message_id = ?2",
        params![account, message_id],
        |_| Ok(()),
    )
    .is_ok()
}

pub fn save_sent(account: &str, mail: &SentMail, recipients: &[String]) -> Result<()> {
    let mut conn = db()?;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO sent (account_id, message_id, sent_at, subject, body)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account, mail.message_id, mail.sent_at, mail.subject, mail.body],
    )?;
    for r in recipients {
        let addr = r.trim().to_lowercase();
        if addr.is_empty() {
            continue;
        }
        tx.execute(
            "INSERT OR REPLACE INTO sent_to (account_id, message_id, address, domain, sent_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![account, mail.message_id, addr, domain_of(&addr), mail.sent_at],
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct SentState {
    pub newest: Option<String>,
    pub full_done: bool,
    pub synced_at: i64,
}

pub fn sent_state(account: &str) -> SentState {
    let Ok(conn) = db() else { return SentState::default() };
    conn.query_row(
        "SELECT newest, full_done, synced_at FROM sent_state WHERE account_id = ?1",
        params![account],
        |r| {
            Ok(SentState {
                newest: r.get(0)?,
                full_done: r.get::<_, i64>(1)? != 0,
                synced_at: r.get(2)?,
            })
        },
    )
    .unwrap_or_default()
}

pub fn set_sent_state(account: &str, st: &SentState) -> Result<()> {
    db()?.execute(
        "INSERT INTO sent_state (account_id, newest, full_done, synced_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_id) DO UPDATE SET newest = excluded.newest,
             full_done = excluded.full_done, synced_at = excluded.synced_at",
        params![account, st.newest, st.full_done as i64, st.synced_at],
    )?;
    Ok(())
}

pub fn sent_count(account: &str) -> i64 {
    let Ok(conn) = db() else { return 0 };
    conn.query_row("SELECT COUNT(*) FROM sent WHERE account_id = ?1", params![account], |r| r.get(0))
        .unwrap_or(0)
}

/// Mails sent to `address` since `since` (ISO date).
pub fn count_sent_to(account: &str, address: &str, since: &str) -> i64 {
    let Ok(conn) = db() else { return 0 };
    conn.query_row(
        "SELECT COUNT(DISTINCT message_id) FROM sent_to
         WHERE account_id = ?1 AND address = ?2 AND sent_at >= ?3",
        params![account, address.to_lowercase(), since],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

pub fn count_sent_domain(account: &str, domain: &str) -> i64 {
    let Ok(conn) = db() else { return 0 };
    conn.query_row(
        "SELECT COUNT(DISTINCT message_id) FROM sent_to WHERE account_id = ?1 AND domain = ?2",
        params![account, domain],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// Newest sent mails to an address, a domain or (both `None`) anyone.
pub fn recent_sent(
    account: &str,
    address: Option<&str>,
    domain: Option<&str>,
    limit: usize,
) -> Vec<SentMail> {
    let Ok(conn) = db() else { return Vec::new() };
    let (sql, key) = match (address, domain) {
        (Some(a), _) => (
            "SELECT s.message_id, s.sent_at, s.subject, s.body FROM sent s
             WHERE s.account_id = ?1 AND s.body <> '' AND s.message_id IN
               (SELECT message_id FROM sent_to WHERE account_id = ?1 AND address = ?2)
             ORDER BY s.sent_at DESC LIMIT ?3",
            a.to_lowercase(),
        ),
        (None, Some(d)) => (
            "SELECT s.message_id, s.sent_at, s.subject, s.body FROM sent s
             WHERE s.account_id = ?1 AND s.body <> '' AND s.message_id IN
               (SELECT message_id FROM sent_to WHERE account_id = ?1 AND domain = ?2)
             ORDER BY s.sent_at DESC LIMIT ?3",
            d.to_string(),
        ),
        (None, None) => (
            "SELECT s.message_id, s.sent_at, s.subject, s.body FROM sent s
             WHERE s.account_id = ?1 AND s.body <> '' AND ?2 = ''
             ORDER BY s.sent_at DESC LIMIT ?3",
            String::new(),
        ),
    };
    let Ok(mut stmt) = conn.prepare(sql) else { return Vec::new() };
    stmt.query_map(params![account, key, limit as i64], |r| {
        Ok(SentMail {
            message_id: r.get(0)?,
            sent_at: r.get(1)?,
            subject: r.get(2)?,
            body: r.get(3)?,
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

// ---- Analysis per incoming message ----

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TaskSuggestion {
    pub title: String,
    pub bullets: Vec<String>,
    /// "YYYY-MM-DD" or empty.
    pub due_date: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub message_id: String,
    pub conversation_id: Option<String>,
    /// reply | action | info | done | newsletter | skipped
    pub status: String,
    pub reason: String,
    pub summary: String,
    pub task: Option<TaskSuggestion>,
    pub suspicious: bool,
    pub known: bool,
    pub model: String,
    pub created_at: String,
}

pub fn save_analysis(account: &str, a: &Analysis) -> Result<()> {
    let task = a.task.as_ref().map(serde_json::to_string).transpose()?;
    db()?.execute(
        "INSERT OR REPLACE INTO analysis (account_id, message_id, conversation_id, status, reason,
             summary, task_json, suspicious, known, model, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            account,
            a.message_id,
            a.conversation_id,
            a.status,
            a.reason,
            a.summary,
            task,
            a.suspicious as i64,
            a.known as i64,
            a.model,
            a.created_at
        ],
    )?;
    Ok(())
}

fn row_to_analysis(r: &rusqlite::Row) -> rusqlite::Result<Analysis> {
    let task: Option<String> = r.get(5)?;
    Ok(Analysis {
        message_id: r.get(0)?,
        conversation_id: r.get(1)?,
        status: r.get(2)?,
        reason: r.get(3)?,
        summary: r.get(4)?,
        task: task.and_then(|t| serde_json::from_str(&t).ok()),
        suspicious: r.get::<_, i64>(6)? != 0,
        known: r.get::<_, i64>(7)? != 0,
        model: r.get(8)?,
        created_at: r.get(9)?,
    })
}

pub fn analysis(account: &str, message_id: &str) -> Option<Analysis> {
    let conn = db().ok()?;
    conn.query_row(
        "SELECT message_id, conversation_id, status, reason, summary, task_json, suspicious,
                known, model, created_at
         FROM analysis WHERE account_id = ?1 AND message_id = ?2",
        params![account, message_id],
        row_to_analysis,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn has_analysis(account: &str, message_id: &str) -> bool {
    let Ok(conn) = db() else { return true };
    conn.query_row(
        "SELECT 1 FROM analysis WHERE account_id = ?1 AND message_id = ?2",
        params![account, message_id],
        |_| Ok(()),
    )
    .is_ok()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusBadge {
    pub status: String,
    pub has_draft: bool,
    pub has_task: bool,
}

/// Status per message id for the message list (only ids that have one).
pub fn statuses(account: &str, ids: &[String]) -> std::collections::HashMap<String, StatusBadge> {
    let mut out = std::collections::HashMap::new();
    let Ok(conn) = db() else { return out };
    let Ok(mut stmt) = conn.prepare(
        "SELECT a.status, a.task_json IS NOT NULL,
                EXISTS (SELECT 1 FROM draft d WHERE d.account_id = a.account_id
                        AND d.message_id = a.message_id AND d.state = 'ready')
         FROM analysis a WHERE a.account_id = ?1 AND a.message_id = ?2",
    ) else {
        return out;
    };
    for id in ids {
        if let Ok((status, has_task, has_draft)) = stmt.query_row(params![account, id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, bool>(2)?))
        }) {
            out.insert(
                id.clone(),
                StatusBadge {
                    status,
                    has_draft,
                    has_task,
                },
            );
        }
    }
    out
}

// ---- Drafts ----

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub message_id: String,
    pub body: String,
    pub model: String,
    pub state: String,
    pub created_at: String,
}

pub fn save_draft(account: &str, message_id: &str, conversation_id: Option<&str>, body: &str, model: &str) -> Result<()> {
    let mut conn = db()?;
    let tx = conn.transaction()?;
    // A newer draft in the same conversation replaces the old ones: they
    // answer a message that is no longer the latest.
    if let Some(conv) = conversation_id {
        tx.execute(
            "UPDATE draft SET state = 'stale' WHERE account_id = ?1 AND conversation_id = ?2
             AND message_id <> ?3 AND state = 'ready'",
            params![account, conv, message_id],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO draft (account_id, message_id, conversation_id, body, model, state, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'ready', ?6)",
        params![account, message_id, conversation_id, body, model, now_iso()],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn draft(account: &str, message_id: &str) -> Option<Draft> {
    let conn = db().ok()?;
    conn.query_row(
        "SELECT message_id, body, model, state, created_at FROM draft
         WHERE account_id = ?1 AND message_id = ?2",
        params![account, message_id],
        |r| {
            Ok(Draft {
                message_id: r.get(0)?,
                body: r.get(1)?,
                model: r.get(2)?,
                state: r.get(3)?,
                created_at: r.get(4)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_draft_state(account: &str, message_id: &str, state: &str) -> Result<()> {
    db()?.execute(
        "UPDATE draft SET state = ?3 WHERE account_id = ?1 AND message_id = ?2",
        params![account, message_id, state],
    )?;
    Ok(())
}

/// Unused drafts older than a week are thrown away.
pub fn purge_old_drafts() {
    if let Ok(conn) = db() {
        let _ = conn.execute(
            "DELETE FROM draft WHERE state <> 'used' AND created_at < ?1",
            params![days_ago(7)],
        );
    }
}

// ---- Style profiles ----

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StyleProfile {
    pub greeting: String,
    pub address_form: String,
    pub tone: String,
    pub length: String,
    pub closing: String,
    pub language: String,
    pub traits: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleRow {
    pub scope_key: String,
    pub profile: Option<StyleProfile>,
    pub notes: String,
    pub sample_count: i64,
    pub updated_at: String,
}

pub fn style(account: &str, scope_key: &str) -> Option<StyleRow> {
    let conn = db().ok()?;
    conn.query_row(
        "SELECT scope_key, profile_json, notes, sample_count, updated_at FROM style
         WHERE account_id = ?1 AND scope_key = ?2",
        params![account, scope_key],
        |r| {
            let json: Option<String> = r.get(1)?;
            Ok(StyleRow {
                scope_key: r.get(0)?,
                profile: json.and_then(|j| serde_json::from_str(&j).ok()),
                notes: r.get(2)?,
                sample_count: r.get(3)?,
                updated_at: r.get(4)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

/// Stores a (re)learned profile; the user's own notes stay as they are.
pub fn save_style_profile(account: &str, scope_key: &str, profile: &StyleProfile, samples: i64) -> Result<()> {
    let json = serde_json::to_string(profile)?;
    db()?.execute(
        "INSERT INTO style (account_id, scope_key, profile_json, sample_count, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(account_id, scope_key) DO UPDATE SET profile_json = excluded.profile_json,
             sample_count = excluded.sample_count, updated_at = excluded.updated_at",
        params![account, scope_key, json, samples, now_iso()],
    )?;
    Ok(())
}

pub fn save_style_notes(account: &str, scope_key: &str, notes: &str) -> Result<()> {
    db()?.execute(
        "INSERT INTO style (account_id, scope_key, notes, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_id, scope_key) DO UPDATE SET notes = excluded.notes",
        params![account, scope_key, notes, now_iso()],
    )?;
    Ok(())
}

// ---- Usage ----

pub fn log_usage(model: &str, purpose: &str, u: &crate::claude::Usage, cost: f64) {
    if let Ok(conn) = db() {
        let _ = conn.execute(
            "INSERT INTO usage (at, model, purpose, input, output, cache_read, cost_usd)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                now_iso(),
                model,
                purpose,
                (u.input_tokens + u.cache_creation_input_tokens) as i64,
                u.output_tokens as i64,
                u.cache_read_input_tokens as i64,
                cost
            ],
        );
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MonthUsage {
    pub cost_usd: f64,
    pub calls: i64,
    pub drafts: i64,
    pub analyses: i64,
}

pub fn month_usage() -> MonthUsage {
    let Ok(conn) = db() else { return MonthUsage::default() };
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    conn.query_row(
        "SELECT COALESCE(SUM(cost_usd), 0), COUNT(*),
                COALESCE(SUM(purpose = 'draft'), 0), COALESCE(SUM(purpose = 'triage'), 0)
         FROM usage WHERE substr(at, 1, 7) = ?1",
        params![month],
        |r| {
            Ok(MonthUsage {
                cost_usd: r.get(0)?,
                calls: r.get(1)?,
                drafts: r.get(2)?,
                analyses: r.get(3)?,
            })
        },
    )
    .unwrap_or_default()
}

/// Wipes every AI table except the settings and the usage log (the limit
/// must keep counting) and shrinks the file.
pub fn clear_data() -> Result<()> {
    let conn = db()?;
    conn.execute_batch(
        "DELETE FROM sent; DELETE FROM sent_to; DELETE FROM sent_state; DELETE FROM analysis;
         DELETE FROM draft; DELETE FROM style;",
    )?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_matches_address_and_domain() {
        let s = AiSettings {
            exclude: vec!["piet@x.nl".into(), "@geheim.nl".into(), "hr.example.com".into()],
            ..Default::default()
        };
        assert!(s.is_excluded("Piet@X.nl"));
        assert!(!s.is_excluded("jan@x.nl"));
        assert!(s.is_excluded("a@geheim.nl"));
        assert!(s.is_excluded("a@mail.geheim.nl"));
        assert!(s.is_excluded("b@hr.example.com"));
        assert!(!s.is_excluded("b@example.com"));
    }

    #[test]
    fn dates_are_normalised_to_utc() {
        assert_eq!(norm_date("2026-12-07T10:30:00+01:00"), "2026-12-07T09:30:00Z");
    }

    #[test]
    fn unknown_model_falls_back_to_opus() {
        let s = AiSettings {
            draft_model: "iets".into(),
            ..Default::default()
        };
        assert_eq!(s.draft_model(), crate::claude::MODEL_OPUS);
    }
}
