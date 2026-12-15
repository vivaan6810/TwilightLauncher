import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Profile } from "../types/launcher";
import { isTauriDesktop } from "../lib/bridge";
import { SquishSwitch } from "./SquishSwitch";
import { HorizonMods, ModIcon, type Hit, type CatalogueAction } from "./HorizonMods";

type Setup = { signed_in: boolean; prepared: boolean; release: string | null };
type Release = { tag: string; available_here: boolean };
type ModAction = "enable" | "disable" | "uninstall";
type InstalledPack = {
  mod_type?: string; mod_status?: string; switchable?: boolean;
  icon?: string; project: string; source: string; title: string; kind: string; file: string; number?: string; version?: string; enabled?: boolean | null };
type World = { folder: string; name: string };
type WorldPack = { project?: string; file: string; enabled: boolean };
const control = "rounded-lg border border-border bg-elevated px-3 py-2 text-sm disabled:opacity-50";

function InstalledMod({ pack, nativeAllowed, change }: {
  pack: InstalledPack; nativeAllowed: boolean; change: (action: ModAction) => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const [details, setDetails] = useState(false);
  const status = pack.mod_type === "Native" && pack.enabled && !nativeAllowed && pack.switchable
    ? "Needs permission" : pack.mod_status ?? "Checking…";
  const managed = pack.source === "horizon" && !!pack.project && !!pack.mod_status;
  return <li className="rounded-xl bg-elevated px-3 py-2">
    <div className="flex flex-wrap items-center gap-3">
      <ModIcon icon={pack.icon} title={pack.title} />
      <div className="min-w-28 flex-1">
        <div className="truncate font-semibold" title={pack.title}>{pack.title}</div>
        <div className="truncate text-xs text-muted">{[pack.number, pack.source === "horizon" ? "Horizon" : pack.source].filter(Boolean).join(" · ")}</div>
      </div>
      {pack.mod_type && <span className="rounded-full bg-surface px-2 py-1 text-xs text-muted">{pack.mod_type}</span>}
      <span className={"inline-flex items-center gap-1.5 text-xs " + (status === "Ready" ? "text-green-400" : "text-muted")}>
        <span className="size-1.5 rounded-full bg-current" />{status}
      </span>
      {managed && pack.switchable && pack.enabled != null &&
        <SquishSwitch label={pack.title} checked={pack.enabled} onChange={on => change(on ? "enable" : "disable")} />}
      {managed && !confirming && <button type="button" className="rounded-lg border border-border px-3 py-1.5 text-xs hover:text-red-400"
        aria-label={"Uninstall " + pack.title} onClick={() => setConfirming(true)}>Uninstall</button>}
      <button type="button" aria-expanded={details} aria-label={"Details for " + pack.title}
        className="rounded-lg px-2 py-1 text-lg text-muted hover:text-fg" onClick={() => setDetails(!details)}>⋮</button>
    </div>
    {details && <div className="mt-2 select-text break-all text-xs text-muted">{pack.project} · {pack.file}</div>}
    {managed && confirming && <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-border pt-3">
      <span className="mr-auto">Uninstall {pack.title} from this instance?</span>
      <button type="button" className={control} onClick={() => setConfirming(false)}>Cancel</button>
      <button type="button" className={control + " text-red-400"} onClick={() => {
        setConfirming(false);
        change("uninstall");
      }}>Confirm uninstall</button>
    </div>}
  </li>;
}

// Tabs remount the panel while the helper still holds its profile reservation.
const profileQueues = new Map<string, Promise<void>>();
// Queued Horizon work per profile, kept outside the component: a panel that is
// reopened while the previous one's request is still queued must stay locked.
const profileDepth = new Map<string, number>();
const depthListeners = new Set<() => void>();

function setDepth(profileId: string, delta: number) {
  const next = (profileDepth.get(profileId) ?? 0) + delta;
  if (next > 0) profileDepth.set(profileId, next);
  else profileDepth.delete(profileId);
  for (const listener of depthListeners) listener();
}

const drainListeners = new Map<string, Set<() => void>>();

function onDrain(profileId: string, listener: () => void) {
  const set = drainListeners.get(profileId) ?? new Set();
  set.add(listener);
  drainListeners.set(profileId, set);
  return () => {
    set.delete(listener);
    if (!set.size) drainListeners.delete(profileId);
  };
}

function subscribeDepth(listener: () => void) {
  depthListeners.add(listener);
  return () => { depthListeners.delete(listener); };
}

function enqueue(profileId: string, work: () => Promise<unknown>) {
  const previous = profileQueues.get(profileId) ?? Promise.resolve();
  setDepth(profileId, 1);
  const result = previous.then(work);
  const cleanup = () => {
    setDepth(profileId, -1);
    if (profileQueues.get(profileId) === tail) profileQueues.delete(profileId);
    if (!profileDepth.get(profileId)) for (const listener of drainListeners.get(profileId) ?? []) listener();
  };
  const tail = result.then(cleanup, cleanup);
  profileQueues.set(profileId, tail);
  return result;
}

export function HorizonPanel({ profile, content, visible, showInstalled = false, running, accountSignal, save }: {
  profile: Profile; content: boolean; visible: boolean; showInstalled?: boolean; running: boolean; accountSignal: string; save: (p: Profile) => Promise<void>;
}) {
  const [busy, setBusy] = useState("");
  const [setup, setSetup] = useState<Setup | null>(null);
  const [retry, setRetry] = useState<(() => void) | null>(null);
  const [mutationError, setMutationError] = useState("");
  const [message, setMessage] = useState("");
  const [logLines, setLogLines] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("mod");
  const [hits, setHits] = useState<Hit[]>([]);
  const [actions, setActions] = useState(new Map<string, CatalogueAction>());
  const [installed, setInstalled] = useState<InstalledPack[]>([]);
  const [worlds, setWorlds] = useState<World[]>([]);
  const [world, setWorld] = useState("");
  const [worldPacks, setWorldPacks] = useState<WorldPack[]>([]);
  const [versions, setVersions] = useState<Release[]>([]);
  const [draft, setDraft] = useState<string | null>(null);
  const version = draft ?? setup?.release ?? "latest";
  const [searchSerial, setSearchSerial] = useState(0);
  // ProfileWorkspace keys this panel by profile. Keep only the last search and list.
  const catalogue = useRef<{ query: string; rows: Hit[]; expires: number }>();
  const mods = useRef<{ rows: InstalledPack[]; expires: number }>();
  const checks = useRef(new Map<string, { action: CatalogueAction; expires: number; version?: string }>());
  const [submitted, setSubmitted] = useState("");
  const generation = useRef(0);
  function invalidateMods() {
    generation.current++;
    mods.current = undefined;
    checks.current.clear();
  }
  const desktop = isTauriDesktop();
  const installedWorld = kind === "datapack" ? world : "";

  function request<T>(action: string, value = "", category = "", targetWorld?: string) {
    const output = new Channel<string>();
    output.onmessage = line => setLogLines(lines => [...lines.slice(-199), line.slice(-4096)]);
    return invoke<T>("horizon_action", { profileId: profile.id, action, value, kind: category, world: targetWorld, output });
  }
  useEffect(() => { setMutationError(""); }, [showInstalled, kind, visible, content]);

  function changeMod(pack: InstalledPack, action: ModAction) {
    if (running || busy || waiting) return;
    const label = { enable: "Enabling", disable: "Disabling", uninstall: "Uninstalling" }[action];
    void run(label + " " + pack.title, async () => {
      setMutationError("");
      try {
        await request(action, pack.project, "mod");
      } catch (err) {
        setMutationError(pack.title + " — " + String(err));
      } finally {
        invalidateMods();
        setInstalled([]);
        setSearchSerial(n => n + 1);
      }
    }, "");
  }
  function applyContent(hit: Hit, action: CatalogueAction) {
    if (running || busy || waiting) return;
    if (action === "Retry status") {
      invalidateMods();
      setSearchSerial(n => n + 1);
      return;
    }
    if (action === "Retry") {
      void run("Checking " + hit.title, async () => {
        const update = await request<boolean>("check_update", hit.id, kind);
        const status = update ? "Update" : "Installed";
        if (kind === "mod") {
          const version = mods.current?.rows.find(p => p.source === "horizon" && p.project === hit.id)?.version;
          checks.current.set(hit.id, { action: status, version, expires: Date.now() + 600_000 });
        }
        setActions(current => new Map(current).set(hit.id, status));
      }, "");
      return;
    }
    const update = action === "Update";
    void run((update ? "Updating " : "Installing ") + hit.title, async () => {
      setMutationError("");
      try {
        await request(update ? "update" : "install", hit.id, kind, kind === "datapack" ? world : undefined);
      } catch (err) {
        // A partial write is possible. Recheck before offering any further mutation.
        setMutationError(hit.title + " — " + String(err));
      } finally {
        invalidateMods();
        setActions(new Map());
        setSearchSerial(n => n + 1);
      }
    }, "");
  }
  async function loadReleases() {
    const available = (await request<Release[]>("versions")).filter(release => release.available_here);
    setVersions(available);
  }
  async function loadSetup() {
    const status = await request<Setup>("setup");
    setSetup(status);
  }
  // Only the newest run may report progress. A tab switch starts a setup check
  // behind an install, and the install used to finish by clearing the busy state
  // of the later check, re-enabling the buttons while a mutation was still queued.
  const currentRun = useRef(0);
  const inFlight = useRef(0);
  // Set when the setup check had to step aside for a running operation, so the
  // panel still refreshes its setup status once that operation finishes.
  const setupStale = useRef(false);
  const queued = useSyncExternalStore(subscribeDepth, () => profileDepth.get(profile.id) ?? 0);
  // Work that outlived a previous mount: this panel has no label for it, but its
  // controls must stay locked until the queue drains.
  const waiting = queued > 0 && !busy;
  async function run(label: string, work: () => Promise<unknown>, success: string) {
    const token = ++currentRun.current;
    const mine = () => token === currentRun.current;
    inFlight.current++;
    setLogLines([]);
    setRetry(null);
    setBusy(label); setMessage(label);
    try { await enqueue(profile.id, work); if (mine()) setMessage(success); return true; }
    catch (err) {
      if (mine()) {
        setMessage(String(err));
        setRetry(() => () => void run(label, work, success));
      }
      return false;
    }
    finally {
      inFlight.current--;
      if (mine()) {
        setBusy("");
        if (setupStale.current) {
          setupStale.current = false;
          void loadSetup().catch(() => {});
        }
      }
    }
  }
  useEffect(() => {
    // Do not replace the progress of an operation that is already running.
    if (!desktop || !visible || content || running) return;
    if (inFlight.current) { setupStale.current = true; return; }
    void run("Checking Rust Edition setup…", loadSetup, "");
  }, [desktop, visible, content, running, profile.id, accountSignal]);
  // A setup check that stepped aside for queued work runs once that queue is empty.
  useEffect(() => onDrain(profile.id, () => {
    if (!setupStale.current) return;
    setupStale.current = false;
    if (!visible || content || running) return;
    void run("Checking Rust Edition setup…", loadSetup, "");
  }), [profile.id, visible, content, running]);
  useEffect(() => {
    if (running) { invalidateMods(); catalogue.current = undefined; return; }
    if (!visible || !content || !desktop) return;
    let active = true;
    // A tab switch can reuse an in-flight list. A refresh or install must discard it.
    const revision = generation.current;
    const isMod = kind === "mod";
    const cached = isMod && catalogue.current?.query === submitted ? catalogue.current : undefined;
    const previous = isMod ? mods.current : undefined;
    setHits(cached?.rows ?? []);
    setRetry(null);
    setActions(new Map());
    setInstalled(previous?.rows.filter(p => p.kind === "mod") ?? []);
    setWorldPacks([]);
    const warm = showInstalled ? previous : cached;
    setMessage(warm && warm.expires > Date.now() ? "" :
      showInstalled ? "Loading installed content…" : "Loading Horizon catalogue…");
    let loaded = false;
    let failed = false;
    let displayed: Hit[] = [];
    if (isMod && showInstalled && !previous) {
      void request<InstalledPack[]>("installed_preview").then(rows => {
        if (active && !loaded && rows.length) {
          setInstalled(rows);
          if (!failed) setMessage("Refreshing mod status…");
        }
      }).catch(() => { /* A new profile may not have a local manifest yet. */ });
    }
    async function installedMods() {
      if (mods.current && mods.current.expires > Date.now()) return mods.current.rows;
      const rows = await request<InstalledPack[]>("installed", "", "mod");
      if (generation.current === revision) {
        const versions = new Map(rows.filter(p => p.source === "horizon").map(p => [p.project, p.version]));
        for (const [id, check] of checks.current) {
          if (!versions.has(id) || versions.get(id) !== check.version) checks.current.delete(id);
        }
        mods.current = { rows, expires: Date.now() + 60_000 };
      }
      return rows;
    }
    void enqueue(profile.id, async () => {
      if (!active) return;
      try {
        if (kind === "datapack") {
          const available = await request<World[]>("worlds");
          if (!active) return;
          setWorlds(available);
          if (!available.some(item => item.folder === world)) setWorld("");
        }
        if (showInstalled) {
          if (kind === "datapack") {
            const selectedWorld = installedWorld;
            const packs = selectedWorld ? await request<WorldPack[]>("data_packs", selectedWorld) : [];
            if (active) {
              setWorldPacks(packs);
              setMessage(!selectedWorld ? "" : packs.length ? "" : "No data packs installed in this world.");
            }
          } else {
            const packs = (isMod ? await installedMods() : await request<InstalledPack[]>("installed", "", kind))
              .filter(pack => pack.kind === kind || kind === "resource" && pack.kind === "resource-pack");
            if (active) {
              loaded = true;
              setInstalled(packs);
              setMessage(packs.length ? "" : "No content installed from the catalogue.");
            }
          }
          return;
        }
        const recent = isMod && catalogue.current?.query === submitted ? catalogue.current : undefined;
        const rows = recent && recent.expires > Date.now()
          ? recent.rows : await request<Hit[]>("search", submitted, kind);
        if (isMod && generation.current === revision && rows !== recent?.rows) {
          catalogue.current = { query: submitted, rows, expires: Date.now() + 600_000 };
        }
        if (!active) return;
        displayed = rows;
        setHits(rows);
        setMessage(rows.length ? "" : "No matching content.");
        const next = new Map<string, CatalogueAction>();
        if (kind === "datapack") {
          const packs = world ? await request<WorldPack[]>("data_packs", world) : [];
          const ids = new Set(packs.map(pack => pack.project));
          for (const hit of rows) next.set(hit.id, ids.has(hit.id) ? "Installed" : "Install");
        } else if (rows.length) {
          // mods list includes project IDs for resource packs and shaders too.
          const entries = await installedMods();
          const ids = new Set(entries.filter(p => p.source === "horizon" &&
            (p.kind === kind || kind === "resource" && p.kind === "resource-pack")).map(p => p.project));
          for (const hit of rows) next.set(hit.id, ids.has(hit.id) ? "Checking…" : "Install");
        }
        if (!active) return;
        setActions(next);
        // The helper reserves the profile exclusively. Bound the queue and let users
        // retry individual checks without restarting a failed batch.
        const deadline = performance.now() + 12000;
        let stopped = false;
        for (const [id, action] of next) {
          if (!active) return;
          if (action !== "Checking…") continue;
          const known = isMod ? checks.current.get(id) : undefined;
          if (known && known.expires > Date.now()) {
            setActions(current => new Map(current).set(id, known.action));
            continue;
          }
          let status: CatalogueAction = "Retry";
          if (!stopped && performance.now() < deadline) {
            try {
              status = await request<boolean>("check_update", id, kind) ? "Update" : "Installed";
              if (generation.current === revision && isMod) {
                const version = mods.current?.rows.find(p => p.source === "horizon" && p.project === id)?.version;
                checks.current.set(id, { action: status, version, expires: Date.now() + 600_000 });
              }
            } catch {
              stopped = true;
            }
          }
          if (active) setActions(current => new Map(current).set(id, status));
        }
      } catch (err) {
        if (!active) return;
        failed = true;
        setMessage(String(err));
        if (displayed.length) {
          setActions(new Map(displayed.map(hit => [hit.id, "Retry status"])));
        } else {
          setRetry(() => () => setSearchSerial(n => n + 1));
        }
      }
    });
    return () => { active = false; };
  }, [visible, content, profile.id, kind, submitted, searchSerial, desktop, running, showInstalled, installedWorld]); // Search submits the current text.
  if (!desktop) return <p>Horizon profiles run in the desktop launcher.</p>;
  return <section className="space-y-3 rounded-2xl border border-border bg-surface p-4">
  <fieldset disabled={running || !!busy || waiting} className="space-y-3">
    <h2 className="font-semibold">{content ? "Horizon content" : "Rust Edition setup"}</h2>
    {content ? <>
      <form className="flex flex-wrap gap-2" onSubmit={e => {
        e.preventDefault();
        if (showInstalled) invalidateMods();
        else { setSubmitted(query); generation.current++; catalogue.current = undefined; }
        setSearchSerial(n => n + 1);
      }}>
        {!showInstalled && <input className={control + " min-w-0 flex-1"} aria-label="Search Horizon" placeholder="Search Horizon content" value={query} onChange={e => setQuery(e.target.value)}/>}
        <select className={control} aria-label="Content type" value={kind} onChange={e => { setHits([]); setKind(e.target.value); }}>
          <option value="mod">Mods</option><option value="resource">Resource packs</option><option value="shader">Shaders</option><option value="datapack">Data packs</option>
        </select>
        {kind === "datapack" && <select className={control} aria-label="World for data packs" value={world} onChange={e => { setHits([]); setWorld(e.target.value); }}>
          <option value="">{worlds.length ? "Choose a world" : "Create a world first"}</option>
          {worlds.map(item => <option value={item.folder} key={item.folder}>{item.name}</option>)}
        </select>}
        <button className={control}>{showInstalled ? "Refresh" : "Search"}</button>
      </form>
      {showInstalled ? <ul className="space-y-2 text-sm">
        {kind === "datapack" ? worldPacks.map(pack => <li key={pack.file}>{pack.file} · {worlds.find(item => item.folder === world)?.name ?? world} · {pack.enabled ? "Enabled" : "Disabled"}</li>)
          : installed.map(pack => kind === "mod" ?
            <InstalledMod key={pack.file} pack={pack} nativeAllowed={!!profile.horizon_native}
              change={action => changeMod(pack, action)} /> :
            <li key={pack.file} className="flex items-center gap-3 rounded-xl bg-elevated p-3">
              <span className="min-w-0 flex-1 truncate font-semibold">{pack.title}</span> <span className="text-muted">{pack.number} · {pack.enabled == null ? "Status unavailable" : pack.enabled ? kind === "shader" ? "Selected" : "Enabled" : "Disabled"}</span></li>)}
      </ul> : kind === "mod" ? <HorizonMods hits={hits} actions={actions} apply={applyContent} /> : <div className="grid gap-3 sm:grid-cols-2">{hits.map(hit => {
        const action = actions.get(hit.id) ?? "Checking…";
        return <article key={hit.id} className="space-y-2 rounded-xl bg-elevated p-4">
        <h3 className="font-semibold">{hit.title}</h3><p className="text-xs text-muted">{hit.author}</p>
        <p className="text-sm">{hit.summary}</p>
        {hit.about?.map((line,i) => <p key={i} className="text-xs text-muted">{line}</p>)}
        <button type="button" className={control}
          disabled={action === "Installed" || action === "Checking…" || (kind === "datapack" && !world)}
          onClick={() => applyContent(hit, action)}>{action}</button>
      </article>;
      })}</div>}
    </> : <>
      <ol aria-label="Rust Edition setup steps" className="flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted">
        {["Microsoft sign-in", "Choose a release", "Download and prepare", "Ready to play"].map((label, index) => {
          const current = !setup?.signed_in ? 0 : busy === "Installing and preparing Horizon…" ? 2 : setup.prepared ? 3 : 1;
          return <li key={label} aria-current={index === current ? "step" : undefined}
            className={index === current ? "font-semibold text-fg" : undefined}>{index + 1}. {label}</li>;
        })}
      </ol>
      {!setup?.signed_in && <p className="text-sm text-muted">Sign in with Microsoft in Twilight’s Accounts settings to play Rust Edition.</p>}
      {setup?.release && <p className="text-sm">Profile release: {setup.release}
        {!setup.prepared && " · Missing or incomplete. Play will restore this release."}</p>}
      <div className="flex flex-wrap gap-2">
        <button className={control} onClick={() => void run("Checking releases…", loadReleases, "Release list updated.")}>Refresh releases</button>
      </div>
      <div className="flex flex-wrap gap-2">
        <select aria-label="Horizon release" className={control} value={version} onChange={e => setDraft(e.target.value)}>
          <option value="latest">Latest compatible release</option>
          {setup?.release && !versions.some(v => v.tag === setup.release) &&
            <option value={setup.release}>{setup.release}</option>}
          {draft && draft !== "latest" && draft !== setup?.release && !versions.some(v => v.tag === draft) &&
            <option value={draft}>{draft}</option>}
          {versions.map(v => <option value={v.tag} key={v.tag}>{v.tag}</option>)}
        </select>
        <button className={control} onClick={() => void run("Installing and preparing Horizon…", async () => {
          await request("prepare", version);
          await loadSetup();
          setDraft(null);
        }, "Rust Edition is ready to play.")}>Download and prepare</button>
      </div>
      <label className="block text-sm"><input type="checkbox" checked={!!profile.horizon_native} onChange={e => {
        const enabled = e.target.checked;
        void run("Saving…", () => save({ ...profile, horizon_native: enabled }), "Native mod setting saved.");
      }}/> Allow native mods to build and run with my account’s permissions</label>
    </>}
    {logLines.length > 0 && <pre aria-label="Horizon task output" className="max-h-56 overflow-auto select-text whitespace-pre-wrap break-words text-xs">{logLines.join("\n")}</pre>}
    {content && mutationError && <p role="alert" className="select-text break-words text-sm">{mutationError}</p>}
    {message && <p role="status" className="select-text whitespace-pre-wrap break-words text-sm">{message}</p>}
    {waiting && <p role="status" className="text-sm text-muted">Waiting for a Rust Edition operation that was started earlier…</p>}
    {retry && <button type="button" className={control} onClick={retry}>Retry</button>}
  </fieldset>
  </section>;
}
