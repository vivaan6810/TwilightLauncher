import { randomId } from "../lib/randomId";
import { notifications, notify } from "../lib/notifications";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RepoIcon } from "./RepoIcon";
import { isTauriDesktop } from "../lib/bridge";
import { withStorageLock } from "../lib/lock";
import type { Profile } from "../types/launcher";
import { Select } from "./Select";

type ImportSource = { launcher: string; path: string; profile: Profile;
  isolated: boolean; shared_game_dir: string | null; shared_group: string | null };
type Shelf = { favorite?: boolean; hidden?: boolean; group?: string };
type Shelves = Record<string, Shelf>;
const key = "twilight.library.organization.v1";
const opKey = "twilight.library.organization.ops.v1";
// Per-field operation versions live beside the shelves, so Undo sees a change
// made in another window even when that change restored the same value.
// An unreadable layout is not an empty layout: the next write would put nothing
// where the user's groups, favourites and hidden instances were. The unreadable
// text is copied aside before that can happen, and the view that loads shelves is
// handed the problem once, because a loader that runs during render cannot toast.
let shelvesFault: string | null = null;

/** The layout problem to report, read once and then forgotten. */
export function takeShelvesFault(): string | null {
  const fault = shelvesFault;
  shelvesFault = null;
  return fault;
}

// Two quarantines can land in the same millisecond across windows, so the copy key
// carries a serial as well as the time: a copy that overwrites an earlier copy of a
// different value is not a copy.
let unreadableSerial = 0;
// Set when the unreadable text could not be set aside. Writing the empty result over
// it would finish the job the corruption started, so writes stop until it can.
let shelvesWriteBlocked = false;

function keepUnreadable(storageKey: string, raw: string): string {
  const copyKey = `${storageKey}.unreadable.${Date.now()}-${++unreadableSerial}`;
  try { localStorage.setItem(copyKey, raw); return copyKey; } catch { return ""; }
}

/** Writes the shelves, unless the unreadable layout is still sitting in the way. */
function writeShelves(next: Shelves) {
  if (shelvesWriteBlocked) {
    throw new Error("The library layout could not be read or set aside, so it has been left untouched.");
  }
  localStorage.setItem(key, JSON.stringify(next));
}

function reportUnreadable(storageKey: string, raw: string | null, what: string, detail = "") {
  const copy = raw ? keepUnreadable(storageKey, raw) : "";
  if (!copy) shelvesWriteBlocked = true;
  const kept = copy
    ? `the unreadable copy is kept as ${copy}`
    : "the unreadable copy could not be kept, so nothing will be saved over it";
  const sentence = `The ${what} could not be read${detail}, so nothing is grouped, favourited or hidden, and ${kept}.`;
  shelvesFault = shelvesFault ? shelvesFault + " " + sentence : sentence;
}

function loadOps(): Record<string, number> {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(opKey);
    const stored: unknown = JSON.parse(raw ?? "{}");
    if (!stored || typeof stored !== "object" || Array.isArray(stored)) {
      reportUnreadable(opKey, raw, "library undo history");
      return {};
    }
    return stored as Record<string, number>;
  } catch {
    reportUnreadable(opKey, raw, "library undo history");
    return {};
  }
}
function markOps(ids: string[], fields: (keyof Shelf)[], op: number) {
  if (shelvesWriteBlocked) return;
  const ops = loadOps();
  for (const id of ids) for (const field of fields) ops[id + ":" + field] = op;
  localStorage.setItem(opKey, JSON.stringify(ops));
}
// Shelf edits are a read-modify-write of localStorage, so two windows must not
// interleave; see `withStorageLock` for how that is done without Web Locks.
const withShelfLock = <T,>(task: () => T) => withStorageLock(key, task);
const folders = ["mods", "config", "resourcepacks", "shaderpacks", "datapacks_global", "saves"];
const button = "rounded-lg border border-border bg-surface px-3 py-1.5 text-xs hover:bg-elevated disabled:opacity-50";

// Parsed shelves are cached against the raw string, so a component that reads
// them during render (HomeScreen) does not re-parse storage on every keystroke
// or toast. Writes change the raw string, which invalidates the cache.
let shelvesCache: { raw: string | null; value: Shelves } | null = null;

export function loadShelves(): Shelves {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(key);
    if (shelvesCache && shelvesCache.raw === raw) return shelvesCache.value;
    const value: unknown = JSON.parse(raw ?? "{}");
    if (!value || typeof value !== "object" || Array.isArray(value)) {
      // Parseable but not a layout: still not something to write over.
      if (!shelvesCache || shelvesCache.raw !== raw) reportUnreadable(key, raw, "library layout");
      shelvesCache = { raw, value: {} };
      return {};
    }
    const entries = Object.entries(value);
    const usable = entries.filter(([, v]) => v && typeof v === "object");
    if (usable.length !== entries.length) {
      reportUnreadable(key, raw, "library layout",
        ` in ${entries.length - usable.length} of ${entries.length} entries`);
    }
    const shelves: Shelves = Object.fromEntries(usable);
    shelvesCache = { raw, value: shelves };
    return shelves;
  } catch {
    // Cache the empty result against this raw text: the shelf is read during
    // render, so reporting the same corruption on every render would stack
    // messages instead of informing anyone once.
    if (!shelvesCache || shelvesCache.raw !== raw) reportUnreadable(key, raw, "library layout");
    shelvesCache = { raw, value: {} };
    return {};
  }
}

export function InstanceLibrary({ profiles, refresh, children }: {
  profiles: Profile[]; refresh: () => Promise<void>;
  children: (profile: Profile) => ReactNode;
}) {
  const [shelves, setShelves] = useState(loadShelves);
  const [filter, setFilter] = useState("all");
  const [selecting, setSelecting] = useState(false);
  const [selection, setSelection] = useState<string[]>([]);
  const [group, setGroup] = useState("");
  const [sources, setSources] = useState<ImportSource[] | null>(null);
  const [sourceId, setSourceId] = useState("");
  const source = sources?.find(item => item.profile.id === sourceId);
  async function scan(browse: boolean) {
    const found = await invoke<ImportSource[] | null>("scan_launchers", { browse });
    if (found) {
      setSources(found);
      setSourceId(found[0]?.profile.id ?? "");
    }
    return found && browse ? (found.length ? "Selected " + found[0].profile.name + ". Choose Copy into Twilight to import." : "No supported instance metadata in this folder.") : "";
  }
  const [exportId, setExportId] = useState("");
  const [included, setIncluded] = useState(folders.filter(f => f !== "saves"));
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  // The loader above runs before this component can say anything about it.
  useEffect(() => {
    const fault = takeShelvesFault();
    if (!fault) return;
    setMessage(fault);
    notify(fault, undefined, { persistent: true });
  }, []);
  const picker = useRef<HTMLInputElement>(null);
  const desktop = isTauriDesktop();
  const groups = [...new Set(profiles.map(p => shelves[p.id]?.group).filter((s): s is string => !!s))].sort();
  const visible = profiles.filter(p => {
    const shelf = shelves[p.id] ?? {};
    if (filter === "hidden") return shelf.hidden;
    return !shelf.hidden && (filter === "all" || (filter === "favorites" ? shelf.favorite : shelf.group === filter.slice(6)));
  });
  const exportable = visible.filter(p => !p.horizon);
  const exporting = exportable.find(p => p.id === exportId);
  const selected = visible.filter(p => selection.includes(p.id));
  const one = selected.length === 1 ? selected[0] : undefined;
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === key || event.key === null) setShelves(loadShelves());
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  async function organize(change: Shelf) {
    try {
      await withShelfLock(() => {
        const next = loadShelves();
        const fields = Object.keys(change) as (keyof Shelf)[];
        const before = selected.map(({ id }) => ({ id, shelf: next[id] ?? {} }));
        for (const p of selected) next[p.id] = { ...next[p.id], ...change };
        writeShelves(next);
        const op = Date.now();
        markOps(selected.map(p => p.id), fields, op);
        setShelves(next);
        const id = randomId();
        let used = false;
        const verb = "hidden" in change ? (change.hidden ? "Hid" : "Unhid") :
          "favorite" in change ? (change.favorite ? "Favorited" : "Unfavorited") : "Moved";
        notify(verb + " " + (one?.name ?? selected.length + " profiles"), {
          label: "Undo", run: () => withShelfLock(() => {
            if (used) return;
            const current = loadShelves();
            const ops = loadOps();
            if (before.some(p => fields.some(field => current[p.id]?.[field] !== change[field] ||
              (ops[p.id + ":" + field] ?? 0) > op))) {
              throw new Error("These profiles have changed since then. Kept the newer changes.");
            }
            for (const p of before) {
              const original = Object.fromEntries(fields.map(field => [field, p.shelf[field]]));
              current[p.id] = { ...current[p.id], ...original };
            }
            writeShelves(current);
            // Only claim the undo once the restored shelves are saved, so a
            // failed write can be retried.
            markOps(before.map(p => p.id), fields, Date.now());
            used = true;
            notifications.dismiss(id);
            window.dispatchEvent(new StorageEvent("storage", { key }));
          }),
        }, { id });
        if (filter.startsWith("group:") && !profiles.some(p => next[p.id]?.group === filter.slice(6))) setFilter("all");
        setSelection([]);
        setExportId("");
      });
    }
    catch (error) {
      setMessage(error instanceof Error && /left untouched/.test(error.message)
        ? error.message : "Could not save library organization.");
    }
  }
  async function run(action: () => Promise<string>) {
    setBusy(true); setMessage("");
    try { setMessage(await action()); }
    catch (e) { setMessage(String(e)); }
    finally { setBusy(false); }
  }
  return <>
    <div className="flex flex-wrap items-center gap-2">
      <Select label="Library view" value={filter} className={button} onChange={value => { setFilter(value); setSelection([]); setExportId(""); }}
        items={[{ value: "all", label: "All profiles" }, { value: "favorites", label: "Favorites" }, { value: "hidden", label: "Hidden" },
          ...groups.map(g => ({ value: "group:" + g, label: g }))]} />
      <button className={button} aria-pressed={selecting} onClick={() => {setSelecting(!selecting); setSelection([]); setExportId("");}}>{selecting ? "Done" : "Select profiles"}</button>
      {desktop && <><button className={`${button} inline-flex items-center gap-1.5`} disabled={busy} onClick={() => picker.current?.click()}><RepoIcon name="mrpack" className="size-3.5" />Import .mrpack</button>
        <button className={button} disabled={busy} aria-expanded={!!sources} onClick={() => {
          if (sources) setSources(null);
          else { setExportId(""); void run(() => scan(false)); }
        }}>Import from launcher</button>
        <button className={button} disabled={busy || !exportable.length} aria-expanded={!!exporting} onClick={() => {
          setSources(null);
          setExportId(exporting ? "" : one && !one.horizon ? one.id : exportable[0].id);
          setIncluded(folders.filter(f => f !== "saves"));
        }}>Export .mrpack</button>
        <input type="file" accept=".mrpack" hidden ref={picker} onChange={e => {
          const file=e.target.files?.[0]; e.target.value=""; if (!file) return;
          void run(async () => {
            if (file.size > 512 * 1024 * 1024) throw Error("Choose an archive under 512 MiB.");
            const profile=await invoke<Profile>("import_pack", new Uint8Array(await file.arrayBuffer()));
            await refresh(); return "Imported " + profile.name;
          });
        }}/></>}
    </div>
    {sources && <fieldset disabled={busy} className="space-y-3 rounded-xl border border-border bg-surface p-4 text-xs">
      <legend>Copy a Java instance</legend>
      <div className="flex flex-wrap items-center gap-2">
        {source && <Select label="Instance to copy" value={sourceId} className={button} onChange={setSourceId}
          items={sources.map(({ launcher, profile, isolated }) => ({ value: profile.id,
            label: launcher + " · " + profile.name + " · " + profile.mc_version + " · " + profile.loader
              + (isolated === false ? " · Shared folder" : " · Own folder") }))}/>}
        <button className={button} onClick={() => void run(() => scan(true))}>Choose folder</button>
        <button className={button} onClick={() => void run(() => scan(false))}>Rescan</button>
      </div>
      {source ? <>
        <p className="select-text break-all text-muted">{source.path}</p>
        {source.isolated === false && <p>This instance launches in a <strong>shared game folder</strong>{source.shared_group ? <> (<span className="select-text">{source.shared_group}</span>)</> : null} inside {source.launcher}, so its saves, config and settings live outside its own folder. Twilight copies its current mods, that shared saves/config state and settings into a new standalone profile — later changes in {source.launcher} won't be followed.</p>}
        <p>Close Minecraft first. Only import trusted mods and scripts. Twilight copies game files into a new profile and leaves the original untouched.</p>
        <button className={button} onClick={() => void run(async () => {
          setSources(sources.filter(item => item !== source));
          setSourceId(sources.find(item => item !== source)?.profile.id ?? "");
          const profile = await invoke<Profile>("copy_launcher_profile", { id: sourceId });
          setSources(null);
          await refresh();
          return "Imported " + profile.name;
        })}>Copy into Twilight</button>
      </> : <p>No supported instances found. Close the other launcher and choose its data folder (OneClient, Modrinth, Prism, CurseForge, GDLauncher or Minecraft).</p>}
    </fieldset>}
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
      })}>Duplicate</button></>}
    </fieldset>}
    {exporting && <fieldset disabled={busy} className="flex flex-wrap items-center gap-3 rounded-xl bg-surface p-3 text-xs">
      <legend>Export Java profile</legend>
      <Select label="Profile to export" className={button} value={exportId} onChange={setExportId}
        items={exportable.map(p => ({ value: p.id, label: p.name }))}/>
      <p className="w-full text-muted">Twilight checks file hashes with Modrinth. Other selected files are bundled directly. Review private settings and permissions before sharing.</p>
      {folders.map(f => <label key={f}><input type="checkbox" checked={included.includes(f)} onChange={e => setIncluded(e.target.checked ? [...included,f] : included.filter(v => v!==f))}/> {f}</label>)}
      <button className={button} onClick={() => void run(async () => {
        const path=await invoke<string>("export_pack",{profileId:exporting.id,folders:included}); setExportId(""); return "Exported to " + path;
      })}><RepoIcon name="package-open" className="size-3.5" />Save pack</button>
    </fieldset>}
    {message && <p role="status" className="select-text break-all text-xs">{message}</p>}
    {visible.length === 0 ? <p className="text-sm text-muted">No profiles in this view.</p> :
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">{visible.map(p =>
        <div key={p.id}>{selecting && <label className="mb-1 flex items-center gap-2 text-xs"><input type="checkbox" checked={selection.includes(p.id)}
          onChange={e => {setExportId(""); setSelection(e.target.checked ? [...selection,p.id] : selection.filter(id => id !== p.id));}}/>Select {p.name}</label>}{children(p)}</div>
      )}</div>}
  </>;
}
