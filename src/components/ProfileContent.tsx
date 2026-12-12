import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FileArchive } from "lucide-react";
import { RepoIcon } from "./RepoIcon";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";
import type { FileNode, Profile } from "../types/launcher";

const categories = [
  { title: "Mods", folder: "mods", icon: "modded" },
  { title: "Resource packs", folder: "resourcepacks", icon: "blocks" },
  { title: "Shaders", folder: "shaderpacks", icon: "core-shaders" },
  { title: "Data packs", folder: "datapacks_global", icon: "datapack" },
] as const;

type ContentUpdate = { id: string; label: string };

export function ProfileContent({ profile, openBrowser, running }: { profile: Profile; openBrowser: () => void; running: boolean }) {
  const [kind, setKind] = useState<(typeof categories)[number]>(categories[0]);
  const [entries, setEntries] = useState<FileNode[]>([]);
  const [worlds, setWorlds] = useState<string[]>([]);
  const [world, setWorld] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [updates, setUpdates] = useState<Record<string, ContentUpdate>>({});
  const [updateStatus, setUpdateStatus] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (kind.folder !== "datapacks_global") return;
    let active = true;
    void LauncherBridge.listProfileWorlds(profile.id).then(items => { if (active) setWorlds(items); })
      .catch(cause => { if (active) setError(String(cause)); });
    return () => { active = false; };
  }, [profile.id, kind]);
  const folder = kind.folder === "datapacks_global" && world ? `saves/${world}/datapacks` : kind.folder;
  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    setUpdates({});
    setUpdateStatus("");
    void LauncherBridge.listDir(profile.id, folder).then(items => {
      if (active) setEntries(items.filter(item => !item.name.startsWith(".")));
    }).catch(cause => {
      if (active) { setEntries([]); setError(String(cause)); }
    }).finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [profile.id, folder]);

  const canCheck = isTauriDesktop() && !profile.linked_modpack_id
    && !(kind.folder === "datapacks_global" && world)
    && !(kind.folder === "mods" && profile.loader === "none");

  async function checkUpdates() {
    setBusy(true);
    setUpdates({});
    setUpdateStatus("Checking Modrinth for updates…");
    try {
      const found = await invoke<Record<string, ContentUpdate>>("check_content_updates", { profileId: profile.id, folder });
      setUpdates(found);
      setUpdateStatus(Object.keys(found).length ? "Updates available" : "No direct updates found.");
    } catch (cause) { setUpdateStatus(String(cause)); }
    finally { setBusy(false); }
  }

  async function applyUpdate(name: string, update: ContentUpdate) {
    if (busy || running) return;
    const note = folder === "datapacks_global" ? " Existing copies in worlds will stay unchanged." : "";
    if (!window.confirm(`Update "${name}" to ${update.label}?${note}`)) return;
    setBusy(true);
    setUpdateStatus(`Updating ${name}…`);
    try {
      await invoke("apply_content_update", { profileId: profile.id, folder, name, expectedVersion: update.id });
      setUpdates(current => Object.fromEntries(Object.entries(current).filter(([file]) => file !== name)));
      setUpdateStatus(`Updated to ${update.label}.`);
    } catch (cause) { setUpdateStatus(String(cause)); }
    finally { setBusy(false); }
  }

  return <section className="space-y-4 rounded-2xl border border-border bg-surface p-4">
    <div className="flex flex-wrap items-center justify-between gap-3">
      <h2 className="font-semibold">Installed content</h2>
      {canCheck && <button type="button" disabled={busy || running || loading || !entries.length}
        onClick={() => void checkUpdates()} className="ml-auto rounded-lg bg-elevated px-3 py-2 text-xs disabled:opacity-50">Check for updates</button>}
      <button type="button" onClick={openBrowser} className="rounded-lg bg-accent px-3 py-2 text-xs text-accent-fg">Add content</button>
    </div>
    <div className="flex flex-wrap gap-2">
      {categories.map(item => <button key={item.folder} type="button" disabled={busy} aria-pressed={kind === item}
        onClick={() => setKind(item)} className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-xs ${kind === item ? "bg-accent text-accent-fg" : "bg-elevated text-muted"}`}><RepoIcon name={item.icon} className="size-3.5" />{item.title}</button>)}
      {kind.folder === "datapacks_global" && <select disabled={busy} aria-label="World for data packs" className="rounded-lg bg-elevated px-3 py-2 text-xs" value={world} onChange={event => setWorld(event.target.value)}>
        <option value="">All-worlds packs</option>
        {worlds.map(name => <option key={name}>{name}</option>)}
      </select>}
    </div>
    {updateStatus && <p role="status" className="text-xs text-muted">{updateStatus}</p>}
    {error ? <p role="alert" className="text-sm text-muted">{error}</p> : loading ? <p role="status" className="text-sm text-muted">Loading installed content…</p>
      : entries.length === 0 ? <p className="text-sm text-muted">Nothing installed in this category.</p>
      : <ul className="divide-y divide-border">{entries.map(item => <li key={item.relative_path} className="flex min-w-0 items-center gap-3 py-3 text-sm">
          <FileArchive size={18} className="shrink-0 text-muted" />
          <span className="truncate">{item.name}</span>
          {item.name.endsWith(".disabled") && <span className="ml-auto text-xs text-muted">Disabled</span>}
          {Object.prototype.hasOwnProperty.call(updates, item.name) && <button type="button" disabled={busy || running}
            aria-label={`Update ${item.name} to ${updates[item.name].label}`} title={`Update to ${updates[item.name].label}`}
            className="ml-auto inline-grid size-8 shrink-0 place-items-center rounded-lg text-accent hover:bg-elevated disabled:opacity-50"
            onClick={() => void applyUpdate(item.name, updates[item.name])}><RepoIcon name="download" className="size-5" /></button>}
        </li>)}</ul>}
  </section>;
}
