import { CloudControls, cloudPreview } from "./CloudControls";
import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, User } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";
import { getDefaultSteveSkinDataUrl } from "../lib/defaultSteve";
import { notify } from "../lib/notifications";
import type { Account, LauncherStateSnapshot } from "../types/launcher";
import { SkinHead } from "./SkinHead";
import { TwilightSignIn } from "./TwilightSignIn";

export function AccountPicker({ state, onChange }: {
  state: LauncherStateSnapshot;
  onChange: (state: LauncherStateSnapshot) => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const session = useRef(0);
  const trigger = useRef<HTMLButtonElement>(null);
  const active = state.accounts.find(a => a.active);
  const [portraits, setPortraits] = useState<Record<string, string>>({});
  const activeId = active?.id;
  const needsPortrait = active?.account_type === "microsoft" && !active.skin_sha256;
  useEffect(() => {
    if (!activeId || !needsPortrait || !isTauriDesktop()) return;
    let current = true;
    void invoke<LauncherStateSnapshot>("refresh_wardrobe", { accountId: activeId }).then(updated => {
      const account = updated.accounts.find(a => a.id === activeId);
      const skin = updated.wardrobe.find(w => w.kind === "skin" && w.sha256 === account?.skin_sha256);
      if (current && skin) setPortraits(previous => ({...previous, [activeId]:skin.preview_data_url}));
    }).catch(() => { /* An unavailable skin does not prevent switching accounts. */ });
    return () => { current = false; };
  }, [activeId, needsPortrait]);
  useEffect(() => {
    if (!open) return;
    const dismiss = (e: PointerEvent) => { if (!root.current?.contains(e.target as Node)) setOpen(false); };
    const escape = (e: KeyboardEvent) => { if (e.key === "Escape" && !root.current?.querySelector("dialog[open]")) { setOpen(false); trigger.current?.focus(); } };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("keydown", escape);
    return () => { document.removeEventListener("pointerdown", dismiss); document.removeEventListener("keydown", escape); };
  }, [open]);

  function avatar(account?: Account) {
    const skin = state.wardrobe.find(w => w.kind === "skin" && w.sha256 === account?.skin_sha256)?.preview_data_url
      ?? (account && portraits[account.id])
      ?? (account?.account_type === "offline" ? getDefaultSteveSkinDataUrl() : undefined);
    return skin ? <span className="grid size-7 shrink-0 place-content-center overflow-hidden [&>div]:scale-75"><SkinHead skinUrl={skin}/></span> : <User size={20}/>;
  }
  // A delayed switch can finish after the user has dismissed the picker.
  function pickerOpen(started: number) {
    return session.current === started && trigger.current?.getAttribute("aria-expanded") === "true";
  }
  function finish(next: LauncherStateSnapshot, started = session.current) {
    onChange(next);
    if (!pickerOpen(started)) return;
    setOpen(false);
    if (document.activeElement === document.body || root.current?.contains(document.activeElement)) {
      trigger.current?.focus();
    }
  }
  async function select(id: string) {
    const started = session.current;
    setBusy(true); setError("");
    try { finish(await LauncherBridge.setActiveAccount(id), started); }
    catch (e) {
      if (pickerOpen(started)) setError(String(e));
      else notify("Could not switch account. " + String(e));
    } finally { setBusy(false); }
  }
  return <div className="relative" ref={root} onMouseDown={e => e.stopPropagation()}>
    <button ref={trigger} type="button" aria-expanded={open} aria-label="Choose Minecraft account"
      onClick={() => {
        if (!open) session.current++;
        setError("");
        setOpen(!open);
      }}
      className="flex items-center gap-2 rounded-xl border border-border bg-surface px-2 py-1 text-left">
      {avatar(active)}<span className="min-w-0"><strong className="block max-w-36 truncate text-xs">{active?.username ?? "Add account"}</strong>
      <small className="block text-[10px] leading-3 text-muted">{active?.account_type === "offline" ? "Offline account" : "Minecraft account"}</small></span><ChevronDown size={14}/>
    </button>
    <section aria-hidden={!open} aria-label="Minecraft accounts" className={`${open ? "grid" : "hidden"} absolute right-0 top-full z-50 mt-1 max-h-[65vh] w-64 gap-1 overflow-auto rounded-xl border border-border bg-surface p-2 shadow-xl`}>
      {state.accounts.map(a => <button key={a.id} type="button" disabled={busy} aria-pressed={a.active}
        className="flex items-center gap-2 rounded-lg p-2 text-left text-sm hover:bg-elevated" onClick={() => void select(a.id)}>
        {avatar(a)}<span className="flex-1 truncate">{a.username}</span>{a.active && <Check size={14}/>}
      </button>)}
      {(cloudPreview || state.settings.cloud_api_base_url) && active && <CloudControls key={active.id} account={active} pickerOpen={open}/>}
      <TwilightSignIn label="Add Minecraft account" onAccount={finish}/>
      {error && <p role="alert" className="text-xs">{error}</p>}
    </section>
  </div>;
}
