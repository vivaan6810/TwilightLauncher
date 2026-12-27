import { RotateCcw } from "lucide-react";
import { profileBanner } from "../lib/profileBanner";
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
  // The picker itself stays hidden; a button opens it so the control is focusable.
  const banner = useRef<HTMLInputElement>(null);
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
        <img src={profileBanner(profile)} alt="Current profile banner" className="h-16 w-36 rounded-lg object-cover" />
        <button type="button" disabled={busy} onClick={() => banner.current?.click()}
          className="pressable inline-flex items-center gap-2 rounded-lg bg-elevated px-3 py-1.5 text-xs text-muted hover:text-fg disabled:opacity-60">
          Profile banner
        </button>
        <input ref={banner} type="file" accept="image/png,image/jpeg,image/webp" disabled={busy} hidden
          tabIndex={-1} aria-hidden="true"
          onChange={e => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; if (file) void update(file); }} />
        {profile.banner_screenshot && (
          <button type="button" disabled={busy} onClick={() => void update()}
            className="pressable inline-flex items-center gap-2 rounded-lg px-3 py-1.5 text-xs text-muted hover:bg-elevated hover:text-fg">
            <RotateCcw size={15} aria-hidden="true" className={busy ? "motion-safe:animate-spin" : ""} />
            Reset to default
          </button>
        )}
        <span className="settings-hint">{profile.banner_screenshot ? "Custom banner" : "Default · " + profile.mc_version} · PNG, JPEG or WebP</span>
    </div>
    {error && <p role="alert" className="text-xs">{error}</p>}
  </div>;
}
