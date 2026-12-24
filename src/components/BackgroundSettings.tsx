import { useEffect, useRef, useState } from "react";
import type { LauncherSettings } from "../types/launcher";

import { BackgroundMedia } from "./BackgroundMedia";
import { mediaStore, prepareBackground, type BackgroundOptions } from "../lib/background";
import { randomId } from "../lib/randomId";
import { Select } from "./Select";

export function BackgroundSettings({ settings, onSave, onModeChange }: {
  settings: LauncherSettings;
  onSave: (image: string | null, options: BackgroundOptions) => Promise<void>;
  onModeChange: (mode: LauncherSettings["theme"] | "custom") => Promise<void>;
}) {
  const image = settings.background_image;
  const mode = (settings.custom_background_enabled ?? Boolean(image)) ? "custom" : settings.theme;
  const [file, setFile] = useState<Blob>();
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [options, set] = useState<BackgroundOptions>({});
  const picker = useRef<HTMLInputElement>(null);
  // Choosing "Custom" only stages the panel: the mode is saved when a background
  // is applied, so the ink reveal lands on the applied result instead of on a
  // button that has not picked anything yet.
  const [draft, setDraft] = useState(false);
  const current = {...settings, ...options};
  const source = file ?? image;
  const custom = draft || mode === "custom";
  useEffect(() => {
    setFile(undefined); set({}); setError(""); setReady(false);
    if (mode !== "custom") setDraft(false);
  }, [image, mode]);

  async function switchTo(next: LauncherSettings["theme"] | "custom") {
    setBusy(true);
    setError("");
    // A saved preset clears the staged Custom panel even when the setting did
    // not change, which the reset effect above would otherwise never notice.
    try { await onModeChange(next); setDraft(false); }
    catch (err) { setError(String(err)); setDraft(false); }
    finally { setBusy(false); }
  }

  async function apply(remove = false) {
    setBusy(true);
    setError("");
    const key = file && !remove ? "media:" + randomId() : null;
    try {
      if (key && file) await mediaStore(key, file);
      await onSave(remove ? null : key ?? image ?? null, remove ? {background_blur: 0} : options);
      if ((remove || key) && image?.startsWith("media:")) void mediaStore(image, null).catch(() => {});
      set({});
    } catch (cause) {
      if (key) void mediaStore(key, null).catch(() => {});
      setError(String(cause));
    } finally { setBusy(false); }
  }

  return (
    <section className="space-y-2">
      <h3 className="px-1 text-xs font-mono uppercase tracking-wider text-muted">Backgrounds</h3>
      <div className="space-y-4 rounded-2xl bg-surface p-5">
        <div role="group" aria-label="Background mode" className="flex flex-wrap gap-2">
          {(["light", "dark", "oled", "seasonal", "custom"] as const).map(value =>
            <button key={value} type="button" disabled={busy}
              aria-pressed={value === "custom" ? custom : !custom && mode === value}
              className="rounded-lg border border-border px-3 py-2 text-xs aria-pressed:border-accent aria-pressed:bg-elevated"
              onClick={async () => {
                if (value === "custom") {
                  setError("");
                  // Only a click can open the OS dialog, so it opens from this one
                  // whether or not a background is already saved. Nothing is
                  // written here: Apply is what turns Custom on. Cancelling the
                  // dialog leaves the saved background staged and ready to apply.
                  setDraft(true);
                  picker.current?.click();
                  return;
                }
                await switchTo(value);
              }}>{value === "oled" ? "OLED" : value[0].toUpperCase() + value.slice(1)}</button>
          )}
        </div>
        {!custom && mode === "seasonal" && <p className="text-xs text-muted">The landscape follows your local season and hemisphere.</p>}
        <input ref={picker} type="file" hidden disabled={busy} aria-label="Background image or video"
          accept=".png,.jpg,.jpeg,.apng,.gif,.avif,.webp,.bmp,.heif,.heic,.tif,.tiff,.mp4,.m4v,.webm,.ogv,.mov,.avi,.mkv"
          onChange={async event => {
            const picked = event.target.files?.[0];
            event.target.value = "";
            if (!picked) return;
            setDraft(true);
            setBusy(true);
            setError("");
            try { const blob = await prepareBackground(picked); setReady(false); setFile(blob); }
            catch (cause) { setError(String(cause)); }
            finally { setBusy(false); }
          }} />
        {custom && <>
          <fieldset disabled={busy} className="min-w-0 space-y-4 text-xs">
            <div className="flex flex-wrap items-center gap-3">
              <button type="button" className="rounded-lg border border-border px-3 py-2 text-xs"
                onClick={() => picker.current?.click()}>
                {file || image ? "Replace image or video" : "Choose image or video"}
              </button>
              <span className="text-muted">{file ? "Ready to apply." : image ? "In use as the background." : "Nothing chosen yet."}</span>
            </div>
            {source && <>
              <div className="h-44 overflow-hidden rounded-xl bg-bg">
                <BackgroundMedia source={source} options={current} preview onReady={() => setReady(true)}
                  onError={() => { setReady(false); setError("This image or video codec could not be opened. Try PNG or WebM."); }} />
              </div>
              <div className="flex flex-wrap items-center gap-4">
                <div className="flex items-center gap-2">Layout <Select label="Layout" className="rounded-lg bg-elevated p-2" value={current.background_fit ?? "cover"}
                  onChange={value => set({...options, background_fit: value as BackgroundOptions["background_fit"]})}
                  items={[{ value: "cover", label: "Fill" }, { value: "contain", label: "Fit" }, { value: "fill", label: "Stretch" }, { value: "none", label: "Original" }]} /></div>
                <label>Blur · {current.background_blur ?? 0}px <input type="range" max="32" disabled={current.background_economy}
                  value={current.background_blur ?? 0} onChange={e => set({...options, background_blur: e.target.valueAsNumber})} /></label>
                <label>Brightness · {current.background_brightness ?? 45}% <input type="range" min="10" max="125"
                  value={current.background_brightness ?? 45} onChange={e => set({...options, background_brightness: e.target.valueAsNumber})} /></label>
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <label><input type="checkbox" checked={!!current.background_economy}
                  onChange={e => set({...options, background_economy: e.target.checked})} /> Low power · pause video and disable blur</label>
                <button type="button" className="bg-elevated rounded-lg p-2" disabled={current.background_economy}
                  onClick={() => set({...options, background_paused: !current.background_paused})}>{current.background_paused ? "Play video" : "Pause video"}</button>
                <button type="button" className="rounded-lg bg-elevated p-2" onClick={() => void apply(true)}>Remove background</button>
                <button type="button" className="rounded-lg bg-accent text-accent-fg px-4 py-2 disabled:opacity-50" disabled={!ready}
                  onClick={() => void apply()}>{busy ? "Saving…" : "Apply background"}</button>
              </div>
            </>}
          </fieldset>
        </>}
        {error && <p role="alert" className="text-xs text-muted">{error}</p>}
      </div>
    </section>
  );
}
