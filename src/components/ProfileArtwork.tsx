import { useRef, useState } from "react";
import { readProfileImage } from "../lib/profileImage";
import type { Profile } from "../types/launcher";

export function ProfileArtwork({ profile, onSave }: {
  profile: Profile;
  onSave: (profile: Profile) => Promise<void>;
}) {
  const latest = useRef(profile);
  latest.current = profile;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function update(field: "icon" | "banner_screenshot", file?: File) {
    setBusy(true);
    setError("");
    try {
      const value = file ? await readProfileImage(file, field === "icon" ? 128 : 1600) : field === "icon" ? "cube" : null;
      await onSave({ ...latest.current, [field]: value });
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }
  return <div className="space-y-3 p-4">
    {(["icon", "banner_screenshot"] as const).map(field => {
      const label = field === "icon" ? "Profile icon" : "Profile banner";
      const custom = field === "icon" ? profile.icon.startsWith("data:image/") : !!profile.banner_screenshot;
      return <div key={field} className="flex flex-wrap items-center gap-3 text-xs">
        <label className="flex flex-wrap items-center gap-3">{label}
          <input type="file" accept="image/png,image/jpeg,image/webp" disabled={busy}
            className="max-w-full file:rounded-lg file:bg-elevated file:px-3 file:py-2 file:text-fg"
            onChange={e => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; if (file) void update(field, file); }} />
        </label>
        {custom && <button type="button" disabled={busy} onClick={() => void update(field)}>Reset {field === "icon" ? "icon" : "banner"}</button>}
      </div>;
    })}
    {error && <p role="alert" className="text-xs">{error}</p>}
  </div>;
}
