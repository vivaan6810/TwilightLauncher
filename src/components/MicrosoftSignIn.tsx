import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";
import { randomId } from "../lib/randomId";
import type { LauncherStateSnapshot } from "../types/launcher";

export function MicrosoftSignIn({ onAccount, label = "Microsoft" }: {
  onAccount: (state: LauncherStateSnapshot) => void;
  label?: string;
}) {
  const attempt = useRef<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  function cancel() {
    const id = attempt.current;
    attempt.current = null;
    if (id) void invoke("cancel_microsoft", { attempt: id }).catch(() => {});
  }
  useEffect(() => cancel, []);

  async function start() {
    if (!isTauriDesktop()) {
      setError("Open the desktop launcher to sign in with Microsoft.");
      return;
    }
    if (attempt.current) return;
    const id = randomId();
    attempt.current = id;
    setError("");
    setBusy(true);
    try {
      const state = await invoke<LauncherStateSnapshot>("sign_in_microsoft", { attempt: id });
      if (attempt.current === id) onAccount(state);
    } catch (err) {
      if (attempt.current === id) setError(String(err));
    } finally {
      if (attempt.current === id) {
        attempt.current = null;
        setBusy(false);
      }
    }
  }

  return <div className="flex flex-col items-center gap-2">
    {busy ? <>
      <div role="status" className="space-y-2 text-center text-sm">
        Complete Minecraft sign-in in your browser.
      </div>
      <button type="button" className="rounded-xl px-4 py-2 text-xs text-muted" onClick={() => {
        cancel(); setBusy(false);
      }}>Cancel</button>
    </> : <button type="button" onClick={() => void start()} className="rounded-xl bg-accent px-6 py-3 text-sm font-semibold text-accent-fg">{label}</button>}
    {error && <p role="alert" className="max-w-xs text-sm text-muted">{error}</p>}
  </div>;
}
