import { useEffect, useRef, useState } from "react";
import { FileText, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";

export interface LaunchFailure {
  title: string;
  profile: string;
  detail: string;
  logId?: string;
  logError?: string;
}

export function CrashDialog({ failure, dismiss }: { failure: LaunchFailure; dismiss: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  return <dialog ref={dialog} aria-labelledby="failure-title" aria-describedby="failure-detail"
    onCancel={e => { e.preventDefault(); dismiss(); }}
    className="m-auto w-[min(26rem,90vw)] rounded-2xl border border-border bg-surface p-6 text-fg shadow-2xl backdrop:bg-black/70 backdrop:backdrop-blur-sm">
    <button aria-label="Dismiss" onClick={dismiss} className="absolute right-3 top-3 rounded-lg p-2"><X size={16}/></button>
    <p className="pr-8 text-xs text-muted">{failure.profile}</p>
    <h2 id="failure-title" className="my-2 text-lg font-semibold">{failure.title}</h2>
    <p id="failure-detail" className="max-h-36 overflow-auto break-words text-sm">{failure.detail}</p>
    <button disabled={!failure.logId} onClick={() => { setError(""); void invoke("open_failure_log", { id: failure.logId }).catch(e => setError(String(e))); }}
      className="mt-5 inline-flex items-center gap-2 rounded-lg bg-accent px-4 py-2 text-sm font-semibold text-accent-fg disabled:opacity-50">
      <FileText size={16}/> Open log file
    </button>
    {(error || failure.logError) && <p role="alert" className="mt-2 text-xs">{error || failure.logError}</p>}
  </dialog>;
}
