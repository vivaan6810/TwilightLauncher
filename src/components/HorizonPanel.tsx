import { useEffect, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Profile } from "../types/launcher";
import { isTauriDesktop } from "../lib/bridge";

type Hit = { id: string; title: string; summary: string; author: string; about?: string[] };
type Release = { tag: string; available_here: boolean };
type InstalledPack = { title: string; kind: string; file: string; number?: string; enabled?: boolean | null };
type World = { folder: string; name: string };
type WorldPack = { file: string; enabled: boolean };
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

export function HorizonPanel({ profile, content, visible, running, save }: {
  profile: Profile; content: boolean; visible: boolean; running: boolean; save: (p: Profile) => Promise<void>;
}) {
  const [busy, setBusy] = useState("");
  const [setup, setSetup] = useState<{ signed_in: boolean; prepared: boolean } | null>(null);
  const [retry, setRetry] = useState<(() => void) | null>(null);
  const [message, setMessage] = useState("");
  const [signIn, setSignIn] = useState<{ url: string; code: string } | null>(null);
  const [signInFeedback, setSignInFeedback] = useState("");
  const [logLines, setLogLines] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("mod");
  const [hits, setHits] = useState<Hit[]>([]);
  const [showInstalled, setShowInstalled] = useState(false);
  const [installed, setInstalled] = useState<InstalledPack[]>([]);
  const [worlds, setWorlds] = useState<World[]>([]);
  const [world, setWorld] = useState("");
  const [worldPacks, setWorldPacks] = useState<WorldPack[]>([]);
  const [versions, setVersions] = useState<Release[]>([]);
  const [version, setVersion] = useState("latest");
  const [searchSerial, setSearchSerial] = useState(0);
  const desktop = isTauriDesktop();
  const installedWorld = showInstalled && kind === "datapack" ? world : "";

  function request<T>(action: string, value = "", category = "", targetWorld?: string) {
    const output = new Channel<string>();
    let browserOpened = false;
    output.onmessage = line => {
      const prompt = action === "sign_in"
        ? /^To sign in, open (https:\/\/\S+) in a browser and enter the code ([A-Z0-9-]{4,16})\s*$/i.exec(line)
        : null;
      if (prompt) {
        const [, url, code] = prompt;
        setSignIn({ url, code });
        if (!browserOpened) {
          browserOpened = true;
          void openSignInPage(url);
        }
      } else {
        setLogLines(lines => [...lines.slice(-199), line.slice(-4096)]);
      }
    };
    const result = invoke<T>("horizon_action", { profileId: profile.id, action, value, kind: category, world: targetWorld, output });
    return action === "sign_in" ? result.finally(() => {
      setSignIn(null);
      setSignInFeedback("");
    }) : result;
  }
  async function openSignInPage(url: string) {
    try { await invoke("open_horizon_sign_in_page", { url }); }
    catch { setSignInFeedback("Could not open the browser. Copy the address and open it manually."); }
  }
  async function copySignInText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      setSignInFeedback(label + " copied.");
    } catch {
      setSignInFeedback("Clipboard unavailable. Select the text and copy it manually.");
    }
  }
  async function loadReleases() {
    const available = (await request<Release[]>("versions")).filter(release => release.available_here);
    setVersions(available);
    setVersion(current => available.some(release => release.tag === current) ? current : "latest");
  }
  async function loadSetup() {
    setSetup(await request<{ signed_in: boolean; prepared: boolean }>("setup"));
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
    if (!desktop || !visible || content || running || setup) return;
    void run("Checking Rust Edition setup…", loadSetup, "");
  }, [desktop, visible, content, running, profile.id]);
  useEffect(() => {
    if (!visible || !content || !desktop || running) return;
    let active = true;
    setHits([]);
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
        if (active) {
          setHits(rows);
          setMessage(rows.length ? "" : "No matching content.");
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
      <div className="flex flex-wrap gap-2">
        <button type="button" className={control} aria-pressed={!showInstalled} onClick={() => setShowInstalled(false)}>Browse</button>
        <button type="button" className={control} aria-pressed={showInstalled} onClick={() => setShowInstalled(true)}>Installed</button>
      </div>
      <form className="flex flex-wrap gap-2" onSubmit={e => { e.preventDefault(); setSearchSerial(n => n + 1); }}>
        {!showInstalled && <input className={control} aria-label="Search Horizon" placeholder="Search Horizon content" value={query} onChange={e => setQuery(e.target.value)}/>}
        <select className={control} aria-label="Content type" value={kind} onChange={e => { setHits([]); setKind(e.target.value); }}>
          <option value="mod">Mods</option><option value="resource">Resource packs</option><option value="shader">Shaders</option><option value="datapack">Data packs</option>
        </select>
        {kind === "datapack" && <select className={control} aria-label="World for data packs" value={world} onChange={e => setWorld(e.target.value)}>
          <option value="">{worlds.length ? "Choose a world" : "Create a world first"}</option>
          {worlds.map(item => <option value={item.folder} key={item.folder}>{item.name}</option>)}
        </select>}
        <button className={control}>{showInstalled ? "Refresh" : "Search"}</button>
      </form>
      {showInstalled ? <ul className="space-y-2 text-sm">
        {kind === "datapack" ? worldPacks.map(pack => <li key={pack.file}>{pack.file} · {worlds.find(item => item.folder === world)?.name ?? world} · {pack.enabled ? "Enabled" : "Disabled"}</li>)
          : installed.map(pack =>
            <li key={pack.file}>{pack.title} <span className="text-muted">{pack.number} · {pack.enabled == null ? "Status unavailable" : pack.enabled ? kind === "shader" ? "Selected" : "Enabled" : "Disabled"}</span></li>)}
      </ul> : <div className="grid gap-3 sm:grid-cols-2">{hits.map(hit => <article key={hit.id} className="space-y-2 rounded-xl bg-elevated p-4">
        <h3 className="font-semibold">{hit.title}</h3><p className="text-xs text-muted">{hit.author}</p>
        <p className="text-sm">{hit.summary}</p>
        {hit.about?.map((line,i) => <p key={i} className="text-xs text-muted">{line}</p>)}
        <button className={control} disabled={kind === "datapack" && !world} onClick={() => void run("Installing " + hit.title, () => request("install", hit.id, kind, world), "Installed " + hit.title)}>Install</button>
      </article>)}</div>}
    </> : <>
      <ol aria-label="Rust Edition setup steps" className="flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted">
        {["Microsoft sign-in", "Choose a release", "Download and prepare", "Ready to play"].map((label, index) => {
          const current = !setup?.signed_in ? 0 : busy === "Installing and preparing Horizon…" ? 2 : setup.prepared ? 3 : 1;
          return <li key={label} aria-current={index === current ? "step" : undefined}
            className={index === current ? "font-semibold text-fg" : undefined}>{index + 1}. {label}</li>;
        })}
      </ol>
      <p className="text-sm text-muted">Sign in with a Microsoft account that owns Minecraft Java Edition. Twilight downloads the official Horizon helper on first use. The sign-in code appears below.</p>
      <div className="flex flex-wrap gap-2">
        <button className={control} onClick={() => void run("Starting sign-in…", async () => {
          await request("sign_in");
          await loadSetup();
        }, "Horizon sign-in complete.").then(signedIn => {
          if (signedIn) void run("Checking releases…", loadReleases, "Choose a Rust Edition release.");
        })}>Sign in with Microsoft</button>
        <button className={control} onClick={() => void run("Checking releases…", loadReleases, "Release list updated.")}>Refresh releases</button>
      </div>
      <div className="flex flex-wrap gap-2">
        <select aria-label="Horizon release" className={control} value={version} onChange={e => setVersion(e.target.value)}>
          <option value="latest">Latest compatible release</option>{versions.map(v => <option value={v.tag} key={v.tag}>{v.tag}</option>)}
        </select>
        <button className={control} onClick={() => void run("Installing and preparing Horizon…", async () => {
          await request("prepare", version);
          await loadSetup();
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
    {signIn && <div className="space-y-2 rounded-xl bg-elevated p-3">
      <p className="text-sm">Enter this code on the Microsoft sign-in page.</p>
      <code className="select-all text-lg font-semibold">{signIn.code}</code>
      <p className="select-all break-all text-xs text-muted">{signIn.url}</p>
      <div className="flex flex-wrap gap-2">
        <button type="button" className={control} onClick={() => void copySignInText(signIn.code, "Code")}>Copy code</button>
        <button type="button" className={control} onClick={() => void openSignInPage(signIn.url)}>Open browser</button>
        <button type="button" className={control} onClick={() => void copySignInText(signIn.url, "Address")}>Copy address</button>
      </div>
      {signInFeedback && <p role="status" className="text-sm">{signInFeedback}</p>}
    </div>}
  </section>;
}
