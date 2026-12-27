import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { duplicates, nextTrial, type Answer, type ModReport, type Trial } from "../lib/modTrials";

const button = "rounded-lg bg-elevated px-3 py-2 text-xs hover:text-accent disabled:opacity-50";
type Session = { fingerprint: string; answers: Answer[]; tested: boolean };
// Keep progress across the profile's Logs and Content tabs. No files remain
// disabled between launches, even when the user abandons a search.
const sessions = new Map<string, Session>();

type Props = {
  id: string;
  report: ModReport;
  locked: boolean;
  disable: (file: string) => void;
};

export function ModTools({ id, report, locked, disable }: Props) {
  const { mods } = report;
  const groups = duplicates(mods);
  const litematica = mods.find(m => m.ids.includes("litematica"));
  return <div className="space-y-2 text-xs">
    {litematica && <Schematics provider={litematica.file} id={id} locked={locked} />}
    {groups.map(([key, copies]) => <div key={key} className="rounded-xl border border-amber-500/40 p-3">
      <strong className="text-amber-400">Duplicate mod · {key}</strong>
      <p className="my-1 text-muted">Keep one compatible version. Disabling a file also disables any other mods inside it.</p>
      {copies.map(m => <div key={m.file} className="flex items-center justify-between gap-2 py-1">
        <span className="break-all">{m.file} · {m.versions[m.ids.indexOf(key)] || "unknown version"}</span>
        <button className={button} disabled={locked} onClick={() => disable(m.file)}>Disable</button>
      </div>)}
    </div>)}
  </div>;
}

export function ModDiagnostics({ id, running, launch }: {
  id: string; running: boolean; launch: (trial: Trial) => Promise<boolean | undefined>;
}) {
  const [report, setReport] = useState<ModReport>();
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);
  const [, refresh] = useState(0);
  const session = sessions.get(id);
  const save = (value?: Session) => {
    if (value) sessions.set(id, value);
    else sessions.delete(id);
    refresh(n => n + 1);
  };
  useEffect(() => {
    let active = true;
    setReport(undefined);
    setError("");
    if (running) return;
    void invoke<ModReport>("inspect_mods", {profileId:id})
      .then(result => { if (active) setReport(result); })
      .catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [id, running, retry]);
  const { mods = [], fingerprint = "" } = report ?? {};
  const locked = running || !report;
  const plan = session && report && session.fingerprint === fingerprint && nextTrial(mods, session.answers);
  const hint = running ? "Close the game to continue." : error || (!report ? "Checking enabled mods…" :
    duplicates(mods).length ? "Resolve duplicate mods in Content first." : mods.length < 2 ?
    "Enable at least two mods to start." : "Test groups of mods across launches to isolate a crash or bug.");
  return <div className="space-y-3 p-4 text-sm">
    <h3 className="font-semibold">Mod Diagnostics</h3>
    <p className="text-muted">{hint}</p>
    {error && <button className={button} onClick={() => setRetry(n => n+1)}>Retry</button>}
    {!session && !error && <button className={button} disabled={locked || mods.length < 2 || !!duplicates(mods).length}
      onClick={() => save({ fingerprint, answers: [], tested: false })}>Start the process</button>}
    {!locked && session && <div className="space-y-2 rounded-xl border border-border p-3">
      <strong>Mod conflict finder · {session.answers.length} completed tests</strong>
      {!plan ? <p>Mods changed. End this search and start again.</p> : plan.exclude ? <>
        <p className="text-muted">Test the same issue each time. Mods are restored after exit. Stay on the title screen or use a disposable world. Opening a real save with mods missing can damage it.</p>
        <details><summary className="cursor-pointer">{plan.exclude.length} of {mods.length} mods temporarily off</summary>
          <p className="mt-1 max-h-32 overflow-auto break-all">{plan.exclude.join(", ")}</p></details>
        {!!mods.some(m => !m.ids.length) && <p>Some JARs lack readable metadata. Ignore unrelated dependency errors.</p>}
        {session.tested && <div className="flex flex-wrap items-center gap-2">Did the same issue happen?
          {[true, false].map(reproduced => <button key={String(reproduced)} className={button} disabled={locked}
            onClick={() => save({fingerprint, tested: false, answers: [...session.answers, {exclude: plan.exclude!, reproduced}]})}>
            {reproduced ? "Yes, reproduced" : "No, it worked"}</button>)}
        </div>}
        <button className={button} disabled={locked} onClick={async () => {
          if (await launch({ fingerprint, exclude: plan.exclude! }) && sessions.get(id) === session)
            save({ ...session, tested: true });
        }}>{session.tested ? "Retest" : "Launch test"}</button>
      </> : <p className="break-all">{plan.suspects.length
        ? "Suspect mods and required dependencies · " + plan.suspects.map(m => m.file).join(", ")
        : "The issue also occurs without these mods. Check the loader, Java and game logs."}</p>}
      {plan && !!session.answers.length && <button className={button} disabled={locked}
        onClick={() => save({ fingerprint, tested: true, answers: session.answers.slice(0,-1) })}>Undo answer</button>}
      <button className={button} disabled={locked} onClick={() => save()}>End search</button>
    </div>}
  </div>;
}

function Schematics({id, locked, provider}: {id: string; locked: boolean; provider: string}) {
  const [open, setOpen] = useState(false);
  const [files, setFiles] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [pending, setPending] = useState("");
  const manage = (action: unknown) => invoke<string[]>("manage_schematics", {profileId:id, provider, action});
  async function run(task: () => Promise<string[]>) {
    setBusy(true);
    setError("");
    try { setFiles(await task()); }
    catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }
  useEffect(() => { if (open) void run(() => manage("list")); }, [open, id, provider]);
  return <div className="space-y-2">
    <button className={button} disabled={locked || busy} aria-expanded={open}
      onClick={() => {setOpen(!open); setPending("");}}>Schematics</button>
    {open && <fieldset disabled={busy || locked} className="space-y-2 rounded-xl border border-border p-3">
      <legend className="px-1 font-medium">Litematica</legend>
      <label className="flex flex-wrap items-center gap-3">Import schematic
        <input type="file" accept=".litematic,.schematic,.schem,.nbt" onChange={e => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (!file) return;
          void run(async () => {
            if (file.size > 48 * 1024 * 1024) throw Error("Schematic exceeds 48 MiB");
            const data = await new Promise<string>((resolve, reject) => {
              const reader = new FileReader();
              reader.onload = () => resolve(String(reader.result).split(",")[1]);
              reader.onerror = () => reject(reader.error);
              reader.readAsDataURL(file);
            });
            return manage({import:{ name:file.name, data }});
          });
        }}/>
      </label>
      {error && <p role="alert" className="break-all text-red-400">{error}</p>}
      {!busy && !error && !files.length && <p className="text-muted">No schematics yet.</p>}
      {files.map(name => <div key={name} className="flex items-center gap-2">
        <span className="mr-auto break-all">{name}</span>
        {pending === name && <button className={button} onClick={() => setPending("")}>Cancel</button>}
        <button className={button} onClick={() => {
          if (pending !== name) return setPending(name);
          setPending("");
          void run(() => manage({delete:name}));
        }}>{pending === name ? "Confirm deletion" : "Delete"}</button>
      </div>)}
    </fieldset>}
  </div>;
}
