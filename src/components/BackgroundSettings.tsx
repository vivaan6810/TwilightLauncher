import { useEffect, useState } from "react";
import type { LauncherSettings } from "../types/launcher";

import { readProfileImage } from "../lib/profileImage";

export function BackgroundSettings({ settings, onSave, onModeChange }: {
  settings: LauncherSettings;
  onSave: (image: string | null, blur: number) => Promise<void>;
  onModeChange: (mode: LauncherSettings["theme"] | "custom") => Promise<void>;
}) {
  const savedBlur = settings.background_blur ?? 0;
  const image = settings.background_image;
  const mode = (settings.custom_background_enabled ?? Boolean(image)) ? "custom" : settings.theme;
  const [blur, setBlur] = useState(savedBlur);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => setBlur(savedBlur), [savedBlur]);

  const update = async (getImage: () => Promise<string | null>, nextBlur: number) => {
    setBusy(true);
    setError("");
    try {
      await onSave(await getImage(), nextBlur);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="space-y-2">
      <h3 className="px-1 text-xs font-mono uppercase tracking-wider text-muted">Backgrounds</h3>
      <div className="space-y-4 rounded-2xl bg-surface p-5">
        <div role="group" aria-label="Background mode" className="flex flex-wrap gap-2">
          {(["dark", "oled", "seasonal", "custom"] as const).map(value =>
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
        <div className="flex flex-wrap items-center gap-3">
          <input aria-label="Background image" className="min-w-0 max-w-full text-xs file:mr-3 file:rounded-lg file:bg-elevated file:px-3 file:py-2 file:text-fg"
            type="file" accept="image/png,image/jpeg,image/webp,image/gif,image/avif" disabled={busy}
            onChange={event => {
              const file = event.currentTarget.files?.[0];
              event.currentTarget.value = "";
              if (file) void update(() => readProfileImage(file), blur);
            }}
          />
          {image && <button type="button" className="rounded-lg bg-elevated px-3 py-2 text-xs" disabled={busy}
            onClick={() => void update(async () => {
              // Clearing the image alone left the launcher on a blank custom
              // background instead of returning to the selected theme.
              await onModeChange(settings.theme);
              return null;
            }, 0)}>Remove background</button>}
        </div>
        {image && <>
          <div className="h-24 overflow-hidden rounded-xl bg-bg">
            <img src={image} alt="Background preview" className="h-full w-full object-cover" style={{ filter: `blur(${blur}px)`, transform: "scale(1.15)" }} />
          </div>
          <div className="flex flex-wrap items-center gap-3 text-xs">
            <label htmlFor="background-blur">Blur · {blur} px</label>
            <input id="background-blur" type="range" min="0" max="32" value={blur} disabled={busy}
              className="accent-accent" onChange={event => setBlur(event.currentTarget.valueAsNumber)} />
            <button type="button" className="rounded-lg bg-elevated px-3 py-2 disabled:opacity-50" disabled={busy || blur === savedBlur}
              onClick={() => void update(async () => image, blur)}>Apply blur</button>
          </div>
        </>}
        </>}
        {error && <p role="alert" className="text-xs text-muted">{error}</p>}
      </div>
    </section>
  );
}
