// How the user writes to one sender, as learned from their sent mail, plus
// the user's own notes (per person, per company and in general) that win
// over what the AI learned. Opening it learns the profile when there is none
// yet, which takes a few seconds.
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import type { AiStyleInfo } from "../lib/types";
import { CloseIcon } from "./Icons";

export default function AiStyleDialog({
  address,
  name,
  onClose,
}: {
  address: string;
  name: string;
  onClose: () => void;
}) {
  const { t, notify } = useApp();
  const [info, setInfo] = useState<AiStyleInfo | null>(null);
  const [loading, setLoading] = useState(true);
  const [notes, setNotes] = useState({ contact: "", domain: "", global: "" });
  const [saving, setSaving] = useState(false);

  async function load(relearn = false) {
    setLoading(true);
    try {
      const i = await api.aiStyle(address, relearn);
      setInfo(i);
      setNotes({ contact: i.contactNotes, domain: i.domainNotes, global: i.globalNotes });
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [address]);

  async function save() {
    if (!info) return;
    setSaving(true);
    try {
      if (notes.contact !== info.contactNotes) await api.aiSaveStyleNotes(info.contactKey, notes.contact);
      if (info.domainKey && notes.domain !== info.domainNotes)
        await api.aiSaveStyleNotes(info.domainKey, notes.domain);
      if (notes.global !== info.globalNotes) await api.aiSaveStyleNotes("global", notes.global);
      onClose();
    } catch (e) {
      notify(String(e), "error");
      setSaving(false);
    }
  }

  const domain = info?.domainKey?.slice("domain:".length) ?? "";
  const scope = info?.scopeKey ?? "";
  const source = !info?.profile
    ? t("aiStyleNone")
    : scope.startsWith("contact:")
      ? t("aiStyleFrom_contact").replace("{n}", String(info.sampleCount))
      : scope.startsWith("domain:")
        ? t("aiStyleFrom_domain")
            .replace("{n}", String(info.sampleCount))
            .replace("{domain}", scope.slice("domain:".length))
        : t("aiStyleFrom_global").replace("{n}", String(info.sampleCount));

  const p = info?.profile;
  const rows: [string, string][] = p
    ? [
        [t("aiStyleGreeting"), p.greeting],
        [t("aiStyleAddress"), p.addressForm],
        [t("aiStyleTone"), p.tone],
        [t("aiStyleLength"), p.length],
        [t("aiStyleClosing"), p.closing],
        [t("aiStyleLanguage"), p.language],
        [t("aiStyleTraits"), p.traits.join("; ")],
      ]
    : [];

  return createPortal(
    <div
      className="overlay"
      role="dialog"
      aria-modal="true"
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <div className="dialog ai-style-dialog">
        <header className="dialog-head">
          <h2>{t("aiStyleTitle").replace("{name}", name)}</h2>
          <button className="icon-btn" onClick={onClose} aria-label={t("cancel")}>
            <CloseIcon size={18} />
          </button>
        </header>
        <div className="dialog-body">
          {loading ? (
            <p className="muted">{t("aiLoadingStyle")}</p>
          ) : (
            <>
              <p className="muted small">{source}</p>
              {rows.length > 0 && (
                <dl className="ai-style-grid">
                  {rows
                    .filter(([, v]) => v.trim())
                    .map(([k, v]) => (
                      <div key={k} className="ai-style-row">
                        <dt>{k}</dt>
                        <dd>{v}</dd>
                      </div>
                    ))}
                </dl>
              )}
              <p className="muted small">{t("aiNotesHint")}</p>
              <label className="setting-col">
                <span>{t("aiNotesContact")}</span>
                <textarea
                  rows={2}
                  value={notes.contact}
                  onChange={(e) => setNotes({ ...notes, contact: e.target.value })}
                />
              </label>
              {info?.domainKey && (
                <label className="setting-col">
                  <span>{t("aiNotesDomain").replace("{domain}", domain)}</span>
                  <textarea
                    rows={2}
                    value={notes.domain}
                    onChange={(e) => setNotes({ ...notes, domain: e.target.value })}
                  />
                </label>
              )}
              <label className="setting-col">
                <span>{t("aiNotesGlobal")}</span>
                <textarea
                  rows={2}
                  value={notes.global}
                  onChange={(e) => setNotes({ ...notes, global: e.target.value })}
                />
              </label>
            </>
          )}
        </div>
        <footer className="dialog-foot">
          <button className="btn" onClick={() => void load(true)} disabled={loading || saving}>
            {t("aiStyleRelearn")}
          </button>
          <span className="spacer" />
          <button className="btn" onClick={onClose}>
            {t("cancel")}
          </button>
          <button className="btn primary" onClick={() => void save()} disabled={loading || saving}>
            {t("save")}
          </button>
        </footer>
      </div>
    </div>,
    document.body
  );
}
