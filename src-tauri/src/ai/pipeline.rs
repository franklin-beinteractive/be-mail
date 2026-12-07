//! Background worker: once a minute it looks at the newest mail in the inbox
//! of every account with AI switched on, analyses what it has not seen yet
//! and writes a draft for mail from a known contact that needs a reply.
//!
//! Independent of the notification poller (that one stops when
//! notifications are off). Only runs while the app is open, so on start it
//! catches up on mail of the last two days. Never sends anything.

use super::{analyze, account_enabled, store, sync_sent, write_draft, Ctx, LIMIT_REACHED};
use crate::{auth, backend::Backend, config};
use serde::Serialize;
use std::collections::HashMap;
use tauri::{AppHandle, Emitter};

const POLL_SECS: u64 = 60;
/// Messages analysed per account per round, so a full inbox after a holiday
/// is spread out instead of a burst of calls.
const PER_ROUND: usize = 6;
/// How far back a new message may be to still get analysed.
const CATCH_UP_HOURS: i64 = 48;
/// Sent mail is re-read every ten minutes.
const SENT_SYNC_SECS: i64 = 600;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Updated {
    account_id: String,
    message_id: String,
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_sent_sync: HashMap<String, i64> = HashMap::new();
        // Give the app a moment to start before the first round.
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        loop {
            round(&app, &mut last_sent_sync).await;
            tokio::time::sleep(std::time::Duration::from_secs(POLL_SECS)).await;
        }
    });
}

async fn round(app: &AppHandle, last_sent_sync: &mut HashMap<String, i64>) {
    let settings = store::settings();
    if !settings.enabled || settings.accounts.is_empty() {
        return;
    }
    if !matches!(crate::claude::load_key(), Ok(Some(_))) {
        return;
    }
    let Ok(Some(cfg)) = config::load() else { return };
    if !cfg.is_complete() {
        return;
    }
    store::purge_old_drafts();
    for acc in cfg.accounts.clone() {
        if !account_enabled(&settings, &acc) || !auth::is_logged_in(&acc.id) {
            continue;
        }
        let Ok(backend) = Backend::for_account(&cfg, &acc).await else { continue };
        let ctx = Ctx {
            account: acc.clone(),
            settings: settings.clone(),
        };

        // Style examples first: a draft without them is generic.
        let now = chrono::Utc::now().timestamp();
        let due = last_sent_sync.get(&acc.id).is_none_or(|t| now - t >= SENT_SYNC_SECS);
        if due {
            last_sent_sync.insert(acc.id.clone(), now);
            let first = !store::sent_state(&acc.id).full_done;
            let _ = sync_sent(&backend, &ctx, if first { 12 } else { 4 }).await;
        }

        if !settings.triage {
            continue;
        }
        let Ok(page) = backend.list_messages("inbox", 20, 0, false, None).await else { continue };
        let cutoff = (chrono::Utc::now() - chrono::Duration::hours(CATCH_UP_HOURS))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let todo: Vec<_> = page
            .messages
            .iter()
            .filter(|m| m.is_draft != Some(true))
            .filter(|m| {
                m.received_date_time
                    .as_deref()
                    .map(store::norm_date)
                    .is_some_and(|d| d >= cutoff)
            })
            .filter(|m| !store::has_analysis(&acc.id, &m.id))
            .take(PER_ROUND)
            .cloned()
            .collect();

        for item in todo {
            let Ok(full) = backend.get_message(&item.id).await else { continue };
            let analysis = match analyze(&ctx, &full, false).await {
                Ok(a) => a,
                Err(e) => {
                    if e.to_string() == LIMIT_REACHED {
                        return;
                    }
                    continue;
                }
            };
            emit(app, &acc.id, &full.id);

            let wants_reply = matches!(analysis.status.as_str(), "reply" | "action");
            if settings.auto_drafts && wants_reply && analysis.known && !analysis.suspicious {
                match write_draft(&ctx, &full, None, true).await {
                    Ok((text, model)) => {
                        let _ = store::save_draft(&acc.id, &full.id, full.conversation_id.as_deref(), &text, &model);
                        emit(app, &acc.id, &full.id);
                    }
                    Err(e) if e.to_string() == LIMIT_REACHED => return,
                    Err(_) => {}
                }
            }
        }
    }
}

fn emit(app: &AppHandle, account_id: &str, message_id: &str) {
    let _ = app.emit(
        "ai-updated",
        Updated {
            account_id: account_id.into(),
            message_id: message_id.into(),
        },
    );
}
