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
  return <div className="space-y-3 p-4">
    <ProfileIconPicker icon={profile.icon} disabled={busy} onChange={icon => onSave({ ...latest.current, icon })} />
    <div className="flex flex-wrap items-center gap-3 text-xs">
        <label className="flex flex-wrap items-center gap-3">Profile banner
          <input type="file" accept="image/png,image/jpeg,image/webp" disabled={busy}
            className="max-w-full file:rounded-lg file:bg-elevated file:px-3 file:py-2 file:text-fg"
            onChange={e => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; if (file) void update(file); }} />
        </label>
        {profile.banner_screenshot && <button type="button" disabled={busy} onClick={() => void update()}>Reset banner</button>}
    </div>
    {error && <p role="alert" className="text-xs">{error}</p>}
  </div>;
}
