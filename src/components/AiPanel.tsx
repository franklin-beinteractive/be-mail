// AI strip in the reader, above the message body: what to do with this mail
// (status + one-line reason), a short summary, a suggested task and a draft
// reply in the user's own style. Nothing here sends mail: "Open" puts the
// draft in the compose window, where the user decides.
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import type { TextKey } from "../lib/i18n";
import type { AiMessageInfo, Message } from "../lib/types";
import { senderAddress, senderName } from "../lib/format";
import { TodoIcon } from "./Icons";
import AiStyleDialog from "./AiStyleDialog";

export interface TaskPrefill {
  title?: string;
  note?: string;
  followUp?: string;
}

/** Card description from an analysis: the summary, then the bullets. */
export function taskNote(summary: string, bullets: string[]): string {
  const list = bullets.map((b) => `- ${b}`).join("\n");
  return [summary.trim(), list].filter(Boolean).join("\n\n");
}

/** Extra wishes for "another version" of a draft. Sent to Claude, so in
 *  English; the reply itself follows the language of the mail. */
const REWRITE: Record<string, string> = {
  shorter: "Make the reply clearly shorter and more to the point.",
  formal: "Make the reply more formal (in Dutch: use 'u').",
  friendly: "Make the reply warmer and friendlier, without becoming wordy.",
  other: "Write a different version of the reply with other wording.",
};

export default function AiPanel({
  message,
  hasKey,
  onOpenDraft,
  onMakeTask,
}: {
  message: Message;
  hasKey: boolean;
  onOpenDraft: (text: string) => void;
  onMakeTask: (prefill: TaskPrefill) => void;
}) {
  const { t, tip, notify, settings } = useApp();
  const [info, setInfo] = useState<AiMessageInfo | null>(null);
  const [busy, setBusy] = useState<"analyze" | "draft" | null>(null);
  const [styleOpen, setStyleOpen] = useState(false);
  const address = senderAddress(message.from?.emailAddress);

  useEffect(() => {
    setInfo(null);
    setBusy(null);
    let alive = true;
    const load = () =>
      api
        .aiMessageInfo(message.id, address)
        .then((i) => alive && setInfo(i))
        .catch(() => {});
    void load();
    // The background worker reports each analysis and draft it stores.
    const un = listen<{ messageId: string }>("ai-updated", (e) => {
      if (e.payload.messageId === message.id) void load();
    });
    return () => {
      alive = false;
      un.then((f) => f());
    };
  }, [message.id, address]);

  if (!hasKey && !info?.analysis && !info?.draft) return null;

  const analysis = info?.analysis ?? null;
  const draft = info?.draft ?? null;
  const wantsReply = analysis && (analysis.status === "reply" || analysis.status === "action");

  async function analyze() {
    setBusy("analyze");
    try {
      const a = await api.aiAnalyze(message.id);
      setInfo((i) => ({ analysis: a, draft: i?.draft ?? null, known: a.known }));
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setBusy(null);
    }
  }

  async function writeDraft(kind?: keyof typeof REWRITE) {
    setBusy("draft");
    try {
      const body = await api.aiDraft(message.id, kind ? REWRITE[kind] : null, true);
      setInfo((i) => ({
        analysis: i?.analysis ?? null,
        known: i?.known ?? false,
        draft: {
          messageId: message.id,
          body,
          model: "",
          state: "ready",
          createdAt: new Date().toISOString(),
        },
      }));
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setBusy(null);
    }
  }

  async function dismiss() {
    await api.aiSetDraftState(message.id, "dismissed").catch(() => {});
    setInfo((i) => (i ? { ...i, draft: null } : i));
  }

  function open() {
    if (!draft) return;
    onOpenDraft(draft.body);
    void api.aiSetDraftState(message.id, "used").catch(() => {});
    setInfo((i) => (i ? { ...i, draft: null } : i));
  }

  const task = analysis?.task;
  const due = task?.dueDate
    ? new Date(task.dueDate + "T12:00:00").toLocaleDateString(settings.lang === "en" ? "en-GB" : "nl-NL", {
        weekday: "short",
        day: "numeric",
        month: "short",
      })
    : "";

  return (
    <div className="ai-panel" aria-live="polite">
      <div className="ai-row">
        <span className="ai-spark" aria-hidden="true">✨</span>
        {analysis ? (
          <span className={"ai-status s-" + analysis.status}>
            {t(("aiStatus_" + analysis.status) as TextKey)}
          </span>
        ) : (
          hasKey && (
            <button
              className="btn ghost small-btn"
              onClick={() => void analyze()}
              disabled={busy !== null}
              title={tip("tipAiAnalyze")}
            >
              {busy === "analyze" ? t("aiAnalyzing") : t("aiAnalyze")}
            </button>
          )
        )}
        {info?.known && <span className="ai-known">{t("aiKnownContact")}</span>}
        <span className="spacer" />
        {hasKey && address && (
          <button
            className="btn ghost small-btn"
            onClick={() => setStyleOpen(true)}
            title={tip("tipAiStyle")}
          >
            {t("aiStyle")}
          </button>
        )}
      </div>

      {analysis?.reason && <p className="ai-reason">{analysis.reason}</p>}
      {analysis?.suspicious && <div className="ai-warning">{t("aiSuspicious")}</div>}
      {analysis?.summary && <p className="ai-summary">{analysis.summary}</p>}

      {task && (
        <div className="ai-task">
          <TodoIcon size={16} />
          <span className="ai-task-text">
            {t("aiTaskSuggested")}: <strong>{task.title}</strong>
            {due && <span className="muted"> · {due}</span>}
          </span>
          <button
            className="btn small-btn"
            onClick={() =>
              onMakeTask({
                title: task.title,
                note: taskNote(analysis?.summary ?? "", task.bullets),
                followUp: task.dueDate || undefined,
              })
            }
          >
            {t("aiTaskMake")}
          </button>
        </div>
      )}

      {draft ? (
        <div className="ai-draft">
          <div className="ai-draft-head">
            <strong>{t("aiDraftReady")}</strong>
            <span className="muted small">{t("aiDraftNote")}</span>
          </div>
          <div className="ai-draft-body">{draft.body}</div>
          <div className="ai-draft-actions">
            <button className="btn primary small-btn" onClick={open} disabled={busy !== null}>
              {t("aiDraftOpen")}
            </button>
            <button className="btn small-btn" onClick={() => void writeDraft("shorter")} disabled={busy !== null}>
              {t("aiDraftShorter")}
            </button>
            <button className="btn small-btn" onClick={() => void writeDraft("formal")} disabled={busy !== null}>
              {t("aiDraftFormal")}
            </button>
            <button className="btn small-btn" onClick={() => void writeDraft("friendly")} disabled={busy !== null}>
              {t("aiDraftFriendly")}
            </button>
            <button className="btn small-btn" onClick={() => void writeDraft("other")} disabled={busy !== null}>
              {t("aiDraftOther")}
            </button>
            <span className="spacer" />
            <button className="btn ghost small-btn" onClick={() => void dismiss()} disabled={busy !== null}>
              {t("aiDraftDismiss")}
            </button>
          </div>
          {busy === "draft" && <p className="muted small">{t("aiDraftWriting")}</p>}
        </div>
      ) : (
        hasKey &&
        wantsReply && (
          <div className="ai-row">
            <button className="btn small-btn" onClick={() => void writeDraft()} disabled={busy !== null}>
              {busy === "draft" ? t("aiDraftWriting") : t("aiDraftMake")}
            </button>
          </div>
        )
      )}

      {styleOpen && (
        <AiStyleDialog
          address={address}
          name={senderName(message.from?.emailAddress) || address}
          onClose={() => setStyleOpen(false)}
        />
      )}
    </div>
  );
}
