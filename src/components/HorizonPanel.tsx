import { useEffect, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Profile } from "../types/launcher";
import { isTauriDesktop } from "../lib/bridge";

type Hit = { id: string; title: string; summary: string; author: string; about?: string[] };
type Release = { tag: string; available_here: boolean };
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

export function HorizonPanel({ profile, content, running, save }: {
  profile: Profile; content: boolean; running: boolean; save: (p: Profile) => Promise<void>;
}) {
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [logLines, setLogLines] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("mod");
  const [hits, setHits] = useState<Hit[]>([]);
  const [versions, setVersions] = useState<Release[]>([]);
  const [version, setVersion] = useState("latest");
  const [searchSerial, setSearchSerial] = useState(0);
  const desktop = isTauriDesktop();

  function request<T>(action: string, value = "", category = "") {
    const output = new Channel<string>();
    output.onmessage = line => setLogLines(lines => [...lines.slice(-199), line.slice(-4096)]);
    return invoke<T>("horizon_action", { profileId: profile.id, action, value, kind: category, output });
  }
  async function loadReleases() {
    const available = (await request<Release[]>("versions")).filter(release => release.available_here);
    setVersions(available);
    setVersion(current => available.some(release => release.tag === current) ? current : "latest");
  }
  async function run(label: string, work: () => Promise<unknown>, success: string) {
    setLogLines([]);
    setBusy(label); setMessage(label);
    try { await enqueue(profile.id, work); setMessage(success); }
    catch (err) { setMessage(String(err)); }
    finally { setBusy(""); }
  }
  useEffect(() => {
    if (!content || !desktop || running) return;
    let active = true;
    setHits([]); setMessage("Loading Horizon catalogue…");
    void enqueue(profile.id, async () => {
      if (!active) return;
      try {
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
  }, [content, profile.id, kind, searchSerial, desktop, running]); // Search submits the current text.
  if (!desktop) return <p>Horizon profiles run in the desktop launcher.</p>;
  return <fieldset disabled={running || !!busy} className="space-y-3 rounded-2xl border border-border bg-surface p-4">
    <h2 className="font-semibold">{content ? "Horizon content" : "Rust Edition setup"}</h2>
    {content ? <>
      <form className="flex flex-wrap gap-2" onSubmit={e => { e.preventDefault(); setSearchSerial(n => n + 1); }}>
        <input className={control} aria-label="Search Horizon" placeholder="Search Horizon content" value={query} onChange={e => setQuery(e.target.value)}/>
        <select className={control} aria-label="Content type" value={kind} onChange={e => setKind(e.target.value)}>
          <option value="mod">Mods</option><option value="resource">Resource packs</option><option value="shader">Shaders</option>
        </select>
        <button className={control}>Search</button>
      </form>
      <div className="grid gap-3 sm:grid-cols-2">{hits.map(hit => <article key={hit.id} className="space-y-2 rounded-xl bg-elevated p-4">
        <h3 className="font-semibold">{hit.title}</h3><p className="text-xs text-muted">{hit.author}</p>
        <p className="text-sm">{hit.summary}</p>
        {hit.about?.map((line,i) => <p key={i} className="text-xs text-muted">{line}</p>)}
        <button className={control} onClick={() => void run("Installing " + hit.title, () => request("install", hit.id), "Installed " + hit.title)}>Install</button>
      </article>)}</div>
    </> : <>
      <p className="text-sm text-muted">Sign in with a Microsoft account that owns Minecraft Java Edition. Twilight downloads the official Horizon helper on first use. The sign-in code appears below.</p>
      <div className="flex flex-wrap gap-2">
        <button className={control} onClick={() => void run("Starting sign-in…", async () => {
          await request("sign_in");
          try { await loadReleases(); }
          catch (error) { throw new Error("Signed in, but could not load Rust Edition releases. " + String(error)); }
        }, "Horizon sign-in complete.")}>Sign in with Microsoft</button>
        <button className={control} onClick={() => void run("Checking releases…", loadReleases, "Release list updated.")}>Refresh releases</button>
      </div>
      <div className="flex flex-wrap gap-2">
        <select aria-label="Horizon release" className={control} value={version} onChange={e => setVersion(e.target.value)}>
          <option value="latest">Latest compatible release</option>{versions.map(v => <option value={v.tag} key={v.tag}>{v.tag}</option>)}
        </select>
        <button className={control} onClick={() => void run("Installing and preparing Horizon…", () => request("prepare", version), "Rust Edition is ready to play.")}>Download and prepare</button>
      </div>
      <label className="block text-sm"><input type="checkbox" checked={!!profile.horizon_native} onChange={e => {
        const enabled = e.target.checked;
        void run("Saving…", () => save({ ...profile, horizon_native: enabled }), "Native mod setting saved.");
      }}/> Allow native mods to build and run with my account’s permissions</label>
    </>}
    {logLines.length > 0 && <pre aria-label="Horizon task output" className="max-h-56 overflow-auto select-text whitespace-pre-wrap break-words text-xs">{logLines.join("\n")}</pre>}
    {message && <p role="status" className="select-text whitespace-pre-wrap break-words text-sm">{message}</p>}
  </fieldset>;
}
