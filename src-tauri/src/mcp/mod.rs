//! MCP access: lets an AI client (Claude Code, Claude Desktop, ...) search
//! mail, look up addresses and prepare drafts through the running app.
//!
//! Two halves, both in this executable:
//!
//! - `be-mail.exe mcp` ([`bridge`]) is what the AI client starts. It speaks MCP
//!   on stdio, holds no tokens and reads no mail: every tool call goes over a
//!   named pipe ([`pipe`]) to the app.
//! - The running app ([`server`]) answers that pipe and does the work
//!   ([`tools`]) with the same Graph client as the UI.
//!
//! There is deliberately no tool that sends mail, answers an invitation,
//! deletes or moves anything. Access is off until it is switched on in
//! Settings > AI, and then only covers the accounts ticked there. Senders on
//! the AI exclusion list stay invisible here too.
//!
//! The same pipe serves GitWorkflow, the user's Git app, which shows the inbox
//! and makes jobs of it: [`gitworkflow`], with a switch of its own.

pub mod bridge;
#[cfg_attr(not(windows), allow(dead_code))]
mod format;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod gitworkflow;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
pub mod server;
#[cfg_attr(not(windows), allow(dead_code))]
mod tools;

use crate::config;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Folders a search can be limited to: Graph's own fixed names.
const FOLDERS: &[&str] = &["inbox", "sentitems", "drafts", "archive", "deleteditems", "junkemail"];

/// One line from the bridge to the app.
#[derive(Debug, Serialize, Deserialize)]
struct Request {
    /// Who asks, when it is not an AI client. The bridge never fills this in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<String>,
    tool: String,
    #[serde(default)]
    args: serde_json::Value,
}

/// One line back.
#[derive(Debug, Serialize, Deserialize)]
struct Response {
    ok: bool,
    text: String,
    /// Why it was refused, for an app to act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<String>,
}

// ---- Settings and the drafts made here ----

/// `%APPDATA%\BE-Mail\mcp.json` (dev build: `mcp-dev.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    enabled: bool,
    /// Ids of the accounts an AI client may use.
    accounts: Vec<String>,
    /// Drafts created over MCP: the only ones `update_draft` may touch.
    drafts: Vec<DraftRecord>,
    gitworkflow: Grant,
}

/// What GitWorkflow may see.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    enabled: bool,
    accounts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DraftRecord {
    id: String,
    account_id: String,
    /// The message this draft replies to, to rebuild the quote below the text.
    #[serde(default)]
    reply_to: Option<String>,
    /// Fingerprint of the text as it was saved, to notice edits by the user.
    fingerprint: String,
}

/// Older drafts are forgotten: they can still be edited by hand.
const MAX_DRAFTS: usize = 500;

fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn path() -> Result<PathBuf> {
    let name = if cfg!(debug_assertions) { "mcp-dev.json" } else { "mcp.json" };
    Ok(config::data_dir()?.join(name))
}

/// A missing or damaged file means: no access.
fn load() -> Stored {
    path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn update(change: impl FnOnce(&mut Stored)) -> Result<()> {
    let _guard = lock();
    let mut stored = load();
    change(&mut stored);
    let path = path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write next to it and swap, so a crash never leaves half a file.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&stored)?)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .context("Kon de MCP-instellingen niet opslaan")
}

fn remember_draft(record: DraftRecord) -> Result<()> {
    update(|s| {
        s.drafts.retain(|d| d.id != record.id);
        s.drafts.push(record);
        let excess = s.drafts.len().saturating_sub(MAX_DRAFTS);
        s.drafts.drain(..excess);
    })
}

// ---- Compose style from the frontend ----

/// Font and signatures live in the webview's settings; the frontend passes
/// them on so a draft made here looks like one written in the app.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ComposeStyle {
    font_css: String,
    signature_new: Option<String>,
    signature_reply: Option<String>,
}

fn compose_style_slot() -> &'static Mutex<ComposeStyle> {
    static STYLE: OnceLock<Mutex<ComposeStyle>> = OnceLock::new();
    STYLE.get_or_init(Default::default)
}

fn compose_style() -> ComposeStyle {
    compose_style_slot().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---- Commands for the settings screen ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpInfo {
    /// Only Windows has the pipe between the bridge and the app.
    supported: bool,
    enabled: bool,
    accounts: Vec<String>,
    /// The executable an AI client has to start (with the argument `mcp`).
    exe_path: String,
    gitworkflow: Grant,
}

#[tauri::command]
pub fn mcp_info() -> McpInfo {
    let stored = load();
    McpInfo {
        supported: cfg!(windows),
        enabled: stored.enabled,
        accounts: stored.accounts,
        exe_path: std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        gitworkflow: stored.gitworkflow,
    }
}

#[tauri::command]
pub fn gitworkflow_save_settings(enabled: bool, accounts: Vec<String>) -> Result<(), String> {
    update(|s| s.gitworkflow = Grant { enabled, accounts }).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn mcp_save_settings(enabled: bool, accounts: Vec<String>) -> Result<(), String> {
    update(|s| {
        s.enabled = enabled;
        s.accounts = accounts;
    })
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn mcp_set_compose_style(style: ComposeStyle) {
    *compose_style_slot().lock().unwrap_or_else(|e| e.into_inner()) = style;
}
