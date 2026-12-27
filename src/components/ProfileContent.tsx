import { ModTools } from "./ModTools";
import type { ModReport } from "../lib/modTrials";
import { beginActivity } from "../lib/notifications";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { LinkedPackControl } from "./InstanceTools";
import { RepoIcon } from "./RepoIcon";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";
import { Select } from "./Select";
import type { FileNode, Profile } from "../types/launcher";

const categories = [
  { title: "Mods", folder: "mods", icon: "modded" },
  { title: "Resource packs", folder: "resourcepacks", icon: "blocks" },
  { title: "Shaders", folder: "shaderpacks", icon: "core-shaders" },
  { title: "Data packs", folder: "datapacks_global", icon: "datapack" },
] as const;

type Choice = { id: string; label: string; channel: string; hash: string };
type Row = { title: string; icon: string | null; version: string; update: Choice | null };
type Rows = Record<string, Row>;
// Reuse a recent match only for an unchanged inventory in this profile and world.
const recent = new Map<string, { rows: Rows; fingerprint: string; at: number }>();
function remember(key: string, rows: Rows, fingerprint: string) {
  recent.delete(key);
  recent.set(key, { rows, fingerprint, at: Date.now() });
  if (recent.size > 12) recent.delete(recent.keys().next().value!);
}
type Target = Choice & { name: string };
type Props = {
  profile: Profile;
  openBrowser: () => void;
  running: boolean;
  changed: (profiles: Profile[], selected: Profile) => void;
  notify: (message: string) => void;
};
const button = "rounded-lg bg-elevated px-3 py-2 text-xs hover:text-accent disabled:opacity-50";
const icon = "inline-grid size-8 place-items-center rounded-lg text-muted hover:bg-elevated hover:text-accent disabled:opacity-40";
const grid = "grid grid-cols-[1rem_minmax(0,1fr)_auto] items-center gap-x-3 px-2 sm:grid-cols-[1rem_minmax(0,1fr)_minmax(0,0.85fr)_11rem]";
const disabled = (name: string) => name.endsWith(".disabled");

export function ProfileContent({ profile, openBrowser, running, changed, notify }: Props) {
  const available = profile.loader === "none" ? categories.filter(c => c.folder === "resourcepacks" || c.folder === "datapacks_global") : categories;
  const [kind, setKind] = useState<(typeof categories)[number]>(available[0]);
  const [report, setReport] = useState<ModReport>();
  const [scanError, setScanError] = useState("");
  const [entries, setEntries] = useState<FileNode[]>([]);
  const [worlds, setWorlds] = useState<string[]>([]);
  const [world, setWorld] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [rows, setRows] = useState<Rows>({});
  const revision = useRef(0);
  const [status, setStatus] = useState("");
  const [busy, setBusy] = useState(false);
  const [selected, select] = useState<string[]>([]);
  const [details, showDetails] = useState("");
  const [picker, setPicker] = useState<{name: string; versions: Choice[]} | null>(null);
  const [pending, setPending] = useState<{ title: string; message: string; confirm: () => void } | null>(null);
  const desktop = isTauriDesktop();
  const folder = kind.folder === "datapacks_global" && world ? `saves/${world}/datapacks` : kind.folder;
  const args = { profileId: profile.id, folder };
  const locked = busy || running || loading || !!pending;
  const online = desktop && !(kind.folder === "mods" && profile.loader === "none");
  const manageable = (item: FileNode) => !item.is_dir && (kind.folder === "mods"
    ? /\.jar(\.disabled)?$/i : /\.zip(\.disabled)?$/i).test(item.name);
  const names = entries.filter(manageable).map(item => item.name);
  const updates = names.flatMap(name => rows[name]?.update ? [{...rows[name].update!, name}] : []);

  useEffect(() => {
    if (kind.folder !== "datapacks_global") return;
    let active = true;
    void LauncherBridge.listProfileWorlds(profile.id).then(items => { if (active) setWorlds(items); })
      .catch(cause => { if (active) setError(String(cause)); });
    return () => { active = false; };
  }, [profile.id, kind]);

  async function read() {
    return (await LauncherBridge.listDir(profile.id, folder)).filter(item => !item.name.startsWith("."));
  }

  async function inspect(items: FileNode[], id: number) {
    setReport(undefined);
    setScanError("");
    if (!desktop || running || folder !== "mods" || !items.some(f => manageable(f) && !disabled(f.name))) return;
    try {
      const next = await invoke<ModReport>("inspect_mods", {profileId: profile.id});
      if (id === revision.current) setReport(next);
    } catch (e) {
      if (id === revision.current) setScanError(String(e));
    }
  }

  function inventoryKey(items: FileNode[]) {
    return JSON.stringify([profile.id, profile.loader, profile.mc_version, folder,
      items.filter(manageable).map(f => [f.name, f.size_bytes, f.modified_at])]);
  }

  // Rows are only shown once they are proven to describe the files on disk.
  const stale = () => new Error("Content changed while checking Modrinth. Try again.");
  async function identify(items: FileNode[], id: number, manual = false) {
    const key = inventoryKey(items);
    const cached = recent.get(key);
    if (!manual && cached && Date.now() - cached.at < 60000) {
      // Verify before showing: a failed lookup must not leave update choices
      // on screen for files that were replaced.
      const fingerprint = await invoke<string>("content_fingerprint", args).catch(() => null);
      if (id !== revision.current) throw stale();
      if (fingerprint === cached.fingerprint) {
        setRows(cached.rows);
        return cached.rows;
      }
      // The files changed, so the cached choices no longer apply. Drop them
      // before refreshing so a failed refresh cannot leave them actionable.
      setRows({});
    }
    const result = await invoke<{ rows: Rows; fingerprint: string }>("check_content_updates", args);
    if (id !== revision.current) throw stale();
    // The profile, folder or files may have changed while the lookup ran.
    // Require a successful read and unchanged contents before showing rows.
    const current = await read();
    const fingerprint = await invoke<string>("content_fingerprint", args);
    if (id !== revision.current) throw stale();
    if (inventoryKey(current) !== key || fingerprint !== result.fingerprint) throw stale();
    remember(key, result.rows, result.fingerprint);
    setRows(result.rows);
    return result.rows;
  }

  useEffect(() => {
    const id = ++revision.current;
    setLoading(true);
    setError("");
    setEntries([]);
    setReport(undefined);
    setScanError("");
    setRows({});
    setStatus("");
    select([]);
    showDetails("");
    setPicker(null);
    // Keep local files accessible when Modrinth is slow or unreachable.
    let fallback: number | undefined;
    void read().then(async items => {
      if (id !== revision.current) return;
      await inspect(items, id);
      if (id !== revision.current) return;
      setEntries(items);
      fallback = window.setTimeout(() => {
        if (id === revision.current) setLoading(false);
      }, 600);
      if (!desktop || !online || !items.some(manageable)) return;
      if (running) {
        setRows(recent.get(inventoryKey(items))?.rows ?? {});
        return;
      }
      await identify(items, id).catch(cause => {
        if (id === revision.current) setError("Could not check Modrinth for updates. Local files are still available. " + String(cause));
      });
    }).catch(cause => { if (id === revision.current) setError(String(cause)); })
      .finally(() => {
        clearTimeout(fallback);
        if (id === revision.current) setLoading(false);
      });
    return () => { revision.current++; clearTimeout(fallback); };
  }, [profile.id, profile.loader, profile.mc_version, folder, running, online]);

  async function run(label: string, action: () => Promise<string>, task?: string) {
    if (busy || running) return;
    setBusy(true);
    setError("");
    setStatus(label);
    setPicker(null);
    const finish = task && beginActivity(task);
    try {
      const result = await action();
      setStatus(result);
      if (task) notify(profile.name + " · " + result);
    } catch (cause) {
      setStatus("");
      setError(String(cause));
      if (task) notify(profile.name + " · " + String(cause));
    } finally {
      if (finish) finish();
      setBusy(false);
    }
  }

  async function check(items = entries) {
    const result = await identify(items, ++revision.current, true);
    const count = Object.values(result).filter(item => item.update).length;
    return `${Object.keys(result).length} of ${items.filter(manageable).length} recognized by Modrinth · ${count} available update${count === 1 ? "" : "s"}`;
  }

  function choose(name: string) {
    void run("Finding compatible versions…", async () => {
      const versions = await invoke<Choice[]>("content_versions", { ...args, name });
      if (!versions.length) return "No other compatible versions found.";
      setPicker({ name, versions });
      return "";
    });
  }

  function update(targets: Target[]) {
    const scope = folder.startsWith("saves/") ? `Only “${world}” will change.`
      : folder === "datapacks_global" ? "Existing world copies will stay unchanged." : "";
    setPending({
      title: targets.length === 1 ? `Change ${targets[0].name} to ${targets[0].label}?` : `Update ${targets.length} files in ${kind.title}?`,
      message: `Required dependencies may also be installed or changed. ${scope}`,
      confirm: () => void run("Resolving dependencies and verifying downloads…", async () => {
        const selections = targets.map(({ id, hash, name }) => ({ id, hash, name }));
        const count = await invoke<number>("apply_content_updates", { ...args, selections });
        setRows({});
        select([]);
        const items = await read();
        setEntries(items);
        await inspect(items, revision.current);
        const done = `Updated ${count} file${count === 1 ? "" : "s"}.`;
        try { await check(items); return done; }
        catch { return done + " Check again to refresh version details."; }
      }, "Updating " + kind.title + " · " + profile.name),
    });
  }

  function edit(action: "enable" | "disable" | "remove", files: string[]) {
    const apply = () => void run("Changing files…", async () => {
      await invoke("edit_content", { ...args, action, names: files });
      const id = ++revision.current;
      select([]);
      showDetails("");
      const items = await read();
      setEntries(items);
      await inspect(items, id);
      if (online && !Object.keys(rows).length && items.some(manageable))
        void identify(items, id).catch(cause => {
          if (id === revision.current) setError("Could not check Modrinth for updates. Local files are still available. " + String(cause));
        });
      setRows(previous => {
        const next = { ...previous };
        for (const name of files) {
          if (action !== "remove" && previous[name]) {
            next[disabled(name) ? name.slice(0, -9) : name + ".disabled"] = previous[name];
          }
          delete next[name];
        }
        return next;
      });
      return "";
    });
    if (action !== "remove") return apply();
    setPending({ title: `Delete ${files.length === 1 ? files[0] : files.length + " files"}?`,
      message: "This permanently deletes the selected files. Projects that depend on them may stop working.", confirm: apply });
  }

  return <section className="min-w-0 space-y-4 rounded-2xl border border-border bg-surface p-4">
    <div className="flex flex-wrap items-center gap-2">
      <h2 className="mr-auto font-semibold">Installed content</h2>
      {online && <>
        <button disabled={locked || !names.length} className={button}
          onClick={() => void run("Checking Modrinth…", check)}>Check for updates</button>
        <button disabled={locked || !updates.length} className={button} title="Update all available files in this category"
          onClick={() => update(updates)}>Update All{updates.length ? ` (${updates.length})` : ""}</button>
      </>}
      <button disabled={busy || !!pending} onClick={openBrowser} className="rounded-lg bg-accent px-3 py-2 text-xs text-accent-fg">Add content</button>
    </div>
    {desktop && profile.linked_modpack_id && <div className="space-y-2 border-b border-border pb-3">
      <p className="text-xs text-muted">Changing individual files customizes this linked pack and may affect compatibility.</p>
      <LinkedPackControl profile={profile} changed={changed} notify={notify} running={locked} />
    </div>}
    <div className="flex flex-wrap gap-2">
      {available.map(item => <button key={item.folder} disabled={busy || !!pending} aria-pressed={kind === item}
        onClick={() => setKind(item)} className={`rounded-lg px-3 py-2 text-xs ${kind === item ? "bg-accent text-accent-fg" : "bg-elevated text-muted"}`}>{item.title}</button>)}
      {kind.folder === "datapacks_global" && <Select disabled={busy || !!pending} label="World for data packs" className={button} value={world} onChange={setWorld}
        items={[{ value: "", label: "All-worlds packs" }, ...worlds.map(name => ({ value: name, label: name }))]} />}
    </div>
    {folder === "mods" && report && !!report.mods.length && <ModTools id={profile.id} report={report} locked={locked}
      disable={file => edit("disable", [file])} />}
    {scanError && <p className="text-xs text-amber-400">Mod inspection unavailable · {scanError}</p>}
    {status && <p role="status" className="text-xs text-muted">{status}</p>}
    {error && <p role="alert" className="break-words text-sm text-red-400">{error}</p>}
    {pending && <div role="alertdialog" aria-label={pending.title} className="space-y-2 rounded-xl border border-border p-3 text-sm">
      <p className="break-all font-medium">{pending.title}</p>
      <p className="text-xs text-muted">{pending.message}</p>
      <div className="flex gap-2"><button autoFocus className={button} onClick={() => setPending(null)}>Cancel</button>
        <button className={button} disabled={running} onClick={() => { setPending(null); pending.confirm(); }}>Confirm</button></div>
    </div>}
    {!!selected.length && !pending && <div className="flex flex-wrap items-center gap-2 text-xs">
      {selected.length} selected
      <button className={button} disabled={locked || !selected.some(disabled)} onClick={() => edit("enable", selected.filter(disabled))}>Enable</button>
      <button className={button} disabled={locked || selected.every(disabled)} onClick={() => edit("disable", selected.filter(n => !disabled(n)))}>Disable</button>
      <button className={button} disabled={locked} onClick={() => edit("remove", selected)}>Delete</button>
      <button className={button} onClick={() => select([])}>Clear</button>
    </div>}
    {loading ? <p role="status" className="text-sm text-muted">Loading files…</p>
      : !entries.length ? !error && <p className="text-sm text-muted">Nothing installed in this category.</p>
      : <div className="divide-y divide-border overflow-hidden rounded-xl border border-border text-sm">
        <div className={grid + " bg-elevated py-2 text-xs font-medium text-muted"}>
          <input type="checkbox" aria-label="Select all files" disabled={!desktop || locked || !names.length}
            checked={!!names.length && selected.length === names.length} onChange={e => select(e.target.checked ? names : [])} />
          <span>Project</span><span className="hidden sm:block">Version</span><span className="text-right">Actions</span>
        </div>
        {entries.map(item => {
          const name = item.name;
          const row = rows[name];
          const off = disabled(name);
          const available = manageable(item) && desktop;
          const change = row?.update;
          return <div key={name}>
            <div className={grid + " py-3 hover:bg-elevated/40"}>
              <input type="checkbox" aria-label={`Select ${name}`} disabled={!available || locked} checked={selected.includes(name)}
                onChange={e => select(e.target.checked ? [...selected, name] : selected.filter(n => n !== name))} />
              <div className={`flex min-w-0 items-center gap-2 ${off ? "opacity-60" : ""}`}>
                {row?.icon ? <img src={row.icon} loading="lazy" alt="" className="size-9 rounded-lg" />
                  : <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-elevated"><RepoIcon name={kind.icon} className="size-5" /></span>}
                <div className="min-w-0"><p className="truncate font-medium" title={row?.title ?? name}>{row?.title ?? name}</p>
                  {off && <p className="text-xs text-muted">Disabled</p>}
                  {row && <p className="truncate text-xs text-muted sm:hidden">{row.version}</p>}
                </div>
              </div>
              <div className="hidden min-w-0 sm:block">
                <p className="truncate">{row?.version ?? "—"}{change && <span className="text-accent"> → {change.label}</span>}</p>
                {row && <p className="truncate text-xs text-muted" title={name}>{name}</p>}
              </div>
              <div className="flex items-center justify-end gap-1">
                {change && <button disabled={locked} className={icon + " text-accent"} title={`Update to ${change.label}`} aria-label={`Update ${name}`}
                  onClick={() => update([{ ...change, name }])}><RepoIcon name="download" className="size-5" /></button>}
                {available && <>
                  {online && <button className={icon} disabled={locked} title="Change version" aria-label={`Change version of ${name}`}
                    onClick={() => choose(name)}><RepoIcon name="arrow-left-right" className="size-4" /></button>}
                  <button role="switch" aria-checked={!off} aria-label={`Enable ${name}`} title={off ? "Enable" : "Disable"}
                    className={`flex h-5 w-10 items-center rounded-full p-0.5 disabled:opacity-50 ${off ? "bg-muted" : "bg-accent"}`}
                    disabled={locked} onClick={() => edit(off ? "enable" : "disable", [name])}>
                    <span className={`size-4 rounded-full bg-surface motion-safe:transition-transform ${off ? "" : "translate-x-5"}`} />
                  </button>
                  <button className={icon + " hover:text-red-400"} disabled={locked} title="Delete" aria-label={`Delete ${name}`}
                    onClick={() => edit("remove", [name])}><RepoIcon name="trash" className="size-4" /></button>
                </>}
                <button className={icon} title="File details" aria-expanded={details === name} aria-label={`File details for ${name}`}
                  onClick={() => showDetails(details === name ? "" : name)}><RepoIcon name="more-vertical" className="size-4" /></button>
              </div>
            </div>
            {details === name && <p className="break-all px-3 pb-3 text-xs text-muted">{item.relative_path} · {(item.size_bytes / 1024).toFixed(1)} KiB</p>}
            {picker?.name === name && !pending && <div className="flex flex-wrap items-center gap-2 px-3 pb-3">
              <Select autoFocus label="Compatible version" className={button + " min-w-0 max-w-full"} value="" disabled={locked}
                onChange={id => { const choice = picker.versions.find(v => v.id === id); if (choice) update([{ ...choice, name }]); }}
                items={[{ value: "", label: "Change version…", disabled: true },
                  ...picker.versions.map(v => ({ value: v.id, label: `${v.label} · ${v.channel}` }))]} />
              <button className={button} onClick={() => setPicker(null)}>Cancel</button>
            </div>}
          </div>;
        })}
      </div>}
  </section>;
}
