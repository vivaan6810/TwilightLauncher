import { Cloud, ShieldCheck } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { invokeCommand } from "../lib/bridge";
import type { Account, LauncherStateSnapshot, WardrobeItem, WardrobeAssetKind } from "../types/launcher";

declare const __CLOUD_PREVIEW__: boolean;
export const cloudPreview = typeof __CLOUD_PREVIEW__ !== "undefined" && __CLOUD_PREVIEW__;

type Slots = Partial<Record<WardrobeAssetKind, { name: string; revision: string; is_public_equipped?: boolean }>>;
type Link = { username: string; slots: Slots };
type Props = { account: Account; pickerOpen?: boolean; compact?: boolean; wardrobe?: {
  kind: WardrobeAssetKind; items: WardrobeItem[]; onChange: (next: LauncherStateSnapshot) => void;
} };

// The native bridge owns session credentials. Only display data crosses this boundary.
export function CloudControls({ account, pickerOpen, compact, wardrobe }: Props) {
  const [link, setLink] = useState<Link | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [selected, setSelected] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const operation = useRef(0);
  const refreshSeq = useRef(0);
  const request = useRef<string>();
  const id = account.id;
  const kind = wardrobe?.kind;
  const equippedField = kind === "skin" ? "skin_sha256" : "custom_cape_sha256";
  const slot = kind ? link?.slots[kind] : undefined;
  const items = wardrobe?.items.filter(item => item.kind === kind && !item.cape_url) ?? [];
  const item = items.find(entry => entry.sha256 === selected);

  const cancel = useCallback(() => {
    operation.current++;
    if (request.current) {
      void invokeCommand("cancel_account_link", {accountId: id, requestId: request.current}).catch(() => {});
      request.current = undefined;
    }
  }, [id]);
  useEffect(() => cancel, [cancel]);

  // Closing the dialog (Esc) is not cancelling the link: the approval may
  // already be granted on the website, and the native side finishes the
  // exchange on its own. Only the Cancel button aborts the attempt.
  const detach = useCallback(() => {
    operation.current++;
    request.current = undefined;
  }, []);

  useEffect(() => {
    if ((!pickerOpen && !compact) || !account.active || account.account_type !== "offline" || account.external_yggdrasil_url) return;
    const current = operation.current;
    const seq = ++refreshSeq.current;
    let live = true;
    void invokeCommand<Link | null>("linked_account", {accountId: id}).then(next => {
      if (live && current === operation.current && seq === refreshSeq.current) setLink(next);
    }).catch(() => { /* Opening the dialog retries and displays any failure. */ });
    return () => { live = false; };
  }, [id, pickerOpen, compact, account.active, account.account_type, account.external_yggdrasil_url]);

  // Coming back from the browser — where the approval happens — should
  // refresh the label even when the exchange finished outside this instance
  // (a dialog closed mid-approval, or another surface completing the link).
  useEffect(() => {
    if (!account.active || account.account_type !== "offline" || account.external_yggdrasil_url) return;
    const refresh = () => {
      const seq = ++refreshSeq.current;
      void invokeCommand<Link | null>("linked_account", {accountId: id}).then(next => {
        if (seq === refreshSeq.current) setLink(next);
      }).catch(() => {});
    };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [id, account.active, account.account_type, account.external_yggdrasil_url]);

  useEffect(() => {
    const onChange = (event: Event) => {
      const accountId = (event as CustomEvent<{ accountId?: string }>).detail?.accountId;
      if (accountId !== id) return;
      const seq = ++refreshSeq.current;
      void invokeCommand<Link | null>("linked_account", {accountId: id}).then(next => {
        if (seq === refreshSeq.current) setLink(next);
      }).catch(() => {});
    };
    window.addEventListener("twilight:cloud-link-changed", onChange);
    return () => window.removeEventListener("twilight:cloud-link-changed", onChange);
  }, [id]);

  async function run(task: () => Promise<() => void>) {
    const current = ++operation.current;
    setPending(true);
    setError("");
    setMessage("");
    try {
      const apply = await task();
      if (operation.current === current) apply();
    } catch (err) {
      if (operation.current === current) setError(String(err));
    } finally {
      if (operation.current === current) {
        request.current = undefined;
        setPending(false);
      }
    }
  }

  function show() {
    setSelected(items.find(entry => entry.sha256 === account[equippedField])?.sha256 ?? items[0]?.sha256 ?? "");
    if (kind) setLink(null);
    dialog.current?.showModal();
    void run(async () => {
      const next = await invokeCommand<Link | null>("linked_account", {accountId: id});
      return () => setLink(next);
    });
  }

  function authorize() {
    const requestId = crypto.randomUUID();
    request.current = requestId;
    void run(async () => {
      const next = await invokeCommand<Link>("link_account", {accountId: id, requestId});
      if (next.username.toLowerCase() !== account.username.toLowerCase()) throw Error("The approved account does not match.");
      // Broadcast even if this dialog was dismissed meanwhile (Esc): the
      // native exchange still completed, and other surfaces cache their own
      // copy of the link state and must not keep showing Secure.
      window.dispatchEvent(new CustomEvent("twilight:cloud-link-changed", { detail: { accountId: id } }));
      return () => setLink(next);
    });
  }

  if (!account.active || account.account_type !== "offline" || account.external_yggdrasil_url) return null;
  const button = "rounded-lg border border-border px-3 py-2 text-xs hover:bg-elevated disabled:opacity-50";
  const primary = "rounded-lg bg-accent px-3 py-2 text-xs font-semibold text-accent-fg disabled:opacity-50";
  return <>
    {kind ? <button type="button" className="rounded-lg border border-border p-1.5 hover:bg-elevated"
      aria-label={`Cloud ${kind}`} title="Save to cloud" onClick={show}><Cloud size={16}/></button> :
      <button type="button" onClick={show}
        className={compact ? "inline-flex items-center gap-1.5 rounded-lg bg-accent px-2.5 py-1 text-[11px] font-semibold text-accent-fg hover:opacity-90" : "flex items-center gap-2 rounded-lg p-2 text-sm hover:bg-elevated"}>
        <ShieldCheck size={compact ? 13 : 16}/>{link ? (compact ? "Manage" : "Manage account") : (compact ? "Secure" : "Secure your account")}
      </button>}
    <dialog ref={dialog} aria-label="Cloud account" onCancel={detach}
      className="m-auto w-[min(400px,92%)] rounded-xl border border-border bg-surface p-5 text-fg backdrop:bg-black/60">
      <div className="grid gap-4">
        <div>
          <h2 className="launcher-heading text-xl">{account.username}</h2>
          <p className="text-xs text-muted">{cloudPreview
            ? "Local simulation · No online account or files will change."
            : "Local copies always stay on this device until you save them to the cloud."}</p>
        </div>
        {!link ? <>
          <p className="text-sm">{cloudPreview
            ? "Approve this launcher in the preview tab to link your offline account. You can still play offline without linking."
            : "Approve this launcher in the secure window that opens inside Twilight to link your offline account. You can still play offline without linking."}</p>
          <button className={primary} disabled={pending} onClick={authorize}>{cloudPreview ? "Continue in browser" : "Open secure window"}</button>
        </> : kind && wardrobe ? <>
          <p className="text-sm">{slot ? `Cloud ${kind} · ${slot.name}` : `No ${kind} saved yet.`}</p>
          {slot && <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" checked={slot.is_public_equipped ?? false} disabled={pending}
              aria-label={`Show equipped ${kind} to other launcher players`}
              onChange={e => {
                const shown = e.target.checked;
                void run(async () => {
                  const next = await invokeCommand<Link>("set_cloud_public", {
                    accountId: id, kind, expectedRevision: slot.revision, isPublicEquipped: shown
                  });
                  return () => {
                    setLink(next);
                    setMessage(shown ? "Other launcher players can see this equipped item." : "This item is private again.");
                  };
                });
              }} />
            Show equipped to other launcher players
          </label>}
          {items.length ? <>
            <label className="grid gap-2 text-sm">Local {kind}
              <select aria-label={`Local ${kind}`} value={selected} disabled={pending} className="rounded-lg border border-border bg-bg p-2"
                onChange={e => {setSelected(e.target.value); setMessage("");}}>
                {items.map(entry => <option key={entry.sha256} value={entry.sha256}>{entry.name}</option>)}
              </select>
            </label>
            {slot && <p className="text-xs text-muted">Replacing your cloud {kind} keeps all local copies.</p>}
            <button className={primary} disabled={pending || !item} onClick={() => void run(async () => {
              const next = await invokeCommand<Link>("save_cloud_item", {
                accountId: id, kind, sha256: selected, expectedRevision: slot?.revision ?? null
              });
              return () => { setLink(next); setMessage("Saved to cloud."); };
            })}>{slot ? `Replace cloud ${kind}` : "Save to cloud"}</button>
          </> : <p className="text-sm">Add a local {kind} to save it here.</p>}
          {slot && <button className={button} disabled={pending} onClick={() => void run(async () => {
            const next = await invokeCommand<LauncherStateSnapshot>("restore_cloud_item", {
              accountId: id, kind, expectedRevision: slot.revision
            });
            const restored = next.accounts.find(a => a.active && a.id === id)?.[equippedField];
            if (!restored) throw Error("Could not confirm the restored item. Reopen the wardrobe.");
            return () => {
              setSelected(restored);
              wardrobe.onChange(next);
              setMessage("Added to your wardrobe and equipped.");
            };
          })}>Restore and equip</button>}
        </> : <>
          <p className="text-sm">{cloudPreview
            ? "Linked for this preview. Open Wardrobe to save one skin and one cape."
            : `Linked as ${link.username}. Open Wardrobe to save one skin and one cape.`}</p>
          <button className={button} disabled={pending} onClick={() => void run(async () => {
            await invokeCommand("unlink_account", {accountId: id});
            // Broadcast even if the dialog was dismissed meanwhile.
            window.dispatchEvent(new CustomEvent("twilight:cloud-link-changed", { detail: { accountId: id } }));
            return () => setLink(null);
          })}>Unlink this device</button>
        </>}
        {error && <p role="alert" className="text-sm text-red-400">{error}</p>}
        <p role="status" className="empty:hidden text-xs text-muted">{pending ? request.current ? (cloudPreview ? "Waiting for browser approval…" : "Waiting for approval in the secure window…") : "Working…" : message}</p>
        <button type="button" className={button} onClick={() => {
          // The native close event can arrive after a new request has started.
          cancel();
          dialog.current?.close();
        }}>{pending ? "Cancel" : "Close"}</button>
      </div>
    </dialog>
  </>;
}
