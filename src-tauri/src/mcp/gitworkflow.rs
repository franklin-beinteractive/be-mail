//! What GitWorkflow, the user's Git app, may ask over the same pipe: show the
//! inbox, read a conversation with its attachments, and label a mail that
//! became a job there.
//!
//! Apart from the MCP tools, with a switch of its own (Settings > AI). An AI
//! client cannot get here: the bridge never fills in `Request::app`. Nothing
//! in this file sends, deletes or moves mail; the label is all it writes.
//!
//! Every refusal has a code, which is also how GitWorkflow tells this version
//! from an older one that does not know these calls.

use super::tools::{self, text_of, Access};
use crate::ai::text;
use crate::graph::ThreadMessage;
use crate::models::{ItemBody, Message, Recipient};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// What `Request::app` says.
pub const APP: &str = "gitworkflow";

/// The Outlook category of a mail that became a job.
const LABEL: &str = "GitWorkflow";
const PAGE_MAX: u32 = 50;
/// Characters of one message.
const TEXT_MAX: usize = 40_000;
/// Characters of base64: a little over 20 MB, where GitWorkflow stops too.
const CONTENT_MAX: usize = 28 * 1024 * 1024;
/// How long GitWorkflow waits for a mail before it asks again.
const WAIT: Duration = Duration::from_secs(25);

#[derive(Debug)]
pub struct Refusal {
    pub code: &'static str,
    pub text: String,
}

fn refuse(code: &'static str, text: impl Into<String>) -> Refusal {
    Refusal { code, text: text.into() }
}

fn failed(e: impl std::fmt::Display) -> Refusal {
    refuse("failed", text_of(e))
}

type Answer = Result<Value, Refusal>;

pub async fn call(tool: &str, args: Value) -> Answer {
    let grant = super::load().gitworkflow;
    if !grant.enabled {
        return Err(refuse("off", "Access for GitWorkflow is switched off in BE-Mail."));
    }
    let access = Access::new(&grant.accounts).map_err(|e| refuse("no_account", e))?;
    match tool {
        "status" => return Ok(status(&access)),
        // Only waits, so it does not take a turn.
        "wait" => return Ok(json!({ "mail": wait().await })),
        _ => {}
    }
    let _turn = tools::turn().await;
    match tool {
        "inbox" => inbox(&access, parse(args)?).await,
        "conversation" => conversation(&access, parse(args)?).await,
        "attachment" => attachment(&access, parse(args)?).await,
        "mark" => mark(&access, parse(args)?).await,
        _ => Err(refuse("unknown", format!("Unknown call: {tool}"))),
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, Refusal> {
    serde_json::from_value(args).map_err(|e| refuse("invalid", format!("Invalid arguments: {e}")))
}

fn status(access: &Access) -> Value {
    let accounts: Vec<Value> = access
        .accounts
        .iter()
        .map(|a| json!({ "id": a.id, "mail": a.mail, "name": a.display_name }))
        .collect();
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "accounts": accounts,
        "active": access.default_account().id,
    })
}

// ---- Reading ----

fn person(r: &Option<Recipient>) -> Value {
    let e = r.as_ref().map(|r| &r.email_address);
    json!({
        "name": e.and_then(|e| e.name.clone()).unwrap_or_default(),
        "address": e.and_then(|e| e.address.clone()).unwrap_or_default(),
    })
}

fn is_mine(m: &Message, me: &str) -> bool {
    let from = m.from.as_ref().and_then(|r| r.email_address.address.as_deref());
    !me.is_empty() && from.is_some_and(|a| a.eq_ignore_ascii_case(me))
}

/// What a list needs of a message.
fn row(m: &Message, me: &str) -> Value {
    json!({
        "id": m.id,
        "conversation": m.conversation_id,
        "subject": m.subject.clone().unwrap_or_default(),
        "from": person(&m.from),
        "mine": is_mine(m, me),
        "date": m.received_date_time,
        "unread": m.is_read == Some(false),
        "attachments": m.has_attachments == Some(true),
        "important": m.importance.as_deref().is_some_and(|i| i.eq_ignore_ascii_case("high")),
        "flagged": m.flag.as_ref().and_then(|f| f.flag_status.as_deref()) == Some("flagged"),
        "labels": m.categories.clone().unwrap_or_default(),
        "preview": tools::one_line(m.body_preview.as_deref().unwrap_or_default()),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InboxArgs {
    #[serde(default)]
    account: Option<String>,
    /// Words to find in every folder; the inbox itself without.
    #[serde(default)]
    search: String,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    skip: u32,
    limit: u32,
}

async fn inbox(access: &Access, args: InboxArgs) -> Answer {
    let (client, account) = access.client(&args.account).await.map_err(failed)?;
    let limit = args.limit.clamp(1, PAGE_MAX);
    let search = args.search.trim();
    let page = if search.is_empty() {
        client.list_messages("inbox", limit, args.skip, false, args.unread.then_some("unread")).await
    } else {
        client.find_mail(search, limit).await
    }
    .map_err(failed)?;
    let me = account.mail.as_deref().unwrap_or_default();
    // Counted before the private ones go, so the next page starts right.
    let seen = page.messages.len();
    let rows: Vec<Value> = page.messages.iter().filter(|m| !access.is_private(m)).map(|m| row(m, me)).collect();
    // Search has no second page: its hits come in no order to go on from.
    let next = (page.has_more && search.is_empty()).then(|| args.skip as usize + seen);
    Ok(json!({ "messages": rows, "next": next }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversationArgs {
    #[serde(default)]
    account: Option<String>,
    conversation: String,
}

/// Exchange writes these as base64, in either alphabet. It goes into a filter
/// and not into the path of a URL.
fn conversation_id(id: &str) -> Result<&str, Refusal> {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=' | '+' | '/');
    if id.is_empty() || id.len() > 1000 || !id.chars().all(safe) {
        return Err(refuse("invalid", "That is not a conversation id."));
    }
    Ok(id)
}

/// The messages, oldest first, each with what it adds to the conversation.
async fn conversation(access: &Access, args: ConversationArgs) -> Answer {
    let id = conversation_id(&args.conversation)?;
    let (client, account) = access.client(&args.account).await.map_err(failed)?;
    let me = account.mail.as_deref().unwrap_or_default();
    let mut thread = client.thread(id).await.map_err(failed)?;
    thread.retain(|t| !access.is_private(&t.message));
    if thread.is_empty() {
        return Err(refuse("gone", "This conversation is not in the mailbox any more."));
    }
    thread.reverse();
    let mut messages = Vec::new();
    for (i, t) in thread.iter().enumerate() {
        let m = &t.message;
        let body = own_body(t, i == 0);
        let mut one = row(m, me);
        one["to"] = json!(crate::ai::display(&m.to_recipients));
        one["cc"] = json!(crate::ai::display(&m.cc_recipients));
        one["messageId"] = json!(t.internet_message_id.as_deref().map(|i| i.trim_matches(['<', '>'])));
        one["text"] = json!(text::truncate(&own_text(t, body), TEXT_MAX));
        // Graph leaves pictures inside the text out of `hasAttachments`, and a
        // screenshot is most often just that.
        let has_files = m.has_attachments == Some(true) || body.is_some_and(|b| b.content.contains("cid:"));
        one["files"] = if has_files {
            // `null` when the list could not be read, which is not "none".
            let files = client.list_attachments(&m.id).await.ok().map(|list| {
                list.into_iter()
                    .map(|a| {
                        json!({ "id": a.id, "name": a.name.unwrap_or_default(), "size": a.size.unwrap_or(0),
                                "inline": a.is_inline == Some(true) })
                    })
                    .collect::<Vec<_>>()
            });
            json!(files)
        } else {
            json!([])
        };
        messages.push(one);
    }
    Ok(json!({ "messages": messages }))
}

/// The part of a message that is its own. The first one counts in full, as
/// what it quotes is not here as a message; and so does a forward, which is
/// about what it quotes.
fn own_body(t: &ThreadMessage, first: bool) -> Option<&ItemBody> {
    let whole = t.message.body.as_ref();
    let own = t.unique_body.as_ref();
    if first || is_forward(t.message.subject.as_deref().unwrap_or_default()) {
        whole.or(own)
    } else {
        own.or(whole)
    }
}

fn is_forward(subject: &str) -> bool {
    let subject = subject.trim_start().to_lowercase();
    ["fw:", "fwd:", "doorst:", "wg:", "tr:"].iter().any(|p| subject.starts_with(p))
}

fn own_text(t: &ThreadMessage, body: Option<&ItemBody>) -> String {
    let read = |b: &ItemBody| text::body_text(&b.content_type, &b.content);
    let own = body.map(read).unwrap_or_default();
    if !own.is_empty() {
        return own;
    }
    // Exchange found nothing of its own in it: then what is above the quote.
    t.message.body.as_ref().map(|b| text::strip_quoted(&read(b))).unwrap_or_default()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachmentArgs {
    #[serde(default)]
    account: Option<String>,
    message: String,
    attachment: String,
}

/// The ids come from `conversation`, which left out what has to stay private.
async fn attachment(access: &Access, args: AttachmentArgs) -> Answer {
    let bad = |e| refuse("invalid", e);
    let message = tools::message_id(&args.message).map_err(bad)?;
    let id = tools::message_id(&args.attachment).map_err(bad)?;
    let (client, _) = access.client(&args.account).await.map_err(failed)?;
    let (name, data) = client.attachment_content(message, id).await.map_err(failed)?;
    let Some(data) = data else {
        return Err(refuse("not_a_file", "an attached e-mail or a link, not a file"));
    };
    if data.len() > CONTENT_MAX {
        return Err(refuse("too_big", "too big to hand over"));
    }
    Ok(json!({ "name": name, "data": data }))
}

/// Labels the newest message someone else wrote, so the mailbox shows which
/// conversations were picked up.
async fn mark(access: &Access, args: ConversationArgs) -> Answer {
    let id = conversation_id(&args.conversation)?;
    let (client, account) = access.client(&args.account).await.map_err(failed)?;
    let me = account.mail.as_deref().unwrap_or_default();
    let messages = client.conversation(id).await.map_err(failed)?;
    let newest = messages.iter().find(|m| !is_mine(m, me)).or(messages.first());
    let Some(m) = newest.filter(|m| !access.is_private(m)) else {
        return Err(refuse("gone", "This conversation is not in the mailbox any more."));
    };
    let mut labels = m.categories.clone().unwrap_or_default();
    if !labels.iter().any(|l| l == LABEL) {
        labels.push(LABEL.to_string());
        client.set_message_categories(&m.id, &labels).await.map_err(failed)?;
    }
    Ok(json!({}))
}

// ---- "To GitWorkflow" in the reader ----

/// A conversation the user sent to GitWorkflow from here.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Sent {
    account: String,
    conversation: String,
    subject: String,
}

static SENT: Mutex<VecDeque<Sent>> = Mutex::new(VecDeque::new());
static ARRIVED: Notify = Notify::const_new();
static WAITING: AtomicUsize = AtomicUsize::new(0);
static LAST_SEEN: Mutex<Option<Instant>> = Mutex::new(None);
/// Between two waits GitWorkflow is gone for a moment.
const BETWEEN: Duration = Duration::from_secs(5);

fn locked<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// GitWorkflow, for as long as it waits; also when it hangs up halfway.
struct Listener;

impl Listener {
    fn new() -> Self {
        WAITING.fetch_add(1, Ordering::SeqCst);
        Listener
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, Ordering::SeqCst);
        *locked(&LAST_SEEN) = Some(Instant::now());
    }
}

async fn wait() -> Option<Sent> {
    let _here = Listener::new();
    let until = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(sent) = locked(&SENT).pop_front() {
            return Some(sent);
        }
        tokio::time::timeout_at(until, ARRIVED.notified()).await.ok()?;
    }
}

fn is_listening() -> bool {
    WAITING.load(Ordering::SeqCst) > 0 || locked(&LAST_SEEN).is_some_and(|at| at.elapsed() < BETWEEN)
}

/// Hands a conversation to GitWorkflow, which opens its proposal. False when
/// GitWorkflow is not running; nothing is kept for later then.
#[tauri::command]
pub fn gitworkflow_send(account_id: String, conversation_id: String, subject: String) -> bool {
    let grant = super::load().gitworkflow;
    if !grant.enabled || !grant.accounts.contains(&account_id) || !is_listening() {
        return false;
    }
    locked(&SENT).push_back(Sent { account: account_id, conversation: conversation_id, subject });
    ARRIVED.notify_one();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(subject: &str, body: &str, own: Option<&str>) -> ThreadMessage {
        serde_json::from_value(json!({
            "id": "AAA=", "subject": subject, "conversationId": "C=",
            "from": { "emailAddress": { "name": "Ann", "address": "Ann@Example.com" } },
            "receivedDateTime": "2026-12-01T10:00:00Z",
            "internetMessageId": "<abc@example.com>",
            "body": { "contentType": "html", "content": body },
            "uniqueBody": own.map(|o| json!({ "contentType": "html", "content": o })),
        }))
        .unwrap()
    }

    fn told(t: &ThreadMessage, first: bool) -> String {
        own_text(t, own_body(t, first))
    }

    #[test]
    fn a_reply_tells_only_what_is_new_and_the_first_message_everything() {
        let body = "<p>Akkoord</p><p>Van: Piet<br>Verzonden: gisteren</p><p>De vraag</p>";
        let reply = message("RE: Vraag", body, Some("<p>Akkoord</p>"));
        assert_eq!(told(&reply, false), "Akkoord");
        assert!(told(&reply, true).contains("De vraag"));
    }

    #[test]
    fn a_forward_keeps_what_it_is_about() {
        let forward = message("FW: Vraag", "<p>Zie onder</p><p>De vraag</p>", Some("<p>Zie onder</p>"));
        assert!(told(&forward, false).contains("De vraag"));
    }

    #[test]
    fn without_text_of_its_own_the_part_above_the_quote_counts() {
        let body = "<p>Prima</p><p>Van: Piet<br>Verzonden: gisteren</p><p>De vraag</p>";
        assert_eq!(told(&message("RE: Vraag", body, Some("<html><body></body></html>")), false), "Prima");
        assert_eq!(told(&message("RE: Vraag", "<p>Alles</p>", None), false), "Alles");
    }

    #[test]
    fn a_row_knows_the_users_own_mail() {
        let m = message("Vraag", "", None).message;
        assert_eq!(row(&m, "ann@example.com")["mine"], true);
        assert_eq!(row(&m, "me@example.com")["mine"], false);
        assert_eq!(row(&m, "")["mine"], false);
    }

    #[test]
    fn a_conversation_id_is_only_base64() {
        assert!(conversation_id("AAQkAGI1-_+/x=").is_ok());
        for bad in ["", "x' or 1 eq 1", "x\"", "a b", "x?y"] {
            assert!(conversation_id(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_sent_conversation_reaches_the_one_that_waits() {
        assert!(!is_listening());
        let waiting = tokio::spawn(wait());
        while !is_listening() {
            tokio::task::yield_now().await;
        }
        let sent = Sent { account: "a".into(), conversation: "c".into(), subject: "s".into() };
        locked(&SENT).push_back(sent.clone());
        ARRIVED.notify_one();
        assert_eq!(waiting.await.unwrap(), Some(sent));
        // Just gone, so most likely about to ask again.
        assert!(is_listening());
    }
}
