import { useEffect, useState } from "react";
import type { Profile } from "../types/launcher";
import { isTauriDesktop, LauncherBridge, type WorldSave } from "../lib/bridge";

const button = "min-h-11 sm:min-h-9 max-w-full shrink-0 rounded-xl bg-elevated px-3 py-2 text-xs disabled:opacity-50";

export function ProfileWorlds({ profile, running }: { profile: Profile; running: boolean }) {
  const [worlds, setWorlds] = useState<string[]>([]);
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  useEffect(() => {
    let active = true;
    LauncherBridge.listProfileWorlds(profile.id).then(items => {
      if (active) { setWorlds(items); setReady(true); }
    }).catch(error => { if (active) setMessage(String(error)); });
    return () => { active = false; };
  }, [profile.id, running]);

  async function save(names: string[]) {
    setBusy(true);
    let completed = 0;
    try {
      for (const name of names) {
        setMessage("Saving " + name + "…");
        await LauncherBridge.saveWorld(profile, name);
        completed++;
      }
      setMessage(completed === 1 ? names[0] + " is in Saves." : completed + " worlds added to Saves.");
    } catch (error) {
      setMessage((completed ? completed + " already saved. " : "") + String(error));
    } finally { setBusy(false); }
  }

  return <section className="max-w-3xl space-y-3 rounded-2xl bg-surface p-4">
    <header className="flex items-center justify-between gap-3"><h2 className="font-semibold">Worlds</h2>
      <button className={button} disabled={busy || running || !worlds.length} onClick={() => void save(worlds)}>Save all worlds</button>
    </header>
    {worlds.map(world => <div key={world} className="flex items-center justify-between gap-3">
      <span className="break-all text-sm">{world}</span>
      <button className={button} aria-label={"Save " + world} disabled={busy || running} onClick={() => void save([world])}>Save</button>
    </div>)}
    {ready && !worlds.length && <p className="text-sm text-muted">This profile has no worlds yet.</p>}
    {running && <p className="text-xs text-muted">Close the game to save its worlds.</p>}
    <p role="status" className="empty:hidden text-xs text-muted">{message}</p>
  </section>;
}

export function SavesView({ profiles }: { profiles: Profile[] }) {
  const [saves, setSaves] = useState<WorldSave[]>([]);
  const [target, setTarget] = useState(profiles[0]?.id ?? "");
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(false);
  const [message, setMessage] = useState("");
  useEffect(() => {
    LauncherBridge.listWorldSaves().then(items => { setSaves(items); setReady(true); }).catch(e => setMessage(String(e)));
  }, []);
  async function restore(id: string) {
    setBusy(true);
    try { setMessage("Restored as " + await LauncherBridge.restoreWorldSave(target, id)); }
    catch (error) { setMessage(String(error)); }
    finally { setBusy(false); }
  }
  return <section className="max-w-3xl space-y-4">
    <header className="flex flex-wrap items-center justify-between gap-3"><h1 className="launcher-heading text-3xl">Saves</h1>
      {isTauriDesktop() && <button className={button} onClick={() => void LauncherBridge.openWorldSavesFolder().catch(e => setMessage(String(e)))}>Open ZIP folder</button>}
    </header>
    {ready && !saves.length && <p className="rounded-2xl bg-surface p-5 text-sm text-muted">Save a world from its profile to see it here.</p>}
    {!!saves.length && <label className="flex flex-wrap items-center gap-3 text-sm">Restore into
      <select className={button} value={target} onChange={e => setTarget(e.target.value)}>
        {!profiles.length && <option value="">Create a profile first</option>}
        {profiles.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
      </select></label>}
    {saves.map(save => <article key={save.id} className="flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-surface p-4">
      <div className="min-w-0 max-w-full space-y-1 break-words"><h2 className="font-medium">{save.world}</h2><p className="text-xs text-muted">{save.profile} · {new Date(save.created_at).toLocaleString()}</p>
        {isTauriDesktop() && <p className="break-all text-xs text-muted">{save.id}.zip</p>}</div>
      <button disabled={!target || busy} className={button} onClick={() => void restore(save.id)}>Restore as copy</button>
    </article>)}
    <p role="status" className="text-sm text-muted">{message}</p>
  </section>;
}
