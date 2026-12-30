// Settings > AI: access for AI apps (MCP). On/off, which accounts, and what to
// paste into Claude Code or another MCP client. The work itself happens in
// the Rust core (src-tauri/src/mcp).
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import type { McpInfo, StoredAccount } from "../lib/types";

/** `accounts`: the Office 365 accounts; the tools do not cover IMAP. */
export default function McpSettings({ accounts }: { accounts: StoredAccount[] }) {
  const { t, notify } = useApp();
  const [info, setInfo] = useState<McpInfo | null>(null);

  useEffect(() => {
    api.mcpInfo().then(setInfo).catch((e) => notify(String(e), "error"));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!info?.supported) return null;

  async function patch(p: Partial<Pick<McpInfo, "enabled" | "accounts">>) {
    if (!info) return;
    const next = { ...info, ...p };
    setInfo(next);
    try {
      await api.mcpSaveSettings(next.enabled, next.accounts);
    } catch (e) {
      setInfo(info);
      notify(String(e), "error");
    }
  }

  function toggle(on: boolean) {
    // Switching on with nothing ticked would give access to nothing.
    const none = !accounts.some((a) => info?.accounts.includes(a.id));
    void patch({ enabled: on, ...(on && none ? { accounts: accounts.map((a) => a.id) } : {}) });
  }

  function toggleAccount(id: string, on: boolean) {
    if (!info) return;
    const others = info.accounts.filter((a) => a !== id);
    void patch({ accounts: on ? [...others, id] : others });
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      notify(t("mcpCopied"), "info");
    } catch (e) {
      notify(String(e), "error");
    }
  }

  const command = `claude mcp add --scope user be-mail -- "${info.exePath}" mcp`;
  const json = JSON.stringify(
    { mcpServers: { "be-mail": { command: info.exePath, args: ["mcp"] } } },
    null,
    2
  );

  return (
    <section className="settings-block">
      <h2>{t("mcpSection")}</h2>
      <p className="muted small">{t("mcpIntro")}</p>
      <label className="setting-row">
        <span>{t("mcpEnable")}</span>
        <input
          type="checkbox"
          checked={info.enabled}
          onChange={(e) => toggle(e.target.checked)}
        />
      </label>
      <p className="muted small">{t("mcpEnableHint")}</p>
      {info.enabled && (
        <>
          <div className="setting-col">
            <span className="muted small">{t("aiAccounts")}</span>
            {accounts.map((a) => (
              <label key={a.id} className="setting-row">
                <span>{a.mail || a.displayName || a.id}</span>
                <input
                  type="checkbox"
                  checked={info.accounts.includes(a.id)}
                  onChange={(e) => toggleAccount(a.id, e.target.checked)}
                />
              </label>
            ))}
          </div>
          <div className="setting-col">
            <span>{t("mcpClaudeCode")}</span>
            <span className="muted small">{t("mcpClaudeCodeHint")}</span>
            <pre className="mcp-snippet">{command}</pre>
            <button className="btn small-btn" onClick={() => void copy(command)}>
              {t("mcpCopy")}
            </button>
          </div>
          <div className="setting-col">
            <span>{t("mcpOther")}</span>
            <span className="muted small">{t("mcpOtherHint")}</span>
            <pre className="mcp-snippet">{json}</pre>
            <button className="btn small-btn" onClick={() => void copy(json)}>
              {t("mcpCopy")}
            </button>
          </div>
        </>
      )}
    </section>
  );
}
