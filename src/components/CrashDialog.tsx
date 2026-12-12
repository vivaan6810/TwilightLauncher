import { useEffect, useRef, useState } from "react";
import { Download, FolderOpen, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import type { CrashDiagnosis } from "../types/launcher";

export interface LaunchFailure {
  id: string;
  title: string;
  profile: string;
  profileId: string;
  detail: string;
  logId?: string;
  logError?: string;
  diagnosis?: CrashDiagnosis;
}

export function CrashDialog({ failure, dismiss }: { failure: LaunchFailure; dismiss: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  async function downloadLogs() {
    if (!failure.logId) return;
    setError("");
    try {
      const content = await invoke<string>("read_failure_log", { id: failure.logId });
      const url = URL.createObjectURL(new Blob([content], { type: "text/plain;charset=utf-8" }));
      const name = failure.profile.replace(/[^a-z0-9._-]+/gi, "-").replace(/^-+|-+$/g, "") || "minecraft";
      const link = document.createElement("a");
      link.href = url;
      link.download = `${name}-crash.log`;
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (cause) {
      setError(String(cause));
    }
  }

  async function openLogDirectory() {
    setError("");
    try {
      await invoke("open_profile_logs_directory", { profileId: failure.profileId });
    } catch (cause) {
      setError(String(cause));
    }
  }

  return <dialog ref={dialog} aria-labelledby="failure-title" onCancel={event => {
    event.preventDefault();
    dismiss();
  }} className="m-auto w-[min(30rem,92vw)] rounded-2xl border border-border bg-surface p-6 text-fg shadow-2xl backdrop:bg-black/70 backdrop:backdrop-blur-sm">
    <button type="button" aria-label="Dismiss" onClick={dismiss}
      className="absolute right-3 top-3 rounded-lg p-2"><X size={16}/></button>
    <p className="pr-8 text-xs text-muted">{failure.profile}</p>
    <h2 id="failure-title" className="my-2 text-lg font-semibold">{failure.title}</h2>
    {failure.detail && <p className="max-h-24 overflow-auto break-words text-sm text-muted">{failure.detail}</p>}
    <div className="mt-4 flex flex-wrap gap-2">
      <button type="button" disabled={!failure.logId} onClick={() => void downloadLogs()}
        className="inline-flex items-center gap-2 rounded-lg bg-accent px-4 py-2 text-sm font-semibold text-accent-fg disabled:opacity-50">
        <Download size={16}/> Download logs
      </button>
      <button type="button" onClick={() => void openLogDirectory()}
        className="inline-flex items-center gap-2 rounded-lg bg-elevated px-4 py-2 text-sm font-semibold">
        <FolderOpen size={16}/> Open log directory
      </button>
    </div>
    <section aria-labelledby="possible-causes" className="mt-5 rounded-xl border border-border bg-elevated p-4 text-sm">
      <h3 id="possible-causes" className="mb-2 font-semibold">Possible causes</h3>
      {failure.diagnosis ? <div className="space-y-2">
        <p className="font-medium">{failure.diagnosis.title}</p>
        <p className="text-muted">{failure.diagnosis.summary}</p>
        <p><span className="font-medium">Suggested fix:</span> <span className="text-muted">{failure.diagnosis.suggested_fix}</span></p>
      </div> : <p className="text-muted">The launcher couldn’t identify a likely cause. Download the logs or open the log directory to investigate.</p>}
    </section>
    {(error || failure.logError) && <p role="alert" className="mt-3 break-words text-xs text-red-300">{error || failure.logError}</p>}
  </dialog>;
}
