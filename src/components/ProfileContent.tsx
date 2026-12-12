import { useEffect, useState } from "react";
import { FileArchive } from "lucide-react";
import { RepoIcon } from "./RepoIcon";
import { LauncherBridge } from "../lib/bridge";
import type { FileNode, Profile } from "../types/launcher";

const categories = [
  { title: "Mods", folder: "mods", icon: "modded" },
  { title: "Resource packs", folder: "resourcepacks", icon: "blocks" },
  { title: "Shaders", folder: "shaderpacks", icon: "core-shaders" },
  { title: "Data packs", folder: "datapacks_global", icon: "datapack" },
] as const;

export function ProfileContent({ profile, openBrowser }: { profile: Profile; openBrowser: () => void }) {
  const [kind, setKind] = useState<(typeof categories)[number]>(categories[0]);
  const [entries, setEntries] = useState<FileNode[]>([]);
  const [worlds, setWorlds] = useState<string[]>([]);
  const [world, setWorld] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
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
    void LauncherBridge.listDir(profile.id, folder).then(items => {
      if (active) setEntries(items.filter(item => !item.name.startsWith(".")));
    }).catch(cause => {
      if (active) { setEntries([]); setError(String(cause)); }
    }).finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [profile.id, folder]);

  return <section className="space-y-4 rounded-2xl border border-border bg-surface p-4">
    <div className="flex flex-wrap items-center justify-between gap-3">
      <h2 className="font-semibold">Installed content</h2>
      <button type="button" onClick={openBrowser} className="rounded-lg bg-accent px-3 py-2 text-xs text-accent-fg">Add content</button>
    </div>
    <div className="flex flex-wrap gap-2">
      {categories.map(item => <button key={item.folder} type="button" aria-pressed={kind === item}
        onClick={() => setKind(item)} className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-xs ${kind === item ? "bg-accent text-accent-fg" : "bg-elevated text-muted"}`}><RepoIcon name={item.icon} className="size-3.5" />{item.title}</button>)}
      {kind.folder === "datapacks_global" && <select aria-label="World for data packs" className="rounded-lg bg-elevated px-3 py-2 text-xs" value={world} onChange={event => setWorld(event.target.value)}>
        <option value="">All-worlds packs</option>
        {worlds.map(name => <option key={name}>{name}</option>)}
      </select>}
    </div>
    {error ? <p role="alert" className="text-sm text-muted">{error}</p> : loading ? <p role="status" className="text-sm text-muted">Loading installed content…</p>
      : entries.length === 0 ? <p className="text-sm text-muted">Nothing installed in this category.</p>
      : <ul className="divide-y divide-border">{entries.map(item => <li key={item.relative_path} className="flex min-w-0 items-center gap-3 py-3 text-sm">
          <FileArchive size={18} className="shrink-0 text-muted" />
          <span className="truncate">{item.name}</span>
          {item.name.endsWith(".disabled") && <span className="ml-auto text-xs text-muted">Disabled</span>}
        </li>)}</ul>}
  </section>;
}
