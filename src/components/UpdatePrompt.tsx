import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";

export function UpdatePrompt() {
  const [version, setVersion] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function check() {
      try {
        const update = await invoke<{version: string; previous_failure: boolean; pending: boolean} | null>("check_update");
        if (!active || !update) return;
        if (update.pending) {
          timer = setTimeout(check, 3000);
          return;
        }
        setVersion(update.version);
        if (update.previous_failure) setError("The previous update failed. Close other Twilight windows, then press Continue to retry.");
      } catch { /* Offline launches can continue normally. */ }
    }
    if (isTauriDesktop()) void check();
    return () => { active = false; clearTimeout(timer); };
  }, []);
  if (!version) return null;
  return <dialog open aria-modal="true" aria-labelledby="update-title" ref={el=>{ if (el && !el.matches(":modal")) { el.close(); el.showModal(); } }} onCancel={e=>{e.preventDefault(); if (!busy) setVersion(null);}}
    className="fixed inset-0 m-auto w-[min(90vw,24rem)] rounded-2xl bg-surface p-6 text-fg shadow-2xl backdrop:bg-black/75">
    <h1 id="update-title" className="launcher-heading text-2xl">Launcher needs update</h1>
    <p role="status" className="my-4 text-sm text-muted">{error || (busy ? "Downloading and verifying the update…" : done ? "Update verified. Finish any installer, then reopen Twilight." : "Twilight Launcher "+version+" is available.")}</p>
    <div className="flex gap-2"><button disabled={busy || done} className="rounded-xl bg-accent px-4 py-2 text-accent-fg" onClick={async()=>{
      setBusy(true); setError("");
      try { await invoke("install_update", {version}); setDone(true); }
      catch(e) { setError(String(e)); } finally { setBusy(false); }
    }}>Continue</button><button disabled={busy} className="rounded-xl bg-elevated px-4 py-2" onClick={()=>setVersion(null)}>Skip</button></div>
  </dialog>;
}
