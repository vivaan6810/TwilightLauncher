import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";

type Update = { version: string; previous_failure: boolean; pending: boolean; size: number; changelog: string };

export function UpdatePrompt() {
  const [update, setUpdate] = useState<Update | null>(null);
  const [restore, setRestore] = useState(false);
  const [canRestore, setCanRestore] = useState(false);
  const [keychainAccounts, setKeychainAccounts] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function check() {
      try {
        const result = await invoke<Update | null>("check_update");
        if (!active || !result) return;
        if (result.pending) {
          timer = setTimeout(check, 3000);
          return;
        }
        setUpdate(result);
        if (result.previous_failure) setError("The previous update failed. Close other Twilight windows, then retry.");
      } catch { /* Offline launches can continue normally. */ }
    }
    if (isTauriDesktop()) {
      void check();
      void invoke<boolean>("can_restore_appimage").then(value => {
        if (active) setCanRestore(value);
      }).catch(() => {});
    }
    return () => { active = false; clearTimeout(timer); };
  }, []);
  function close() {
    setUpdate(null);
    setRestore(false);
    setDone(false);
    setError("");
  }
  useEffect(() => {
    window.dispatchEvent(new CustomEvent("twilight:restore-availability", { detail: canRestore }));
  }, [canRestore]);
  useEffect(() => {
    const openRestore = async () => {
      let available = false;
      try {
        available = await invoke<boolean>("can_restore_appimage");
      } catch { /* The backup may not be available on this platform. */ }
      setCanRestore(available);
      if (!available) {
        setRestore(true);
        setError("The previous version backup is no longer available. Its Settings option will be removed.");
        return;
      }
      setError("");
      setDone(false);
      setRestore(true);
      void LauncherBridge.getState()
        .then(state => setKeychainAccounts(state.accounts.some(account => account.secrets_in_keychain)))
        .catch(() => setKeychainAccounts(false));
    };
    window.addEventListener("twilight:restore-previous-version", openRestore);
    return () => window.removeEventListener("twilight:restore-previous-version", openRestore);
  }, []);

  if (!update && !restore) return null;

  async function apply() {
    setBusy(true);
    setError("");
    try {
      if (restore) {
        await invoke("restore_appimage");
        setCanRestore(false);
      } else if (update) {
        await invoke("install_update", { version: update.version });
        setCanRestore(await invoke<boolean>("can_restore_appimage").catch(() => false));
      }
      setDone(true);
    } catch (cause) { setError(String(cause)); }
    finally { setBusy(false); }
  }
  return <dialog open aria-labelledby="update-title" ref={el => {
    if (el && !el.matches(":modal")) { el.close(); el.showModal(); }
  }} onCancel={event => { event.preventDefault(); if (!busy) close(); }}
    className="fixed inset-0 m-auto w-[min(90vw,28rem)] rounded-2xl bg-surface p-6 text-fg shadow-2xl backdrop:bg-black/75">
    <h1 id="update-title" className="launcher-heading text-2xl">{restore ? "Restore previous version" : "Launcher update available"}</h1>
    <p role="status" className="my-4 whitespace-pre-wrap text-sm text-muted">{error || (busy ? restore
      ? "Restoring the previous AppImage…" : "Downloading and verifying the update…"
      : done ? restore ? "Previous version restored. Reopen Twilight." : "Update verified. Finish any installer, then reopen Twilight."
      : restore ? `Replace this AppImage with the previous copy?${keychainAccounts
        ? "\n\nJava-only Microsoft accounts now keep their sign-in in the system keychain, which the previous version cannot read. Sign in to those accounts again after restoring."
        : ""}` : update && `Twilight Launcher ${update.version} · ${(update.size / 1_000_000).toFixed(1)} MB`)}</p>
    {!restore && update?.changelog && <details className="mb-4 text-sm">
      <summary className="cursor-pointer">Changelog</summary>
      <div className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words text-muted">{update.changelog}</div>
    </details>}
    <div className="flex flex-wrap gap-2">
      <button disabled={busy || done || (restore && !canRestore)} className="rounded-xl bg-accent px-4 py-2 text-accent-fg disabled:opacity-50" onClick={() => void apply()}>{restore ? canRestore ? "Restore" : "Unavailable" : "Continue"}</button>
      <button disabled={busy} className="rounded-xl bg-elevated px-4 py-2" onClick={close}>{done ? "Close" : "Skip"}</button>
    </div>
  </dialog>;
}
