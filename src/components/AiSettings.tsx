// Settings > AI: the background assistant (on/off per account, what it
// does, model, budget, exclusion list), what it learned from sent mail, the
// Claude API key and the styles of the "AI reply" menu.
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import type { AiSkill } from "../lib/settings";
import type { AiOverview, AiSettings as Settings, StoredAccount } from "../lib/types";
import { PlusIcon, TrashIcon } from "./Icons";
import GitWorkflowSettings from "./GitWorkflowSettings";
import McpSettings from "./McpSettings";

const MODEL_OPUS = "claude-opus-5-5";
const MODEL_SONNET = "claude-sonnet-5-5";

export default function AiSettings() {
  const { t, tip, settings, setSettings, notify, confirm } = useApp();
  const [ai, setAi] = useState<Settings | null>(null);
  const [overview, setOverview] = useState<AiOverview | null>(null);
  // Office 365 accounts only: the assistant does not cover IMAP yet.
  const [accounts, setAccounts] = useState<StoredAccount[]>([]);
  const [hasImap, setHasImap] = useState(false);
  const [excludeText, setExcludeText] = useState("");
  const [keySet, setKeySet] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [syncing, setSyncing] = useState(false);

  function refreshOverview() {
    api.aiOverview().then(setOverview).catch(() => {});
  }

  useEffect(() => {
    api
      .aiGetSettings()
      .then((s) => {
        setAi(s);
        setExcludeText(s.exclude.join("\n"));
      })
      .catch((e) => notify(String(e), "error"));
    api
      .listAccounts()
      .then((i) => {
        setAccounts(i.accounts.filter((a) => a.kind !== "imap"));
        setHasImap(i.accounts.some((a) => a.kind === "imap"));
      })
      .catch(() => {});
    api.claudeKeyStatus().then(setKeySet).catch(() => {});
    refreshOverview();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function patch(p: Partial<Settings>) {
    if (!ai) return;
    const next = { ...ai, ...p, lang: settings.lang };
    setAi(next);
    try {
      await api.aiSaveSettings(next);
      refreshOverview();
    } catch (e) {
      notify(String(e), "error");
    }
  }

  function toggleAccount(id: string, on: boolean) {
    if (!ai) return;
    const list = on ? [...new Set([...ai.accounts, id])] : ai.accounts.filter((a) => a !== id);
    void patch({ accounts: list });
  }

  function saveExclude() {
    const list = excludeText
      .split(/[\n,;]+/)
      .map((s) => s.trim().toLowerCase())
      .filter(Boolean);
    void patch({ exclude: [...new Set(list)] });
  }

  async function saveKey() {
    try {
      await api.setClaudeKey(keyInput.trim());
      setKeySet(keyInput.trim() !== "");
      setKeyInput("");
      notify(t("saved"), "info");
    } catch (e) {
      notify(String(e), "error");
    }
  }

  async function syncNow() {
    setSyncing(true);
    try {
      const n = await api.aiSyncSent();
      notify(t("aiSynced").replace("{n}", String(n)), "info");
      refreshOverview();
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setSyncing(false);
    }
  }

  async function clearData() {
    if (!(await confirm(t("aiClearConfirm")))) return;
    try {
      await api.aiClearData();
      notify(t("aiCleared"), "info");
      refreshOverview();
    } catch (e) {
      notify(String(e), "error");
    }
  }

  function patchSkill(id: string, p: Partial<AiSkill>) {
    setSettings({
      aiSkills: settings.aiSkills.map((s) => (s.id === id ? { ...s, ...p } : s)),
    });
  }

  const usage = overview?.usage;
  const money = (n: number) =>
    n.toLocaleString(settings.lang === "en" ? "en-GB" : "nl-NL", {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    });

  return (
    <>
      <section className="settings-block">
        <h2>{t("aiAssistantSection")}</h2>
        <p className="muted small">{t("aiAssistantIntro")}</p>
        {hasImap && <p className="muted small">{t("aiO365Only")}</p>}
        {!keySet && <p className="ai-warning">{t("aiNoKey")}</p>}
        {ai && (
          <>
            <label className="setting-row">
              <span>{t("aiEnable")}</span>
              <input
                type="checkbox"
                checked={ai.enabled}
                onChange={(e) => void patch({ enabled: e.target.checked })}
              />
            </label>
            <p className="muted small">{t("aiEnableHint")}</p>
            {ai.enabled && (
              <>
                <div className="setting-col">
                  <span className="muted small">{t("aiAccounts")}</span>
                  {accounts.map((a) => (
                    <label key={a.id} className="setting-row">
                      <span>{a.mail || a.displayName || a.id}</span>
                      <input
                        type="checkbox"
                        checked={ai.accounts.includes(a.id)}
                        onChange={(e) => toggleAccount(a.id, e.target.checked)}
                      />
                    </label>
                  ))}
                </div>
                <label className="setting-row">
                  <span>{t("aiTriage")}</span>
                  <input
                    type="checkbox"
                    checked={ai.triage}
                    onChange={(e) => void patch({ triage: e.target.checked })}
                  />
                </label>
                <label className="setting-row">
                  <span>{t("aiAutoDrafts")}</span>
                  <input
                    type="checkbox"
                    checked={ai.autoDrafts}
                    disabled={!ai.triage}
                    onChange={(e) => void patch({ autoDrafts: e.target.checked })}
                  />
                </label>
                <p className="muted small">
                  {t("aiKnownHint").replace("{n}", String(ai.knownMinSent))}
                </p>
              </>
            )}
            <div className="setting-row">
              <span>{t("aiDraftModel")}</span>
              <select
                value={ai.draftModel === MODEL_SONNET ? MODEL_SONNET : MODEL_OPUS}
                onChange={(e) => void patch({ draftModel: e.target.value })}
              >
                <option value={MODEL_OPUS}>{t("aiModelOpus")}</option>
                <option value={MODEL_SONNET}>{t("aiModelSonnet")}</option>
              </select>
            </div>
            <div className="setting-row">
              <span>{t("aiLimit")}</span>
              <input
                type="number"
                min={0}
                step={1}
                style={{ width: 90 }}
                value={ai.monthlyLimitUsd}
                onChange={(e) =>
                  setAi({ ...ai, monthlyLimitUsd: Math.max(0, Number(e.target.value) || 0) })
                }
                onBlur={() => void patch({ monthlyLimitUsd: ai.monthlyLimitUsd })}
              />
            </div>
            {usage && (
              <p className="muted small">
                {t("aiUsage")
                  .replace("{cost}", money(usage.costUsd))
                  .replace("{calls}", String(usage.calls))
                  .replace("{drafts}", String(usage.drafts))
                  .replace("{analyses}", String(usage.analyses))}
              </p>
            )}
            {overview?.limitReached && <p className="ai-warning">{t("aiLimitReached")}</p>}
            <label className="setting-col">
              <span>{t("aiExclude")}</span>
              <textarea
                rows={3}
                value={excludeText}
                onChange={(e) => setExcludeText(e.target.value)}
                onBlur={saveExclude}
                placeholder="piet@bedrijf.nl&#10;bedrijf.nl"
              />
            </label>
            <p className="muted small">{t("aiExcludeHint")}</p>
          </>
        )}
      </section>

      <McpSettings accounts={accounts} />
      <GitWorkflowSettings accounts={accounts} />

      <section className="settings-block">
        <h2>{t("aiSentIndex")}</h2>
        <p className="muted small">{t("aiSentIndexHint")}</p>
        {accounts.map((a) => {
          const s = overview?.sent.find((x) => x.accountId === a.id);
          return (
            <div key={a.id} className="setting-row">
              <span>{a.mail || a.displayName || a.id}</span>
              <span className="muted small">
                {s && s.syncedAt > 0
                  ? t("aiSentCount").replace("{n}", String(s.count))
                  : t("aiSentNever")}
              </span>
            </div>
          );
        })}
        <div className="setting-row">
          <button className="btn" onClick={() => void syncNow()} disabled={syncing || !keySet}>
            {t("aiSyncNow")}
          </button>
          <button className="btn danger" onClick={() => void clearData()}>
            {t("aiClear")}
          </button>
        </div>
      </section>

      <section className="settings-block">
        <h2>{t("aiKeySection")}</h2>
        <p className="muted small">{t("aiKeyHint")}</p>
        <div className="setting-row">
          <span>{t("aiKeyLabel")}</span>
          <input
            type="password"
            style={{ flex: 1 }}
            value={keyInput}
            onChange={(e) => setKeyInput(e.target.value)}
            placeholder="sk-ant-…"
            autoComplete="off"
          />
          <button className="btn" onClick={() => void saveKey()}>
            {t("save")}
          </button>
        </div>
        <p className="muted small">{keySet ? t("aiKeySet") : t("aiKeyMissing")}</p>
      </section>

      <section className="settings-block">
        <h2>{t("aiSkillsSection")}</h2>
        <p className="muted small">{t("aiSkillsHint")}</p>
        {settings.aiSkills.map((s) => (
          <div key={s.id} className="sig-item">
            <div className="sig-head">
              <label className="sig-name">
                <span className="muted small">{t("aiSkillName")}</span>
                <input value={s.name} onChange={(e) => patchSkill(s.id, { name: e.target.value })} />
              </label>
              <button
                className="icon-btn"
                onClick={() =>
                  setSettings({ aiSkills: settings.aiSkills.filter((x) => x.id !== s.id) })
                }
                aria-label={t("delete")}
                title={tip("delete")}
              >
                <TrashIcon size={18} />
              </button>
            </div>
            <label className="setting-col">
              <span className="muted small">{t("aiSkillPrompt")}</span>
              <textarea
                rows={3}
                value={s.prompt}
                onChange={(e) => patchSkill(s.id, { prompt: e.target.value })}
              />
            </label>
          </div>
        ))}
        <button
          className="btn"
          onClick={() =>
            setSettings({
              aiSkills: [...settings.aiSkills, { id: crypto.randomUUID(), name: "", prompt: "" }],
            })
          }
        >
          <PlusIcon size={18} /> {t("addAiSkill")}
        </button>
      </section>
    </>
  );
}
