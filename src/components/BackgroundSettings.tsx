import { useEffect, useState } from "react";
import type { LauncherSettings } from "../types/launcher";

import { BackgroundMedia } from "./BackgroundMedia";
import { mediaStore, prepareBackground, type BackgroundOptions } from "../lib/background";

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
  const current = {...settings, ...options};
  const source = file ?? image;
  useEffect(() => { setFile(undefined); set({}); setError(""); setReady(false); }, [image, mode]);

  async function apply(remove = false) {
    setBusy(true);
    setError("");
    const key = file && !remove ? "media:" + crypto.randomUUID() : null;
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
            <button key={value} type="button" disabled={busy} aria-pressed={mode === value}
              className="rounded-lg border border-border px-3 py-2 text-xs aria-pressed:border-accent aria-pressed:bg-elevated"
              onClick={async () => {
                setBusy(true);
                setError("");
                try { await onModeChange(value); }
                catch (err) { setError(String(err)); }
                finally { setBusy(false); }
              }}>{value === "oled" ? "OLED" : value[0].toUpperCase() + value.slice(1)}</button>
          )}
        </div>
        {mode === "seasonal" && <p className="text-xs text-muted">The landscape follows your local season and hemisphere.</p>}
        {mode === "custom" && <>
          <fieldset disabled={busy} className="min-w-0 space-y-4 text-xs">
            <input type="file" aria-label="Background image or video" className="max-w-full file:rounded-lg file:bg-elevated file:p-2 file:text-fg"
              accept=".png,.jpg,.jpeg,.apng,.gif,.avif,.webp,.bmp,.heif,.heic,.tif,.tiff,.mp4,.m4v,.webm,.ogv,.mov,.avi,.mkv"
              onChange={async event => {
                const picked = event.target.files?.[0];
                event.target.value = "";
                if (!picked) return;
                setBusy(true);
                setError("");
                try { const blob = await prepareBackground(picked); setReady(false); setFile(blob); }
                catch (cause) { setError(String(cause)); }
                finally { setBusy(false); }
              }} />
            {source && <>
              <div className="h-44 overflow-hidden rounded-xl bg-bg">
                <BackgroundMedia source={source} options={current} preview onReady={() => setReady(true)}
                  onError={() => { setReady(false); setError("This image or video codec could not be opened. Try PNG or WebM."); }} />
              </div>
              <div className="flex flex-wrap items-center gap-4">
                <label>Layout <select className="rounded-lg bg-elevated p-2" value={current.background_fit ?? "cover"}
                  onChange={e => set({...options, background_fit: e.target.value as BackgroundOptions["background_fit"]})}>
                  <option value="cover">Fill</option><option value="contain">Fit</option><option value="fill">Stretch</option><option value="none">Original</option>
                </select></label>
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
