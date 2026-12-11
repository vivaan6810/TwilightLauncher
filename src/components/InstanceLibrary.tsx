import { useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";
import type { Profile } from "../types/launcher";

type Shelf = { favorite?: boolean; hidden?: boolean; group?: string };
type Shelves = Record<string, Shelf>;
type World = { profile: string; name: string; modified: number };
const key = "twilight.library.organization.v1";
const folders = ["mods", "config", "resourcepacks", "shaderpacks", "datapacks_global", "saves"];
const button = "rounded-lg border border-border bg-surface px-3 py-1.5 text-xs hover:bg-elevated disabled:opacity-50";

function loadShelves(): Shelves {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) ?? "{}");
    return value && typeof value === "object" && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).filter(([, v]) => v && typeof v === "object")) : {};
  } catch { return {}; }
}

export function InstanceLibrary({ profiles, refresh, play, children }: {
  profiles: Profile[]; refresh: () => Promise<void>;
  play: (profile: Profile, world?: string) => void;
  children: (profile: Profile) => ReactNode;
}) {
  const [shelves, setShelves] = useState(loadShelves);
  const [filter, setFilter] = useState("all");
  const [selecting, setSelecting] = useState(false);
  const [selection, setSelection] = useState<string[]>([]);
  const [group, setGroup] = useState("");
  const [exporting, setExporting] = useState(false);
  const [included, setIncluded] = useState(folders.filter(f => f !== "saves"));
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [worlds, setWorlds] = useState<World[]>([]);
  const picker = useRef<HTMLInputElement>(null);
  const desktop = isTauriDesktop();
  useEffect(() => {
    let current = true;
    if (desktop) void invoke<World[]>("recent_worlds").then(v => { if (current) setWorlds(v); })
      .catch(e => { if (current) setMessage(String(e)); });
    return () => { current = false; };
  }, [profiles, desktop]);

  const groups = [...new Set(profiles.map(p => shelves[p.id]?.group).filter((s): s is string => !!s))].sort();
  const visible = profiles.filter(p => {
    const shelf = shelves[p.id] ?? {};
    if (filter === "hidden") return shelf.hidden;
    return !shelf.hidden && (filter === "all" || (filter === "favorites" ? shelf.favorite : shelf.group === filter.slice(6)));
  });
  const selected = visible.filter(p => selection.includes(p.id));
  const one = selected.length === 1 ? selected[0] : undefined;
  const recent = profiles.filter(p => p.last_played && !shelves[p.id]?.hidden)
    .map(profile => ({ profile, world: undefined as string | undefined, time: Date.parse(profile.last_played!) }));
  for (const item of worlds) {
    const profile = profiles.find(p => p.id === item.profile);
    if (profile && !shelves[profile.id]?.hidden) recent.push({ profile, world: item.name, time: item.modified * 1000 });
  }
  recent.sort((a,b) => b.time - a.time);
  const continueWorld = recent.find(item => item.world !== undefined);
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === key || event.key === null) setShelves(loadShelves());
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  async function organize(change: Shelf) {
    try {
      await navigator.locks.request(key, () => {
        const next = loadShelves();
        for (const p of selected) next[p.id] = { ...next[p.id], ...change };
        localStorage.setItem(key, JSON.stringify(next));
        setShelves(next);
        if (filter.startsWith("group:") && !profiles.some(p => next[p.id]?.group === filter.slice(6))) setFilter("all");
        setSelection([]);
        setExporting(false);
      });
    }
    catch { setMessage("Could not save library organization."); }
  }
  async function run(action: () => Promise<string>) {
    setBusy(true); setMessage("");
    try { setMessage(await action()); }
    catch (e) { setMessage(String(e)); }
    finally { setBusy(false); }
  }
  return <>
    {recent.length > 0 && <section><h2 className="mb-2 text-sm font-semibold">Jump back in</h2>
      <div className="flex flex-wrap gap-2">
        {continueWorld && <button type="button" className="rounded-lg bg-accent px-3 py-1.5 text-xs font-semibold text-accent-fg"
          onClick={() => play(continueWorld.profile, continueWorld.world)}>
          Continue · {continueWorld.world} <span className="opacity-75">({continueWorld.profile.name})</span>
        </button>}
        {recent.filter(item => item !== continueWorld).slice(0, 4).map(({profile, world}) =>
        <button key={JSON.stringify([profile.id, world])} className={button} onClick={() => play(profile, world)}>
          {world ? world + " · " + profile.name : profile.name}
        </button>)}</div></section>}
    <div className="flex flex-wrap items-center gap-2">
      <select aria-label="Library view" value={filter} className={button} onChange={e => {setFilter(e.target.value); setSelection([]); setExporting(false);}}>
        <option value="all">All profiles</option><option value="favorites">Favorites</option><option value="hidden">Hidden</option>
        {groups.map(g => <option key={g} value={"group:"+g}>{g}</option>)}
      </select>
      <button className={button} aria-pressed={selecting} onClick={() => {setSelecting(!selecting); setSelection([]); setExporting(false);}}>{selecting ? "Done" : "Select profiles"}</button>
      {desktop && <><button className={button} disabled={busy} onClick={() => picker.current?.click()}>Import .mrpack</button>
        <input type="file" accept=".mrpack" hidden ref={picker} onChange={e => {
          const file=e.target.files?.[0]; e.target.value=""; if (!file) return;
          void run(async () => {
            if (file.size > 512 * 1024 * 1024) throw Error("Choose an archive under 512 MiB.");
            const profile=await invoke<Profile>("import_pack", new Uint8Array(await file.arrayBuffer()));
            await refresh(); return "Imported " + profile.name;
          });
        }}/></>}
    </div>
    {selecting && <fieldset disabled={busy} className="flex flex-wrap items-center gap-2">
      <button className={button} onClick={() => setSelection(visible.map(p => p.id))}>Select all</button>
      {selected.length > 0 && <>
        <button className={button} onClick={() => organize({favorite: !selected.every(p => shelves[p.id]?.favorite)})}>{selected.every(p => shelves[p.id]?.favorite) ? "Remove favorite" : "Favorite"}</button>
        <button className={button} onClick={() => organize({hidden: filter !== "hidden"})}>{filter === "hidden" ? "Unhide" : "Hide"}</button>
        <input value={group} onChange={e => setGroup(e.target.value)} placeholder="Group name" aria-label="Group name" className={button} list="library-groups" maxLength={80}/>
        <datalist id="library-groups">{groups.map(g => <option key={g} value={g}/>)}</datalist>
        <button className={button} disabled={!group.trim()} onClick={() => organize({group:group.trim()})}>Move to group</button>
        <button className={button} onClick={() => organize({group:undefined})}>Ungroup</button>
      </>}
      {one && desktop && <><button className={button} onClick={() => void run(async () => {
        const p=await invoke<Profile>("duplicate_profile", {profileId:one.id}); await refresh(); return "Created " + p.name;
      })}>Duplicate</button>{!one.horizon && <button className={button} onClick={() => setExporting(!exporting)}>Export .mrpack</button>}</>}
    </fieldset>}
    {exporting && one && <fieldset disabled={busy} className="flex flex-wrap items-center gap-3 rounded-xl bg-surface p-3 text-xs">
      <legend>Include folders from {one.name}</legend>
      {folders.map(f => <label key={f}><input type="checkbox" checked={included.includes(f)} onChange={e => setIncluded(e.target.checked ? [...included,f] : included.filter(v => v!==f))}/> {f}</label>)}
      <button className={button} onClick={() => void run(async () => {
        const path=await invoke<string>("export_pack",{profileId:one.id,folders:included}); setExporting(false); return "Exported to " + path;
      })}>Save pack</button>
    </fieldset>}
    {message && <p role="status" className="select-text break-all text-xs">{message}</p>}
    {visible.length === 0 ? <p className="text-sm text-muted">No profiles in this view.</p> :
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">{visible.map(p =>
        <div key={p.id}>{selecting && <label className="mb-1 flex items-center gap-2 text-xs"><input type="checkbox" checked={selection.includes(p.id)}
          onChange={e => {setExporting(false); setSelection(e.target.checked ? [...selection,p.id] : selection.filter(id => id !== p.id));}}/>Select {p.name}</label>}{children(p)}</div>
      )}</div>}
  </>;
}
