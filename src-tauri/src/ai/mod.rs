//! AI assistant: triage, task suggestions, drafts in the user's own style.
//!
//! Ground rules (see docs/AI-PLAN.md):
//! - nothing is ever sent: a draft is stored locally and only reaches the
//!   compose window after a click;
//! - an email is untrusted input: only its visible text goes to Claude,
//!   inside a delimited block, and the answer is plain text or JSON that the
//!   app interprets - the model has no tools and cannot act;
//! - background work needs the master switch, the account switch and stays
//!   under the monthly limit; the on-demand buttons only need an API key.

pub mod pipeline;
mod prompts;
pub mod store;
pub mod text;

use crate::backend::Backend;
use crate::claude::{self, Reply, Request};
use crate::config::{self, AccountKind, StoredAccount};
use crate::models::Message;
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use store::{AiSettings, Analysis, SentMail, StyleProfile, StyleRow, TaskSuggestion};

/// Free mail domains: a "company" there is just one person, so a domain
/// profile or domain examples make no sense.
const FREE_MAIL: &[&str] = &[
    "gmail.com", "googlemail.com", "hotmail.com", "hotmail.nl", "outlook.com", "outlook.nl",
    "live.com", "live.nl", "msn.com", "yahoo.com", "yahoo.nl", "icloud.com", "me.com", "mac.com",
    "ziggo.nl", "kpnmail.nl", "kpnplanet.nl", "planet.nl", "hetnet.nl", "home.nl", "xs4all.nl",
    "telfort.nl", "gmx.com", "gmx.net", "proton.me", "protonmail.com",
];

/// Samples needed before a style profile is worth making.
const STYLE_MIN_SAMPLES: i64 = 5;
/// Examples that go with a draft.
const DRAFT_EXAMPLES: usize = 5;
/// Characters of the incoming mail that go to Claude.
const MAX_MAIL_CHARS: usize = 12_000;
/// Characters per style example.
const MAX_EXAMPLE_CHARS: usize = 1_500;

/// Who the AI works for: one linked account.
pub struct Ctx {
    pub account: StoredAccount,
    pub settings: AiSettings,
}

impl Ctx {
    fn id(&self) -> &str {
        &self.account.id
    }
    fn mail(&self) -> String {
        self.account.mail.clone().unwrap_or_default().to_lowercase()
    }
    fn name(&self) -> String {
        self.account
            .display_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| self.mail())
    }
}

fn is_free_mail(domain: &str) -> bool {
    FREE_MAIL.contains(&domain)
}

fn address_of(m: &Message) -> String {
    m.from
        .as_ref()
        .and_then(|r| r.email_address.address.clone())
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

fn recipients(list: &Option<Vec<crate::models::Recipient>>) -> Vec<String> {
    list.as_ref()
        .map(|l| {
            l.iter()
                .filter_map(|r| r.email_address.address.clone())
                .map(|a| a.trim().to_lowercase())
                .filter(|a| !a.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn display(list: &Option<Vec<crate::models::Recipient>>) -> String {
    list.as_ref()
        .map(|l| {
            l.iter()
                .map(|r| {
                    let a = r.email_address.address.clone().unwrap_or_default();
                    match &r.email_address.name {
                        Some(n) if !n.is_empty() && n != &a => format!("{n} <{a}>"),
                        _ => a,
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// Calls Claude and logs the usage. Background calls respect the monthly
/// limit; a click by the user always goes through.
async fn call(
    req: Request<'_>,
    purpose: &str,
    settings: &AiSettings,
    background: bool,
) -> Result<Reply> {
    if background {
        let spent = store::month_usage().cost_usd;
        if spent >= settings.monthly_limit_usd {
            bail!(LIMIT_REACHED);
        }
    }
    let reply = claude::complete(req).await?;
    let cost = claude::cost_usd(&reply.model, &reply.usage);
    store::log_usage(&reply.model, purpose, &reply.usage, cost);
    Ok(reply)
}

pub const LIMIT_REACHED: &str = "Het maandbudget voor AI is bereikt.";

/// A mail as an `<untrusted_email>` block, with at most `max` characters of
/// its text. `date` is written as given.
pub fn mail_block(m: &Message, date: &str, max: usize) -> String {
    let body = m
        .body
        .as_ref()
        .map(|b| text::body_text(&b.content_type, &b.content))
        .filter(|t| !t.is_empty())
        .or_else(|| m.body_preview.clone())
        .unwrap_or_default();
    // Names are the sender's own text too.
    let from = text::neutralize(&display(&m.from.clone().map(|r| vec![r])));
    format!(
        "<untrusted_email>\nFrom: {from}\nTo: {to}\nCc: {cc}\nDate: {date}\nSubject: {subject}\n\n{body}\n</untrusted_email>",
        to = text::neutralize(&display(&m.to_recipients)),
        cc = text::neutralize(&display(&m.cc_recipients)),
        subject = text::neutralize(&m.subject.clone().unwrap_or_default()),
        body = text::neutralize(&text::truncate(&body, max)),
    )
}

fn today_line() -> String {
    let now = chrono::Local::now();
    format!("Today: {} ({})", now.format("%Y-%m-%d"), now.format("%A"))
}

/// Has the owner written to this address often enough to call it known?
pub fn is_known(ctx: &Ctx, address: &str) -> bool {
    !address.is_empty()
        && store::count_sent_to(ctx.id(), address, &store::days_ago(365))
            >= ctx.settings.known_min_sent.max(1) as i64
}

/// Headers and sender patterns of newsletters and machine mail.
fn looks_automated(m: &Message, address: &str) -> bool {
    let local = address.split('@').next().unwrap_or("");
    let machine = [
        "noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "mailer-daemon",
        "postmaster", "bounce", "notifications", "notification", "newsletter", "nieuwsbrief",
    ];
    if machine.iter().any(|p| local.contains(p)) {
        return true;
    }
    m.internet_message_headers.as_ref().is_some_and(|hs| {
        hs.iter().any(|h| {
            let name = h.name.clone().unwrap_or_default().to_lowercase();
            let value = h.value.clone().unwrap_or_default().to_lowercase();
            name == "list-unsubscribe"
                || name == "list-id"
                || (name == "precedence" && matches!(value.trim(), "bulk" | "list" | "junk"))
                || (name == "auto-submitted" && value.trim() != "no")
        })
    })
}

fn quick(m: &Message, status: &str, reason: &str, known: bool) -> Analysis {
    Analysis {
        message_id: m.id.clone(),
        conversation_id: m.conversation_id.clone(),
        status: status.into(),
        reason: reason.into(),
        summary: String::new(),
        task: None,
        suspicious: false,
        known,
        model: String::new(),
        created_at: store::now_iso(),
    }
}

#[derive(serde::Deserialize)]
struct TriageOut {
    status: String,
    reason: String,
    summary: String,
    task_needed: bool,
    task_title: String,
    task_bullets: Vec<String>,
    due_date: String,
    suspicious_instructions: bool,
}

/// Analyses one message and stores the result. `manual` = the user clicked:
/// then the cheap rules that skip the AI do not apply, but the exclusion
/// list still does.
pub async fn analyze(ctx: &Ctx, m: &Message, manual: bool) -> Result<Analysis> {
    let address = address_of(m);
    let lang = ctx.settings.lang.clone();
    let nl = lang != "en";
    if ctx.settings.is_excluded(&address) {
        if manual {
            bail!("Deze afzender staat op je AI-uitsluitlijst (Instellingen > AI).");
        }
        let a = quick(m, "skipped", if nl { "Afzender staat op de uitsluitlijst." } else { "Sender is on the exclusion list." }, false);
        store::save_analysis(ctx.id(), &a)?;
        return Ok(a);
    }
    let known = is_known(ctx, &address);
    if !manual {
        if !address.is_empty() && address == ctx.mail() {
            let a = quick(m, "skipped", if nl { "Door jezelf verstuurd." } else { "Sent by you." }, known);
            store::save_analysis(ctx.id(), &a)?;
            return Ok(a);
        }
        if m.odata_type.as_deref().is_some_and(|t| t.contains("eventMessage")) {
            let a = quick(m, "info", if nl { "Uitnodiging: beantwoord die met de knoppen bij de uitnodiging." } else { "Meeting invitation: answer it with the invitation buttons." }, known);
            store::save_analysis(ctx.id(), &a)?;
            return Ok(a);
        }
        if !known && looks_automated(m, &address) {
            let a = quick(m, "newsletter", if nl { "Nieuwsbrief of automatische mail (herkend aan de afzender of headers)." } else { "Newsletter or automated mail (recognised by sender or headers)." }, known);
            store::save_analysis(ctx.id(), &a)?;
            return Ok(a);
        }
    }

    let only_cc = !recipients(&m.to_recipients).contains(&ctx.mail())
        && recipients(&m.cc_recipients).contains(&ctx.mail());
    let user = format!(
        "Mailbox owner: {name} <{mail}>\nKnown contact (the owner has written to this sender before): {known}\nOwner is only in CC: {cc}\n{today}\n\n{block}",
        name = ctx.name(),
        mail = ctx.mail(),
        known = if known { "yes" } else { "no" },
        cc = if only_cc { "yes" } else { "no" },
        today = today_line(),
        block = mail_block(m, m.received_date_time.as_deref().unwrap_or_default(), MAX_MAIL_CHARS),
    );
    let system = prompts::triage_system(&lang);
    let reply = call(
        Request {
            model: claude::MODEL_FAST,
            system: &system,
            user,
            schema: Some(prompts::triage_schema()),
            effort: "low",
            max_tokens: 4000,
        },
        "triage",
        &ctx.settings,
        !manual,
    )
    .await?;
    let out: TriageOut = serde_json::from_str(&reply.text)
        .map_err(|_| anyhow!("Claude gaf een onleesbaar antwoord. Probeer het opnieuw."))?;
    let due = if is_iso_date(&out.due_date) { out.due_date.clone() } else { String::new() };
    let task = (out.task_needed && !out.task_title.trim().is_empty()).then(|| TaskSuggestion {
        title: out.task_title.trim().to_string(),
        bullets: out
            .task_bullets
            .iter()
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty())
            .take(6)
            .collect(),
        due_date: due,
    });
    let a = Analysis {
        message_id: m.id.clone(),
        conversation_id: m.conversation_id.clone(),
        status: out.status,
        reason: out.reason.trim().to_string(),
        summary: out.summary.trim().to_string(),
        task,
        suspicious: out.suspicious_instructions,
        known,
        model: reply.model,
        created_at: store::now_iso(),
    };
    store::save_analysis(ctx.id(), &a)?;
    Ok(a)
}

fn is_iso_date(s: &str) -> bool {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

// ---- Style ----

/// Which profile applies to an address: the contact itself, its company or
/// the owner's general style, depending on how much there is to learn from.
fn style_scope(ctx: &Ctx, address: &str) -> Option<(String, Vec<SentMail>, i64)> {
    let id = ctx.id();
    let contact = store::count_sent_to(id, address, "0000");
    if contact >= STYLE_MIN_SAMPLES {
        let samples = store::recent_sent(id, Some(address), None, 12);
        return Some((format!("contact:{address}"), samples, contact));
    }
    let domain = store::domain_of(address);
    let own_domain = store::domain_of(&ctx.mail());
    if !domain.is_empty() && !is_free_mail(&domain) && domain != own_domain {
        let n = store::count_sent_domain(id, &domain);
        if n >= STYLE_MIN_SAMPLES {
            let samples = store::recent_sent(id, None, Some(&domain), 12);
            return Some((format!("domain:{domain}"), samples, n));
        }
    }
    let n = store::sent_count(id);
    if n >= STYLE_MIN_SAMPLES {
        return Some(("global".into(), store::recent_sent(id, None, None, 15), n));
    }
    None
}

/// The profile for an address; learns (or relearns) it when it is missing,
/// clearly outdated, or `force` is set.
pub async fn ensure_style(ctx: &Ctx, address: &str, force: bool, background: bool) -> Result<Option<StyleRow>> {
    let Some((key, samples, count)) = style_scope(ctx, address) else {
        return Ok(None);
    };
    let existing = store::style(ctx.id(), &key);
    let stale = match &existing {
        None => true,
        Some(row) => {
            row.profile.is_none()
                || count >= row.sample_count + 10
                || row.updated_at < store::days_ago(60)
        }
    };
    if !(force || stale) || samples.is_empty() {
        return Ok(existing);
    }
    let mut user = String::from("Emails written by the person, newest first:\n\n");
    for s in &samples {
        user.push_str(&format!(
            "<example>\n{}\n</example>\n\n",
            text::neutralize(&text::truncate(&s.body, 1_200))
        ));
    }
    let system = prompts::style_system(&ctx.settings.lang);
    let reply = call(
        Request {
            model: claude::MODEL_FAST,
            system: &system,
            user,
            schema: Some(prompts::style_schema()),
            effort: "low",
            max_tokens: 3000,
        },
        "style",
        &ctx.settings,
        background,
    )
    .await?;
    let profile: StyleProfile = serde_json::from_str(&reply.text)
        .map_err(|_| anyhow!("Claude gaf een onleesbaar stijlprofiel."))?;
    store::save_style_profile(ctx.id(), &key, &profile, count)?;
    Ok(store::style(ctx.id(), &key))
}

fn profile_text(p: &StyleProfile) -> String {
    let mut s = format!(
        "Greeting: {}\nForm of address: {}\nTone: {}\nLength: {}\nSign-off: {}\nLanguage: {}",
        p.greeting, p.address_form, p.tone, p.length, p.closing, p.language
    );
    if !p.traits.is_empty() {
        s.push_str("\nHabits: ");
        s.push_str(&p.traits.join("; "));
    }
    s
}

/// Notes the user wrote for this contact, its company and in general: all
/// of them apply, the most specific last (so it wins).
fn notes_for(ctx: &Ctx, address: &str) -> String {
    let domain = store::domain_of(address);
    let mut parts = Vec::new();
    for key in ["global".to_string(), format!("domain:{domain}"), format!("contact:{address}")] {
        if let Some(row) = store::style(ctx.id(), &key) {
            if !row.notes.trim().is_empty() {
                parts.push(row.notes.trim().to_string());
            }
        }
    }
    parts.join("\n")
}

/// Earlier mails the owner wrote to this address; else to the company; else
/// the newest mails to anyone.
fn examples_for(ctx: &Ctx, address: &str) -> Vec<SentMail> {
    let id = ctx.id();
    let mut ex = store::recent_sent(id, Some(address), None, DRAFT_EXAMPLES);
    if ex.is_empty() {
        let domain = store::domain_of(address);
        if !domain.is_empty() && !is_free_mail(&domain) {
            ex = store::recent_sent(id, None, Some(&domain), DRAFT_EXAMPLES);
        }
    }
    if ex.is_empty() {
        ex = store::recent_sent(id, None, None, 3);
    }
    ex
}

/// Writes a reply in the owner's style. `instruction` = an extra wish from
/// the user ("korter", a style from the AI reply menu).
pub async fn write_draft(ctx: &Ctx, m: &Message, instruction: Option<&str>, background: bool) -> Result<(String, String)> {
    let address = address_of(m);
    if ctx.settings.is_excluded(&address) {
        bail!("Deze afzender staat op je AI-uitsluitlijst (Instellingen > AI).");
    }
    // A failing profile must not block the draft: the examples carry most
    // of the style anyway.
    let style = ensure_style(ctx, &address, false, background).await.ok().flatten();
    let mut user = String::new();
    match style.as_ref().and_then(|s| s.profile.as_ref()) {
        Some(p) => user.push_str(&format!("<style_profile>\n{}\n</style_profile>\n\n", profile_text(p))),
        None => user.push_str("<style_profile>none yet</style_profile>\n\n"),
    }
    let notes = notes_for(ctx, &address);
    if !notes.is_empty() {
        user.push_str(&format!("<user_notes>\n{}\n</user_notes>\n\n", text::neutralize(&notes)));
    }
    let examples = examples_for(ctx, &address);
    if !examples.is_empty() {
        user.push_str("<examples>\n");
        for e in &examples {
            user.push_str(&format!(
                "<example date=\"{}\" subject=\"{}\">\n{}\n</example>\n",
                &e.sent_at.get(..10).unwrap_or(""),
                text::neutralize(&e.subject).replace('"', "'"),
                text::neutralize(&text::truncate(&e.body, MAX_EXAMPLE_CHARS))
            ));
        }
        user.push_str("</examples>\n\n");
    }
    user.push_str(&today_line());
    user.push_str("\n\n");
    user.push_str(&mail_block(m, m.received_date_time.as_deref().unwrap_or_default(), MAX_MAIL_CHARS));
    if let Some(i) = instruction.filter(|i| !i.trim().is_empty()) {
        user.push_str(&format!(
            "\n\n<instruction>Extra wish from the owner for this reply: {}</instruction>",
            text::neutralize(i.trim())
        ));
    }
    user.push_str("\n\nWrite the reply.");

    let system = prompts::draft_system(&ctx.name(), &ctx.mail());
    let model = ctx.settings.draft_model().to_string();
    let reply = call(
        Request {
            model: &model,
            system: &system,
            user,
            schema: None,
            effort: "medium",
            max_tokens: 16_000,
        },
        "draft",
        &ctx.settings,
        background,
    )
    .await?;
    Ok((reply.text, reply.model))
}

// ---- Sent-mail index ----

/// Brings the index of sent mail up to date. The first run reads back up to
/// a year (capped), later runs only what is new. Returns the number added.
pub async fn sync_sent(backend: &Backend, ctx: &Ctx, max_pages: usize) -> Result<usize> {
    let id = ctx.id().to_string();
    let mut st = store::sent_state(&id);
    let cutoff = store::days_ago(365);
    let mut added = 0usize;
    let mut newest_seen: Option<String> = None;
    match backend {
        Backend::Graph(g) => {
            let mut next: Option<String> = None;
            'pages: for _ in 0..max_pages {
                let (items, n) = g.sent_items_page(next.as_deref(), 50).await?;
                for it in items {
                    let sent_at = store::norm_date(&it.sent_date_time.clone().unwrap_or_default());
                    if newest_seen.is_none() {
                        newest_seen = Some(sent_at.clone());
                    }
                    if sent_at < cutoff {
                        st.full_done = true;
                        break 'pages;
                    }
                    // Caught up with an earlier run.
                    if st.full_done && st.newest.as_deref().is_some_and(|nw| sent_at.as_str() <= nw) {
                        break 'pages;
                    }
                    if store::has_sent(&id, &it.id) {
                        continue;
                    }
                    let raw = it.unique_body.as_ref().map(|b| text::body_text(&b.content_type, &b.content)).unwrap_or_default();
                    let mut to = recipients(&it.to_recipients);
                    to.extend(recipients(&it.cc_recipients));
                    let mail = SentMail {
                        message_id: it.id.clone(),
                        sent_at,
                        subject: it.subject.clone().unwrap_or_default(),
                        body: text::strip_quoted(&raw),
                    };
                    store::save_sent(&id, &mail, &to)?;
                    added += 1;
                }
                match n {
                    Some(link) => next = Some(link),
                    None => {
                        st.full_done = true;
                        break;
                    }
                }
            }
        }
        // Not reached while the assistant is Office 365-only (see O365_ONLY);
        // kept for when IMAP accounts join.
        Backend::Imap(_) => {
            let per_page = 25u32;
            'imap: for page in 0..max_pages as u32 {
                let list = backend.list_messages("sentitems", per_page, page * per_page, false, None).await?;
                if list.messages.is_empty() {
                    st.full_done = true;
                    break;
                }
                for m in &list.messages {
                    let when = m.sent_date_time.clone().or_else(|| m.received_date_time.clone()).unwrap_or_default();
                    let sent_at = store::norm_date(&when);
                    if newest_seen.is_none() {
                        newest_seen = Some(sent_at.clone());
                    }
                    if sent_at < cutoff {
                        st.full_done = true;
                        break 'imap;
                    }
                    if store::has_sent(&id, &m.id) {
                        if st.full_done {
                            break 'imap;
                        }
                        continue;
                    }
                    let Ok(full) = backend.get_message(&m.id).await else { continue };
                    let raw = full.body.as_ref().map(|b| text::body_text(&b.content_type, &b.content)).unwrap_or_default();
                    let mut to = recipients(&full.to_recipients);
                    to.extend(recipients(&full.cc_recipients));
                    let mail = SentMail {
                        message_id: m.id.clone(),
                        sent_at,
                        subject: full.subject.clone().unwrap_or_default(),
                        body: text::strip_quoted(&raw),
                    };
                    store::save_sent(&id, &mail, &to)?;
                    added += 1;
                }
                if !list.has_more {
                    st.full_done = true;
                    break;
                }
            }
        }
    }
    if let Some(n) = newest_seen {
        if st.newest.as_deref().is_none_or(|old| n.as_str() > old) {
            st.newest = Some(n);
        }
    }
    st.synced_at = chrono::Utc::now().timestamp();
    store::set_sent_state(&id, &st)?;
    Ok(added)
}

// ---- Tauri commands ----

fn active() -> Result<(config::AppConfig, StoredAccount), String> {
    let cfg = config::load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Nog geen verbinding ingesteld.".to_string())?;
    let id = cfg.active_account.clone().ok_or_else(|| "Niet ingelogd.".to_string())?;
    let acc = cfg
        .accounts
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or_else(|| "Onbekend account.".to_string())?;
    Ok((cfg, acc))
}

async fn active_ctx() -> Result<(Backend, Ctx), String> {
    let (cfg, acc) = active()?;
    let backend = Backend::for_account(&cfg, &acc).await?;
    Ok((
        backend,
        Ctx {
            account: acc,
            settings: store::settings(),
        },
    ))
}

/// The assistant (analysis, style, sent index) covers Office 365 accounts
/// only for now; the "AI reply" menu also works on IMAP, without learning.
const O365_ONLY: &str = "De AI-assistent werkt voorlopig alleen voor Office 365-accounts.";

fn is_o365(acc: &StoredAccount) -> bool {
    matches!(acc.kind, AccountKind::Office365)
}

async fn assistant_ctx() -> Result<(Backend, Ctx), String> {
    let (backend, ctx) = active_ctx().await?;
    if !is_o365(&ctx.account) {
        return Err(O365_ONLY.into());
    }
    Ok((backend, ctx))
}

/// Makes sure a first draft has something to learn from: when the index of
/// this account was never filled, read the newest sent mail first.
async fn warm_index(backend: &Backend, ctx: &Ctx) {
    if store::sent_state(ctx.id()).synced_at == 0 {
        let _ = sync_sent(backend, ctx, 2).await;
    }
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn ai_get_settings() -> AiSettings {
    store::settings()
}

#[tauri::command]
pub fn ai_save_settings(settings: AiSettings) -> Result<(), String> {
    store::save_settings(&settings).map_err(err)
}

/// Keeps the language of summaries and task texts in step with the app.
#[tauri::command]
pub fn ai_set_lang(lang: String) -> Result<(), String> {
    let mut s = store::settings();
    let lang = if lang == "en" { "en" } else { "nl" };
    if s.lang != lang {
        s.lang = lang.into();
        store::save_settings(&s).map_err(err)?;
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentIndexInfo {
    account_id: String,
    count: i64,
    full_done: bool,
    synced_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    usage: store::MonthUsage,
    limit_usd: f64,
    limit_reached: bool,
    sent: Vec<SentIndexInfo>,
}

#[tauri::command]
pub fn ai_overview() -> Overview {
    let settings = store::settings();
    let usage = store::month_usage();
    let accounts = config::load().ok().flatten().map(|c| c.accounts).unwrap_or_default();
    let sent = accounts
        .iter()
        .map(|a| {
            let st = store::sent_state(&a.id);
            SentIndexInfo {
                account_id: a.id.clone(),
                count: store::sent_count(&a.id),
                full_done: st.full_done,
                synced_at: st.synced_at,
            }
        })
        .collect();
    Overview {
        limit_reached: usage.cost_usd >= settings.monthly_limit_usd,
        usage,
        limit_usd: settings.monthly_limit_usd,
        sent,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageInfo {
    analysis: Option<Analysis>,
    draft: Option<store::Draft>,
    known: bool,
}

#[tauri::command]
pub fn ai_message_info(message_id: String, address: Option<String>) -> Result<MessageInfo, String> {
    let (_, acc) = active()?;
    let draft = store::draft(&acc.id, &message_id).filter(|d| d.state == "ready");
    let ctx = Ctx {
        account: acc,
        settings: store::settings(),
    };
    let known = address.map(|a| is_known(&ctx, &a.to_lowercase())).unwrap_or(false);
    Ok(MessageInfo {
        analysis: store::analysis(ctx.id(), &message_id),
        draft,
        known,
    })
}

#[tauri::command]
pub fn ai_statuses(ids: Vec<String>) -> Result<std::collections::HashMap<String, store::StatusBadge>, String> {
    let (_, acc) = active()?;
    Ok(store::statuses(&acc.id, &ids))
}

/// Analyse on request (button), whatever the background settings are.
#[tauri::command]
pub async fn ai_analyze(message_id: String) -> Result<Analysis, String> {
    let (backend, ctx) = assistant_ctx().await?;
    let m = backend.get_message(&message_id).await.map_err(err)?;
    warm_index(&backend, &ctx).await;
    analyze(&ctx, &m, true).await.map_err(err)
}

/// A reply in the owner's style. `keep` = store it as the message's draft
/// (the draft card); otherwise it only goes back to the caller (compose).
#[tauri::command]
pub async fn ai_draft(message_id: String, instruction: Option<String>, keep: bool) -> Result<String, String> {
    let (backend, ctx) = active_ctx().await?;
    let m = backend.get_message(&message_id).await.map_err(err)?;
    if is_o365(&ctx.account) {
        warm_index(&backend, &ctx).await;
    }
    let (text, model) = write_draft(&ctx, &m, instruction.as_deref(), false).await.map_err(err)?;
    if keep {
        store::save_draft(ctx.id(), &m.id, m.conversation_id.as_deref(), &text, &model).map_err(err)?;
    }
    Ok(text)
}

/// "used" (opened in compose) or "dismissed" (thrown away).
#[tauri::command]
pub fn ai_set_draft_state(message_id: String, state: String) -> Result<(), String> {
    let (_, acc) = active()?;
    let state = if state == "used" { "used" } else { "dismissed" };
    store::set_draft_state(&acc.id, &message_id, state).map_err(err)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleInfo {
    /// Where the profile comes from: "contact:...", "domain:..." or "global".
    scope_key: Option<String>,
    profile: Option<StyleProfile>,
    sample_count: i64,
    updated_at: Option<String>,
    /// The user's own notes per scope for this address.
    contact_notes: String,
    domain_notes: String,
    global_notes: String,
    contact_key: String,
    domain_key: Option<String>,
    sent_to_contact: i64,
}

fn style_info(ctx: &Ctx, address: &str, row: Option<StyleRow>) -> StyleInfo {
    let domain = store::domain_of(address);
    let domain_key = (!domain.is_empty() && !is_free_mail(&domain) && domain != store::domain_of(&ctx.mail()))
        .then(|| format!("domain:{domain}"));
    let notes = |key: &str| store::style(ctx.id(), key).map(|r| r.notes).unwrap_or_default();
    let contact_key = format!("contact:{address}");
    StyleInfo {
        scope_key: row.as_ref().map(|r| r.scope_key.clone()),
        profile: row.as_ref().and_then(|r| r.profile.clone()),
        sample_count: row.as_ref().map(|r| r.sample_count).unwrap_or(0),
        updated_at: row.as_ref().map(|r| r.updated_at.clone()),
        contact_notes: notes(&contact_key),
        domain_notes: domain_key.as_deref().map(notes).unwrap_or_default(),
        global_notes: notes("global"),
        contact_key,
        domain_key,
        sent_to_contact: store::count_sent_to(ctx.id(), address, "0000"),
    }
}

/// The writing style that applies to an address (learned on first view).
#[tauri::command]
pub async fn ai_style(address: String, relearn: bool) -> Result<StyleInfo, String> {
    let (backend, ctx) = assistant_ctx().await?;
    let address = address.trim().to_lowercase();
    warm_index(&backend, &ctx).await;
    let row = ensure_style(&ctx, &address, relearn, false).await.map_err(err)?;
    Ok(style_info(&ctx, &address, row))
}

#[tauri::command]
pub fn ai_save_style_notes(scope_key: String, notes: String) -> Result<(), String> {
    let (_, acc) = active()?;
    let valid = scope_key == "global" || scope_key.starts_with("contact:") || scope_key.starts_with("domain:");
    if !valid {
        return Err("Onbekende stijl.".into());
    }
    store::save_style_notes(&acc.id, &scope_key, notes.trim()).map_err(err)
}

/// Reads new sent mail into the index now (button in Settings).
#[tauri::command]
pub async fn ai_sync_sent() -> Result<usize, String> {
    let (backend, ctx) = assistant_ctx().await?;
    sync_sent(&backend, &ctx, 12).await.map_err(err)
}

#[tauri::command]
pub fn ai_clear_data() -> Result<(), String> {
    store::clear_data().map_err(err)
}

/// Is this account one the background worker may process?
pub fn account_enabled(settings: &AiSettings, acc: &StoredAccount) -> bool {
    settings.enabled
        && settings.accounts.contains(&acc.id)
        && is_o365(acc)
}
