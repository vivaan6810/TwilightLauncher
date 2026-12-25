import { useRef, useState } from "react";
import { readProfileImage } from "../lib/profileImage";
import type { Profile } from "../types/launcher";
import { ProfileIconPicker } from "./ProfileIconPicker";

export function ProfileArtwork({ profile, onSave }: {
  profile: Profile;
  onSave: (profile: Profile) => Promise<void>;
}) {
  const latest = useRef(profile);
  latest.current = profile;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function update(file?: File) {
    setBusy(true);
    setError("");
    try {
      const value = file ? await readProfileImage(file, 1600) : null;
      await onSave({ ...latest.current, banner_screenshot: value });
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }
  return <div className="space-y-4 p-5">
    <ProfileIconPicker icon={profile.icon} disabled={busy} onChange={icon => {
      // A rejected save used to surface only as an unhandled rejection.
      onSave({ ...latest.current, icon }).catch(e => setError(String(e)));
    }} />
    <div className="flex flex-wrap items-center gap-3">
        <label className="pressable inline-flex cursor-pointer items-center gap-2 rounded-lg bg-elevated px-3 py-1.5 text-xs text-muted hover:text-fg">
          Profile banner
          <input type="file" accept="image/png,image/jpeg,image/webp" disabled={busy} className="hidden"
            onChange={e => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; if (file) void update(file); }} />
        </label>
        {profile.banner_screenshot && (
          <button type="button" disabled={busy} onClick={() => void update()}
            className="pressable rounded-lg px-3 py-1.5 text-xs text-muted hover:bg-elevated hover:text-fg">
            Reset banner
          </button>
        )}
        <span className="settings-hint">PNG, JPEG or WebP · shown behind the profile header</span>
    </div>
    {error && <p role="alert" className="text-xs">{error}</p>}
  </div>;
}
