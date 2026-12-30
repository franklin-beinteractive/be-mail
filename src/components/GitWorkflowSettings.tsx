// Settings > AI: access for GitWorkflow, which shows the inbox and makes jobs
// of it. On/off and which accounts; the work itself happens in the Rust core
// (src-tauri/src/mcp/gitworkflow.rs).
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import type { McpInfo, StoredAccount } from "../lib/types";

/** `accounts`: the Office 365 accounts; IMAP is not covered. */
export default function GitWorkflowSettings({ accounts }: { accounts: StoredAccount[] }) {
  const { t, notify } = useApp();
  const [grant, setGrant] = useState<McpInfo["gitworkflow"] | null>(null);

  useEffect(() => {
    api
      .mcpInfo()
      .then((info) => setGrant(info.supported ? info.gitworkflow : null))
      .catch((e) => notify(String(e), "error"));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!grant) return null;

  async function save(next: McpInfo["gitworkflow"]) {
    const before = grant;
    setGrant(next);
    try {
      await api.gitworkflowSaveSettings(next.enabled, next.accounts);
    } catch (e) {
      setGrant(before);
      notify(String(e), "error");
    }
  }

  function toggle(on: boolean) {
    if (!grant) return;
    // Switching on with nothing ticked would give access to nothing.
    const none = !accounts.some((a) => grant.accounts.includes(a.id));
    void save({ enabled: on, accounts: on && none ? accounts.map((a) => a.id) : grant.accounts });
  }

  function toggleAccount(id: string, on: boolean) {
    if (!grant) return;
    const others = grant.accounts.filter((a) => a !== id);
    void save({ ...grant, accounts: on ? [...others, id] : others });
  }

  return (
    <section className="settings-block">
      <h2>{t("gwSection")}</h2>
      <p className="muted small">{t("gwIntro")}</p>
      <label className="setting-row">
        <span>{t("mcpEnable")}</span>
        <input type="checkbox" checked={grant.enabled} onChange={(e) => toggle(e.target.checked)} />
      </label>
      <p className="muted small">{t("gwEnableHint")}</p>
      {grant.enabled && (
        <div className="setting-col">
          <span className="muted small">{t("aiAccounts")}</span>
          {accounts.map((a) => (
            <label key={a.id} className="setting-row">
              <span>{a.mail || a.displayName || a.id}</span>
              <input
                type="checkbox"
                checked={grant.accounts.includes(a.id)}
                onChange={(e) => toggleAccount(a.id, e.target.checked)}
              />
            </label>
          ))}
        </div>
      )}
    </section>
  );
}
