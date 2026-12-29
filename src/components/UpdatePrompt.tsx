import { useCallback, useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";
import { randomId } from "../lib/randomId";
import { activity, notifications, notify } from "../lib/notifications";
import { ProgressBar } from "./NotificationCenter";
import { AnnouncementPrompt } from "./AnnouncementPrompt";

type Update = { automatic?: boolean; signed?: boolean; manual_only?: boolean; native: boolean; version: string; package: string; previous_failure: boolean; pending: boolean; size: number; changelog: string };
const stages = {
  preparing: "Confirming release", signature: "Checking installer signature", connecting: "Connecting to GitHub", downloading: "Downloading update",
  verifying: "Verifying SHA-256 checksum", dependencies: "Checking system dependencies",
  backup: "Backing up current AppImage", installing: "Installing update", staging: "Starting Twilight Updater",
  installer: "Waiting for the system installer", restoring: "Restoring previous version",
};
type Progress = { stage: keyof typeof stages; downloaded: number; total: number; speed: number };
const results = {
  ready: "Verified and ready. Restart now or install when Twilight closes.",
  restarting: "Restarting Twilight to finish the update…",
  appimage: "AppImage updated. Close and reopen Twilight to use the new version.",
  installed: "Update installed. Reopen Twilight to use the new version.",
  handoff: "Finish the update in your system installer, then reopen Twilight.",
  restored: "Previous version restored. Close and reopen Twilight.",
};
function size(bytes: number) {
  if (bytes < 1024) return Math.round(bytes) + " B";
  return bytes < 1048576 ? (bytes / 1024).toFixed(1) + " KiB" : (bytes / 1048576).toFixed(1) + " MiB";
}
function eta(seconds: number) {
  const s = Math.max(1, Math.ceil(seconds));
  return "≈ " + (s < 60 ? s + "s" : s < 3600 ? Math.floor(s/60) + "m " + s%60 + "s" :
    Math.floor(s/3600) + "h " + Math.floor(s%3600/60) + "m") + " left";
}
const details = { label: "Details", run: () => window.dispatchEvent(new Event("twilight:check-update")) };
const secondary = "rounded-xl bg-elevated px-4 py-2 hover:bg-fg/10 disabled:opacity-50";

// The launcher state loads in parallel. A slow release request may finish after startup.
export function LauncherStartup({ children }: { children: (starting: boolean) => React.ReactNode }) {
  const query = new URLSearchParams(window.location.search);
  const preview = !isTauriDesktop() && query.get("preview") === "startup";
  const hold = query.get("hold") === "1";
  const [starting, setStarting] = useState(preview);
  useEffect(() => {
    if (!preview || hold) return;
    const timer = setTimeout(() => setStarting(false), 1200);
    return () => clearTimeout(timer);
  }, [preview, hold]);
  return <>{children(starting)}<UpdatePrompt /><AnnouncementPrompt /></>;
}

function UpdatePrompt() {
  const [visible, show] = useState(false);
  const [update, setUpdate] = useState<Update | null>(null);
  const [restore, setRestore] = useState(false);
  const [canRestore, setCanRestore] = useState(false);
  const [keychainAccounts, setKeychainAccounts] = useState(false);
  const [checking, setChecking] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [manual, setManual] = useState(false);
  const [done, setDone] = useState("");
  const [progress, setProgress] = useState<Progress>();
  const [stalled, setStalled] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const request = useRef("");
  const ready = useRef(false);
  const offered = useRef("");
  const revision = useRef(0);
  const last = useRef(0);
  const timer = useRef<number>();
  const dialog = useRef<HTMLDialogElement>(null);
  const invalidateChecks = useCallback(() => { revision.current++; }, []);

  async function check(forRestore = false, foreground = true, retryVersion?: string) {
    if (request.current || ready.current) { if (foreground) show(true); return; }
    const id = ++revision.current;
    clearTimeout(timer.current);
    show(foreground);
    setChecking(true);
    setRestore(forRestore);
    setUpdate(null);
    setMessage("");
    setError("");
    setManual(false);
    setDone("");
    if (foreground) notifications.dismiss("updater");
    notifications.dismiss("update-check");
    try {
      if (forRestore) {
        const [available, state] = await Promise.all([
          invoke<boolean>("can_restore_appimage"),
          LauncherBridge.getState().catch(() => null),
        ]);
        if (id !== revision.current) return;
        setCanRestore(available);
        // Unknown account state must keep the warning: the previous version may
        // still be unable to read Java-only Microsoft accounts.
        setKeychainAccounts(state ? state.accounts.some(account => account.secrets_in_keychain) : true);
        if (!available) setMessage("The previous version backup is no longer available.");
        return;
      }
      const result = await invoke<Update | null>("check_update");
      if (id !== revision.current) return;
      if (result?.pending) {
        setMessage("Twilight Updater is finishing the update.");
        if (!foreground) timer.current = window.setTimeout(() => void check(false, false), 3000);
        return;
      }
      if (!result) { setMessage("No newer compatible release is available."); return; }
      setUpdate(result);
      if (!foreground && offered.current === result.version && !result.automatic) return;
      offered.current = result.version;
      if (result.manual_only) {
        setManual(true);
        setMessage("A signed automatic update is unavailable. Download the Windows setup file from GitHub.");
        if (foreground) show(true);
        else notify("Twilight " + result.version + " is available.", details, {id: "updater"});
        return;
      }
      if (!foreground && result.automatic && !result.previous_failure) {
        void apply(result, true);
        return;
      }
      if (!foreground && result.signed && !result.previous_failure) {
        notify("Update available. Automatic download paused on this connection.", details, {id: "updater"});
        return;
      }
      if (retryVersion && retryVersion === result.version) { void apply(result); return; }
      if (result.previous_failure) {
        setManual(result.native);
        setError("The last update didn’t finish. Retry or open the release on GitHub.");
      }
      show(true);
    } catch (cause) {
      if (id !== revision.current) return;
      setError(String(cause));
      notify(forRestore ? "Could not check the backup." : "Could not check for launcher updates.",
        { label: "Retry", run: () => check(forRestore) }, { id: "update-check", quiet: true });
    } finally { if (id === revision.current) setChecking(false); }
  }

  useEffect(() => {
    if (!isTauriDesktop() || visible || checking || progress || done || (error && update) || message.startsWith("Download cancelled")) return;
    const interval = setInterval(() => {
      if (!document.hidden && !document.documentElement.hasAttribute("data-game-mode")) void check(false, false);
    }, 5 * 60 * 1000);
    return () => clearInterval(interval);
  }, [visible, checking, progress, done, error, message, update]);

  useEffect(() => {
    if (!isTauriDesktop()) return;
    let active = true;
    timer.current = window.setTimeout(() => void check(false, false), 0);
    void invoke<boolean>("can_restore_appimage").then(value => {
      if (active && !request.current) setCanRestore(value);
    }).catch(() => {});
    const open = () => void check();
    const backup = () => void check(true);
    window.addEventListener("twilight:check-update", open);
    window.addEventListener("twilight:restore-previous-version", backup);
    return () => {
      active = false;
      invalidateChecks();
      clearTimeout(timer.current);
      window.removeEventListener("twilight:check-update", open);
      window.removeEventListener("twilight:restore-previous-version", backup);
      activity("update");
    };
  }, [invalidateChecks]);
  useEffect(() => {
    window.dispatchEvent(new CustomEvent("twilight:restore-availability", { detail: canRestore }));
  }, [canRestore]);
  useEffect(() => {
    if (visible && dialog.current && !dialog.current.open) dialog.current.showModal();
  }, [visible]);

  const transferring = progress?.stage === "downloading" || progress?.stage === "connecting";
  useEffect(() => {
    if (!transferring) return;
    const interval = window.setInterval(() => setStalled(performance.now() - last.current > 6000), 1000);
    return () => clearInterval(interval);
  }, [transferring]);
  const percent = progress?.stage === "downloading" && progress.total ?
    Math.floor(100 * progress.downloaded / progress.total) : undefined;
  const status = cancelling && transferring ? "Cancelling download" : stalled && transferring ?
    "Waiting for data" : progress ? stages[progress.stage] ?? "Updating" : "";
  const bytes = progress && transferring ? size(progress.downloaded) + " / " + size(progress.total) : "";
  const speed = progress?.speed && !stalled ? size(progress.speed) + "/s" : "—";
  const remaining = progress?.speed && !stalled ? eta((progress.total - progress.downloaded) / progress.speed) :
    stalled ? "No data received" : "Estimating…";
  useEffect(() => {
    if (progress) activity("update", { text: status, percent, action: details,
      detail: transferring ? [bytes, speed, remaining].join(" · ") : update?.package });
    else activity("update");
  }, [progress, status, percent, transferring, bytes, speed, remaining, update]);

  async function apply(release: Update | null, automatic = false) {
    if (request.current) return;
    const id = request.current = randomId();
    setMessage("");
    setError("");
    setManual(false);
    setCancelling(false);
    setStalled(false);
    notifications.dismiss("updater");
    let stage: Progress["stage"] = release ? "preparing" : "restoring";
    setProgress({ stage, total: 0, speed: 0, downloaded: 0 });
    try {
      let result: keyof typeof results | "cancelled" | "metered";
      if (release) {
        const channel = new Channel<Progress>();
        channel.onmessage = event => {
          if (request.current !== id) return;
          stage = event.stage;
          last.current = performance.now();
          setStalled(false);
          setProgress(event);
        };
        result = await invoke("install_update", { version: release.version, requestId: id, progress: channel, automatic });
      } else {
        await invoke("restore_appimage");
        result = "restored";
      }
      if (result === "cancelled") {
        setMessage("Download cancelled. You can start again.");
        notify("Launcher download cancelled.", { label: "Retry", run: () => check(false, true, release?.version) }, { id: "updater", quiet: !!dialog.current?.open });
        return;
      }
      if (result === "metered") {
        // The connection turned metered after the check: stop, and let the player start it.
        const text = "Automatic download paused on this connection. Start the download when you are ready.";
        setMessage(text);
        notify(text, { label: "Download", run: () => void apply(release) }, { id: "updater" });
        return;
      }
      if (result === "ready") {
        ready.current = true;
        setDone(results.ready);
        notify("Twilight " + release?.version + " is ready.", {label: "Restart to update", run: restart},
          {id: "updater", tone: "success", quiet: !!dialog.current?.open});
        return;
      }
      setDone(results[result]);
      notify(results[result], undefined, { id: "updater", quiet: !!dialog.current?.open });
      setCanRestore(await invoke<boolean>("can_restore_appimage").catch(() => false));
    } catch (cause) {
      if (release?.native && !String(cause).startsWith("Close Minecraft") && !String(cause).startsWith("Uninstall")) {
        setManual(true);
        if (!release.signed) show(true);
      }
      const summary = release ? "Update failed · " + stages[stage] : "Could not restore the previous version.";
      setError(summary + "\n" + String(cause));
      notify(summary, { label: "Details", run: () => show(true) },
        { id: "updater", tone: "error", persistent: true, quiet: !!dialog.current?.open });
    } finally {
      request.current = "";
      setProgress(undefined);
    }
  }

  async function restart() {
    if (!ready.current || request.current) return;
    request.current = "restart";
    setChecking(true);
    try { await invoke("restart_to_update"); }
    catch (cause) {
      setError(String(cause));
      show(true);
      if (!String(cause).startsWith("Close Minecraft")) {
        ready.current = false;
        setDone("");
        setManual(true);
        // The notice still offered "Restart to update" for an installer that is gone.
        notify("That update is no longer ready. Check again to download it.",
          { label: "Check again", run: () => void check(false, true) },
          { id: "updater", tone: "error", quiet: !!dialog.current?.open });
      }
    } finally { setChecking(false); request.current = ""; }
  }
  async function cancel() {
    setCancelling(true);
    try { await invoke("cancel_update", { requestId: request.current }); }
    catch (cause) { setCancelling(false); setError(String(cause)); }
  }
  function hide() {
    show(false);
  }
  if (!visible) return null;
  return <dialog ref={dialog} aria-labelledby="update-title" onCancel={e => { e.preventDefault(); hide(); }}
    className="fixed inset-0 m-auto max-h-[90vh] overflow-auto w-[min(92vw,31rem)] rounded-2xl border border-border bg-surface p-6 text-sm text-fg shadow-2xl backdrop:bg-black/70">
    <h1 id="update-title" className="launcher-heading text-xl">{restore ? "Restore previous version" :
      manual ? "Updater unavailable" : update ? "Twilight Launcher " + update.version : "Launcher updates"}</h1>
    {update && <p className="mt-1 break-all text-xs text-muted">{update.package} · {size(update.size)}</p>}
    <div className="my-5">
      {progress ? <div className="rounded-xl bg-elevated p-4 tabular-nums">
        <div className="mb-3 flex justify-between font-medium"><span role="status">{status}</span>
          {percent !== undefined && <span>{percent}%</span>}</div>
        <ProgressBar label={status} percent={percent}/>
        {transferring && <div className="mt-3 flex flex-wrap justify-between gap-2 text-xs text-muted">
          <span>{bytes}</span><span>{speed}</span><span>{remaining}</span>
        </div>}
        {progress.stage === "installer" && <p className="mt-3 text-muted">Follow the prompts in the installer window.</p>}
      </div> : <p role="status" className="text-muted">{checking ? "Checking…" : done || message || (restore && !error ?
        "Replace this AppImage with the previous copy?" : "")}</p>}
      {restore && canRestore && keychainAccounts && !checking && !progress && !done &&
        <p className="mt-3">The previous version cannot read Java-only Microsoft accounts from the system keychain. You’ll need to sign in again after restoring.</p>}
      {error && <p role="alert" className="mt-3 max-h-36 overflow-auto whitespace-pre-wrap break-words">{error}</p>}
      {manual && (update?.manual_only || update?.signed) && <p className="mt-3 text-muted">Use the setup.exe from the latest release.</p>}
      {manual && !update?.manual_only && !update?.signed && <p className="mt-3 text-muted">Download TwilightUpdater.exe from GitHub. Close Twilight, then run the updater. For a custom installation or portable copy, place it beside the launcher first.</p>}
      {update?.signed && !manual && !done && !progress && <p className="text-muted">The installer will be verified before it runs when you exit.</p>}
      {update?.native && !update.signed && !manual && !error && !done && !progress && <p className="text-muted">Twilight will download the updater and restart automatically. Close Minecraft first.</p>}
      {!progress && !done && update?.changelog && <details className="mt-3">
        <summary className="cursor-pointer">Changelog</summary>
        <div className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words text-muted">{update.changelog}</div>
      </details>}
    </div>
    <div className="flex flex-wrap justify-end gap-2">
      {transferring && <button className={secondary} disabled={cancelling} onClick={cancel}>Cancel download</button>}
      <button className={secondary} onClick={hide}>{progress ? "Run in background" : manual ? "Later" : update && !done ? "Skip" : "Close"}</button>
      {manual && <button className={secondary} onClick={() => void invoke("download_windows_updater").catch(cause => setError(String(cause)))}>{update?.signed || update?.manual_only ? "Open GitHub" : "Download Updater"}</button>}
      {ready.current && <button className="rounded-xl bg-accent px-4 py-2 text-accent-fg" disabled={checking} onClick={restart}>Restart to update</button>}
      {!update?.manual_only && !checking && !progress && !done && (error || update || (restore && canRestore)) &&
        <button className="rounded-xl bg-accent px-4 py-2 font-medium text-accent-fg"
          onClick={() => error ? void check(restore, true, update?.version) : void apply(update)}>
          {error ? "Retry" : restore ? "Restore" : "Download update"}</button>}
    </div>
  </dialog>;
}
