import { useEffect, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Profile } from "../types/launcher";
import { isTauriDesktop } from "../lib/bridge";

type Hit = { id: string; title: string; summary: string; author: string; about?: string[] };
type Setup = { signed_in: boolean; prepared: boolean; release: string | null };
type Release = { tag: string; available_here: boolean };
type CatalogueAction = "Install" | "Installed" | "Update" | "Checking…" | "Retry";
type InstalledPack = { project: string; source: string; title: string; kind: string; file: string; number?: string; enabled?: boolean | null };
type World = { folder: string; name: string };
type WorldPack = { project?: string; file: string; enabled: boolean };
const control = "rounded-lg border border-border bg-elevated px-3 py-2 text-sm disabled:opacity-50";

// Tabs remount the panel while the helper still holds its profile reservation.
const profileQueues = new Map<string, Promise<void>>();

function enqueue(profileId: string, work: () => Promise<unknown>) {
  const previous = profileQueues.get(profileId) ?? Promise.resolve();
  const result = previous.then(work);
  const cleanup = () => {
    if (profileQueues.get(profileId) === tail) profileQueues.delete(profileId);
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
  const desktop = isTauriDesktop();
  const installedWorld = kind === "datapack" ? world : "";

  function request<T>(action: string, value = "", category = "", targetWorld?: string) {
    const output = new Channel<string>();
    output.onmessage = line => setLogLines(lines => [...lines.slice(-199), line.slice(-4096)]);
    return invoke<T>("horizon_action", { profileId: profile.id, action, value, kind: category, world: targetWorld, output });
  }
  function applyContent(hit: Hit, action: CatalogueAction) {
    if (action === "Retry") {
      void run("Checking " + hit.title, async () => {
        const update = await request<boolean>("check_update", hit.id, kind);
        setActions(current => new Map(current).set(hit.id, update ? "Update" : "Installed"));
      }, "");
      return;
    }
    const update = action === "Update";
    void run((update ? "Updating " : "Installing ") + hit.title, async () => {
      if (kind === "datapack") {
        await request("install", hit.id, kind, world);
      } else {
        await request(update ? "update" : "install", hit.id, kind);
      }
      setSearchSerial(n => n + 1);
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
  async function run(label: string, work: () => Promise<unknown>, success: string) {
    setLogLines([]);
    setRetry(null);
    setBusy(label); setMessage(label);
    try { await enqueue(profile.id, work); setMessage(success); return true; }
    catch (err) {
      setMessage(String(err));
      setRetry(() => () => void run(label, work, success));
      return false;
    }
    finally { setBusy(""); }
  }
  useEffect(() => {
    if (!desktop || !visible || content || running) return;
    void run("Checking Rust Edition setup…", loadSetup, "");
  }, [desktop, visible, content, running, profile.id, accountSignal]);
  useEffect(() => {
    if (!visible || !content || !desktop || running) return;
    let active = true;
    setHits([]);
    setRetry(null);
    setActions(new Map());
    setInstalled([]);
    setWorldPacks([]);
    setMessage(showInstalled ? "Loading installed content…" : "Loading Horizon catalogue…");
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
            const packs = (await request<InstalledPack[]>("installed", "", kind))
              .filter(pack => pack.kind === kind || kind === "resource" && pack.kind === "resource-pack");
            if (active) {
              setInstalled(packs);
              setMessage(packs.length ? "" : "No content installed from the catalogue.");
            }
          }
          return;
        }
        const rows = await request<Hit[]>("search", query, kind);
        if (!active) return;
        const next = new Map<string, CatalogueAction>();
        if (kind === "datapack") {
          const packs = world ? await request<WorldPack[]>("data_packs", world) : [];
          const ids = new Set(packs.map(pack => pack.project));
          for (const hit of rows) next.set(hit.id, ids.has(hit.id) ? "Installed" : "Install");
        } else if (rows.length) {
          // mods list includes project IDs for resource packs and shaders too.
          const entries = await request<InstalledPack[]>("installed", "", "mod");
          const ids = new Set(entries.filter(p => p.source === "horizon" &&
            (p.kind === kind || kind === "resource" && p.kind === "resource-pack")).map(p => p.project));
          for (const hit of rows) next.set(hit.id, ids.has(hit.id) ? "Checking…" : "Install");
        }
        if (!active) return;
        setActions(next);
        setHits(rows);
        setMessage(rows.length ? "" : "No matching content.");
        // The helper reserves the profile exclusively. Bound the queue and let users
        // retry individual checks without restarting a failed batch.
        const deadline = performance.now() + 12000;
        let stopped = false;
        for (const [id, action] of next) {
          if (!active) return;
          if (action !== "Checking…") continue;
          let status: CatalogueAction = "Retry";
          if (!stopped && performance.now() < deadline) {
            try {
              status = await request<boolean>("check_update", id, kind) ? "Update" : "Installed";
            } catch {
              stopped = true;
            }
          }
          if (active) setActions(current => new Map(current).set(id, status));
        }
      } catch (err) {
        if (active) setMessage(String(err));
      }
    });
    return () => { active = false; };
  }, [visible, content, profile.id, kind, searchSerial, desktop, running, showInstalled, installedWorld]); // Search submits the current text.
  if (!desktop) return <p>Horizon profiles run in the desktop launcher.</p>;
  return <section className="space-y-3 rounded-2xl border border-border bg-surface p-4">
  <fieldset disabled={running || !!busy} className="space-y-3">
    <h2 className="font-semibold">{content ? "Horizon content" : "Rust Edition setup"}</h2>
    {content ? <>
      <form className="flex flex-wrap gap-2" onSubmit={e => { e.preventDefault(); setSearchSerial(n => n + 1); }}>
        {!showInstalled && <input className={control} aria-label="Search Horizon" placeholder="Search Horizon content" value={query} onChange={e => setQuery(e.target.value)}/>}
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
          : installed.map(pack =>
            <li key={pack.file}>{pack.title} <span className="text-muted">{pack.number} · {pack.enabled == null ? "Status unavailable" : pack.enabled ? kind === "shader" ? "Selected" : "Enabled" : "Disabled"}</span></li>)}
      </ul> : <div className="grid gap-3 sm:grid-cols-2">{hits.map(hit => {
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
    {message && <p role="status" className="select-text whitespace-pre-wrap break-words text-sm">{message}</p>}
    {retry && <button type="button" className={control} onClick={retry}>Retry</button>}
  </fieldset>
  </section>;
}
