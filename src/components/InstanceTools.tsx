import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { LauncherBridge } from "../lib/bridge";
import type { Profile } from "../types/launcher";
import { Select } from "./Select";

type Release = { id: string; label: string; recommended: boolean };
interface Props {
  profile: Profile;
  profiles: Profile[];
  running: boolean;
  save: (profile: Profile) => Promise<void>;
  changed: (profiles: Profile[], selected: Profile) => void;
  notify: (message: string) => void;
}
const control = "rounded-lg border border-border bg-elevated px-3 py-2 text-xs disabled:opacity-50";

export function InstanceTools({ profile, profiles, running, save, changed, notify }: Props) {
  const [busy, setBusy] = useState("");
  async function run(label: string, action: () => Promise<void>) {
    setBusy(label);
    try { await action(); } catch (error) { notify(String(error)); }
    finally { setBusy(""); }
  }

  return <fieldset disabled={running || !!busy} className="max-w-3xl space-y-4 rounded-2xl border border-border bg-surface p-4">
    <div className="flex flex-wrap items-center gap-3 text-sm"><span>Sync settings before launch</span>
      <Select label="Sync settings before launch" className={control} value={profile.settings_source ?? ""} onChange={value => {
        const source = value || null;
        void run("Saving…", () => save({ ...profile, settings_source: source }));
      }}
        items={[{ value: "", label: "Off" },
          ...profiles.filter(p => p.id !== profile.id).map(p => ({ value: p.id, label: "From " + p.name }))]} />
    </div>
    {profile.settings_source && <p className="text-xs text-muted">Copies keybinds, game options and resource-pack order from the selected instance. Close its game before launching this one.</p>}
    <LinkedPackControl profile={profile} running={running || !!busy} changed={changed} notify={notify} />
    {busy && <p role="status" className="text-xs">{busy}</p>}
  </fieldset>;
}


export function LinkedPackControl({ profile, running, changed, notify }: Pick<Props, "profile" | "running" | "changed" | "notify">) {
  const [releases, setReleases] = useState<Release[]>([]);
  const [version, setVersion] = useState("");
  const [busy, setBusy] = useState("");
  async function run(label: string, action: () => Promise<void>) {
    setBusy(label);
    try { await action(); } catch (error) { notify(String(error)); }
    finally { setBusy(""); }
  }

  if (!profile.linked_modpack_id) return null;
  return <fieldset className="space-y-2" disabled={running || !!busy}>
      <div className="flex flex-wrap items-center gap-2">
        <button className={control} onClick={() => void run("Loading releases…", async () => {
          const versions = await invoke<Release[]>("linked_versions", { profileId: profile.id });
          setReleases(versions);
          setVersion(versions.find(release => release.recommended)?.id ?? "");
          if (!versions.length) notify("No downloadable releases found.");
        })}>Browse modpack versions</button>
        {!!releases.length && <><Select label="Modpack version" className={control} value={version} onChange={setVersion}
          items={[{ value: "", label: "Choose release" },
            ...releases.map(v => ({ value: v.id, disabled: v.id === profile.linked_version_id,
              label: v.label + (v.id === profile.linked_version_id ? " (installed)" : v.recommended ? " (available update)" : "") }))]} /><button className={control} disabled={!version} onClick={() => void run("Preparing instance and saving worlds…", async () => {
          const next = await invoke<Profile>("switch_version", { profileId: profile.id, versionId: version });
          changed((await LauncherBridge.getState()).profiles, next);
          notify("Switched to " + next.name);
        })}>Switch version</button></>}
      </div>
      {!!releases.length && <p className="text-xs text-muted">Switching saves a snapshot of each world and opens the release in a new instance with copies of your worlds. The previous instance stays in your library.</p>}
    {busy && <p role="status" className="text-xs">{busy}</p>}
  </fieldset>;
}
