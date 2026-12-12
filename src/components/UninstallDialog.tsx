import { useLayoutEffect, useRef, useState } from "react";
import { AlertTriangle, Archive, Trash2, X } from "lucide-react";

export function UninstallDialog({
  busy,
  onClose,
  onConfirm,
}: {
  busy: boolean;
  onClose: () => void;
  onConfirm: (deleteData: boolean) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [deleteData, setDeleteData] = useState(false);

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    const previous = document.activeElement;
    if (!element.matches(":modal")) element.showModal();
    return () => {
      if (element.open) element.close();
      if (previous instanceof HTMLElement) previous.focus();
    };
  }, []);

  return <dialog ref={dialog} aria-labelledby="uninstall-title" onCancel={event => {
    event.preventDefault();
    if (!busy) onClose();
  }} onMouseDown={event => {
    if (event.target === event.currentTarget && !busy) onClose();
  }} className="fixed inset-0 m-auto max-h-[90vh] w-[min(92vw,32rem)] overflow-auto rounded-2xl border border-border bg-surface p-5 text-fg shadow-2xl backdrop:bg-black/70 backdrop:backdrop-blur-sm">
    <div className="mb-4 flex items-start justify-between gap-4">
      <div>
        <p className="text-[11px] font-mono uppercase tracking-wider text-muted">Settings · Uninstall</p>
        <h2 id="uninstall-title" className="mt-1 text-lg font-semibold">Uninstall TwilightLauncher</h2>
      </div>
      <button type="button" aria-label="Close uninstall dialog" disabled={busy} onClick={onClose}
        className="rounded-lg p-2 text-muted hover:bg-elevated hover:text-fg disabled:opacity-50">
        <X size={16} />
      </button>
    </div>

    <p className="mb-4 text-sm text-muted">Choose what to remove. TwilightLauncher will close when the uninstall starts.</p>
    <div className="space-y-2">
      <button type="button" aria-pressed={!deleteData} disabled={busy} onClick={() => setDeleteData(false)}
        className={`flex w-full items-start gap-3 rounded-xl border p-4 text-left transition-colors ${!deleteData ? "border-accent bg-accent/10" : "border-border bg-elevated hover:border-fg/30"}`}>
        <Archive className="mt-0.5 shrink-0 text-muted" size={18} />
        <span>
          <span className="block text-sm font-semibold">Uninstall and keep my data</span>
          <span className="mt-1 block text-xs leading-relaxed text-muted">Remove the launcher, but keep profiles, worlds, saves, accounts, settings, and downloaded game files.</span>
        </span>
      </button>
      <button type="button" aria-pressed={deleteData} disabled={busy} onClick={() => setDeleteData(true)}
        className={`flex w-full items-start gap-3 rounded-xl border p-4 text-left transition-colors ${deleteData ? "border-red-500/70 bg-red-500/10" : "border-border bg-elevated hover:border-fg/30"}`}>
        <Trash2 className="mt-0.5 shrink-0 text-red-400" size={18} />
        <span>
          <span className="block text-sm font-semibold">Uninstall and delete everything</span>
          <span className="mt-1 block text-xs leading-relaxed text-muted">Also permanently remove profiles, worlds, saves, mods, screenshots, settings, downloaded files, and saved sign-ins.</span>
        </span>
      </button>
    </div>

    {deleteData && <p role="alert" className="mt-4 flex items-start gap-2 rounded-lg border border-red-500/30 bg-red-500/10 p-3 text-xs leading-relaxed text-red-200">
      <AlertTriangle size={16} className="mt-0.5 shrink-0" />
      This cannot be undone. Make a backup of anything you want to keep before continuing.
    </p>}
    <div className="mt-5 flex justify-end gap-2">
      <button type="button" disabled={busy} onClick={onClose}
        className="rounded-lg border border-border px-3 py-2 text-xs hover:bg-elevated disabled:opacity-50">Cancel</button>
      <button type="button" disabled={busy} onClick={() => onConfirm(deleteData)}
        className={`rounded-lg px-3 py-2 text-xs font-semibold disabled:opacity-50 ${deleteData ? "bg-red-600 text-white hover:bg-red-500" : "bg-fg text-bg hover:opacity-90"}`}>
        {busy ? "Preparing uninstall…" : deleteData ? "Delete all data and uninstall" : "Uninstall and keep data"}
      </button>
    </div>
  </dialog>;
}
