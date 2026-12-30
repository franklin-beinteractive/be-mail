// "Other conversations with <contact>": one quiet line above the open message.
// Nothing is searched until you click it; the result opens as a menu over the
// message, so it never pushes the mail itself down.

import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { useApp } from "../lib/ctx";
import { longDateTime, senderName, shortDate, stripPrefix } from "../lib/format";
import type { CompanyMail, Message } from "../lib/types";
import { ChevronDown, SearchIcon } from "./Icons";

/** Results are kept for two minutes per account + address, so going through
 *  the list one by one does not search the mailbox every time. */
const CACHE_MS = 120_000;
const cache = new Map<string, { at: number; data: CompanyMail | null }>();

/** The other party of a message: the sender, or - for a message you sent
 *  yourself - the first recipient who is not you. */
function counterpartOf(m: Message, own: string): { name: string; address: string } | null {
  const people = [m.from, ...(m.toRecipients ?? []), ...(m.ccRecipients ?? [])];
  for (const p of people) {
    const address = (p?.emailAddress?.address ?? "").toLowerCase();
    if (address && address !== own) return { name: senderName(p?.emailAddress), address };
  }
  return null;
}

/** Give it `key={message.id}`: another message starts with a closed menu. */
export default function ContactMail({
  message,
  accountId,
  ownAddress,
  onOpen,
}: {
  message: Message;
  accountId: string;
  ownAddress: string;
  onOpen: (m: Message) => void;
}) {
  const { t, tip, settings } = useApp();
  const contact = counterpartOf(message, ownAddress.toLowerCase());
  const address = contact?.address ?? "";
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<CompanyMail | null | undefined>(undefined);
  const [error, setError] = useState("");
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open || !address) return;
    const key = `${accountId}|${address}`;
    const hit = cache.get(key);
    if (hit && Date.now() - hit.at < CACHE_MS) {
      setData(hit.data);
      return;
    }
    let alive = true;
    setData(undefined);
    setError("");
    api
      .companyMail(address)
      .then((d) => {
        cache.set(key, { at: Date.now(), data: d });
        if (alive) setData(d);
      })
      .catch((e) => {
        if (alive) setError(String(e));
      });
    return () => {
      alive = false;
    };
  }, [open, accountId, address]);

  // Close on a click outside the menu or on Escape.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  /** The latest message of every other conversation, newest first. */
  const others = useMemo(() => {
    const seen = new Set([message.conversationId || message.id]);
    return (data?.messages ?? []).filter((m) => {
      const key = m.conversationId || m.id;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  }, [data, message]);

  if (!contact) return null;
  return (
    <div className="contact-mail" ref={ref}>
      <button
        className="contact-mail-bar"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        title={tip("tipContactMail")}
      >
        <SearchIcon size={14} />
        <span className="contact-mail-label">
          {t("contactMail")} {contact.name}
        </span>
        <ChevronDown size={14} />
      </button>
      {open && (
        <div className="contact-mail-menu">
          {error || data === undefined || others.length === 0 ? (
            <p className="contact-mail-note" role="status">
              {error || t(data === undefined ? "contactMailSearching" : "contactMailNone")}
            </p>
          ) : (
            <>
              <p className="contact-mail-note">
                {t("contactMailAll")} {data?.key}
              </p>
              <ul>
                {others.map((m) => (
                  <li key={m.id}>
                    <button
                      onClick={() => {
                        setOpen(false);
                        onOpen(m);
                      }}
                    >
                      <span className="contact-mail-subject">
                        {stripPrefix(m.subject ?? "") || t("noSubject")}
                      </span>
                      <span className="contact-mail-from">{senderName(m.from?.emailAddress)}</span>
                      <span
                        className="tc-date"
                        title={longDateTime(m.receivedDateTime, settings.lang)}
                      >
                        {shortDate(m.receivedDateTime, settings.lang)}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}
    </div>
  );
}
