import { useState } from "react";
import { readProfileImage } from "../lib/profileImage";
import { ProfileIcon, profileIconOptions } from "./ProfileIcon";

export function ProfileIconPicker({ icon, disabled, onChange }: {
  icon: string;
  disabled?: boolean;
  onChange: (icon: string) => void | Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function choose(value: string | File) {
    setBusy(true);
    setError("");
    try {
      await onChange(typeof value === "string" ? value : await readProfileImage(value, 128));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  }
  return <fieldset disabled={disabled || busy} className="space-y-2">
    <legend className="text-xs font-medium">Profile icon</legend>
    <div className="flex flex-wrap gap-1.5 max-h-36 [@media(max-height:620px)]:max-h-24 overflow-auto p-1">
      {profileIconOptions.map(([id, name]) => <button key={id} type="button"
        aria-label={name} title={name} aria-pressed={icon === id}
        className="rounded-xl aria-pressed:ring-2 aria-pressed:ring-accent"
        onClick={() => void choose(id)}><ProfileIcon icon={id} /></button>)}
    </div>
    <label className="flex flex-wrap items-center gap-2 text-xs">
      Upload custom icon
      <input type="file" accept="image/png,image/jpeg,image/webp" onChange={event => {
        const file = event.currentTarget.files?.[0];
        event.currentTarget.value = "";
        if (file) void choose(file);
      }} />
    </label>
    {icon.startsWith("data:image/") && <ProfileIcon icon={icon} />}
    {error && <p role="alert" className="text-xs">{error}</p>}
  </fieldset>;
}
