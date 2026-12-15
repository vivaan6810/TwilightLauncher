import { activity, notify } from "../lib/notifications";
import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import type { Profile } from "../types/launcher";
import { isTauriDesktop, LauncherBridge, type WorldSave, type ProfileWorld } from "../lib/bridge";

import { RepoIcon } from "./RepoIcon";
import { WorldMuseum, formatRecordedDate } from "./world-museum/WorldMuseum";

const button = "min-h-11 sm:min-h-9 max-w-full shrink-0 rounded-xl bg-elevated px-3 py-2 text-xs disabled:opacity-50";
// The row's own name opens the museum. It stays inside the row heading, so the
// name is still navigable as a heading and is not hidden behind a label.
const museumTarget = "block max-w-full break-all rounded text-left hover:text-accent focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

// The list is unmounted while the museum is open, so the row that opened it is a
// new element afterwards: look it up again instead of focusing a detached node.
function focusMuseumRow(key: string) {
  requestAnimationFrame(() => {
    const row = Array.from(document.querySelectorAll<HTMLElement>("[data-museum-row]"))
      .find(node => node.dataset.museumRow === key);
    row?.focus();
  });
}

export function ProfileWorlds({ profile, running, openSaves }: { profile: Profile; running: boolean; openSaves: () => void }) {
  const [worlds, setWorlds] = useState<ProfileWorld[]>([]);
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState<string | null>(null);
  const [backup, setBackup] = useState(true);
  const [museum, setMuseum] = useState<ProfileWorld | null>(null);
  const museumKey = useRef("");
  const locked = busy || running || !ready;
  // Rust Edition worlds are not Minecraft Java saves, so the museum stays closed for them.
  const museumAvailable = !profile.horizon;
  function openMuseum(world: ProfileWorld) {
    museumKey.current = world.name;
    setMuseum(world);
  }
  function closeMuseum() {
    setMuseum(null);
    focusMuseumRow(museumKey.current);
  }
  // The name is the control; the rest of the row is the same target for a
  // mouse. Reading is allowed while the game runs, so opening the museum is not
  // gated on the lock that guards writes.
  function openFromRow(event: ReactMouseEvent<HTMLElement>, world: ProfileWorld) {
    if (pending) return;
    if ((event.target as HTMLElement | null)?.closest("button, a, input, label, select")) return;
    openMuseum(world);
  }
  useEffect(() => {
    let active = true;
    setPending(null);
    setMuseum(null);
    setReady(false);
    setError("");
    LauncherBridge.profileWorlds(profile.id).then(items => {
      if (active) { setWorlds(items); setReady(true); }
    }).catch(cause => { if (active) setError(String(cause)); });
    return () => { active = false; };
  }, [profile.id, running]);

  async function save(items: ProfileWorld[]) {
    if (locked) return;
    setBusy(true);
    setError("");
    let completed = 0;
    const task = "save-" + profile.id;
    try {
      for (const { name } of items) {
        activity(task, { text: "Saving " + name, detail: completed + " of " + items.length + " saved",
          percent: items.length > 1 ? Math.floor(completed * 100 / items.length) : undefined });
        setMessage(`Saving ${name}… (${completed + 1}/${items.length})`);
        await LauncherBridge.saveWorld(profile, name);
        completed++;
      }
      const summary = completed === 1 ? items[0].name + " is in Saves." : completed + " worlds added to Saves.";
      setMessage(summary);
      notify("Backup complete · " + (completed === 1 ? items[0].name : completed + " worlds"), isTauriDesktop() ? { label: "Open folder", run: () => { void LauncherBridge.openWorldSavesFolder().catch(e => notify(String(e))); } }
        : { label: "View backups", run: openSaves });
    } catch (cause) {
      setMessage("");
      const failure = (completed ? completed + " already saved. " : "") + String(cause);
      setError(failure);
      notify("World backup failed. " + failure);
    } finally { activity(task); setBusy(false); }
  }

  async function remove(name: string) {
    if (locked || pending !== name) return;
    setBusy(true);
    setError("");
    setMessage(backup ? "Backing up before deletion…" : "Deleting world…");
    try {
      await LauncherBridge.deleteWorld(profile, name, backup);
      setWorlds(current => current.filter(item => item.name !== name));
      setMuseum(current => (current?.name === name ? null : current));
      setMessage(`Deleted ${name}.${backup ? " A copy is in Saves." : ""}`);
    } catch (cause) {
      setMessage("");
      setError(String(cause));
    } finally { setPending(null); setBusy(false); }
  }

  if (museum) return <WorldMuseum entry={{ kind: "world", profile, world: museum }} onBack={closeMuseum} />;
  return <section className="space-y-4 rounded-2xl border border-border bg-surface p-4">
    <header className="flex flex-wrap items-center gap-2">
      <div className="mr-auto">
        <h2 className="font-semibold">Worlds{ready && <span className="ml-2 text-sm text-muted">{worlds.length}</span>}</h2>
        <p className="mt-1 text-xs text-muted">
          Save a ZIP backup to restore later in any profile.
          {museumAvailable && worlds.length ? " Open a world to see it in the World Museum." : ""}
        </p>
      </div>
      <button className={button} disabled={busy} onClick={openSaves}>Open Saves</button>
      <button className="inline-flex items-center gap-2 rounded-xl bg-accent px-3 py-2 text-xs font-medium text-accent-fg disabled:opacity-50"
        disabled={locked || !!pending || !worlds.length} onClick={() => void save(worlds)}>
        <RepoIcon name="save" className="size-4" />Save all worlds
      </button>
    </header>
    {running && <p className="text-xs text-muted">Close the game to save or delete worlds.</p>}
    {error && <p role="alert" className="break-words text-sm text-red-400">{error}</p>}
    {!ready && !error && <p className="text-sm text-muted">Loading worlds…</p>}
    {ready && !worlds.length && <p className="py-6 text-center text-sm text-muted">No worlds yet. Create one in Minecraft or restore a copy from Saves.</p>}
    <div className="divide-y divide-border">
      {worlds.map((world, index) => {
        const metaId = "world-meta-" + index;
        return <article key={world.name} className="py-3">
        <div
          className={museumAvailable ? "flex cursor-pointer flex-wrap items-center gap-3" : "flex flex-wrap items-center gap-3"}
          data-museum-row-target={museumAvailable ? world.name : undefined}
          onClick={museumAvailable ? event => openFromRow(event, world) : undefined}>
          {world.icon ? <img className="size-12 shrink-0 rounded-lg object-cover" src={world.icon} alt="" />
            : <span className="grid size-12 shrink-0 place-items-center rounded-lg bg-elevated text-muted"><RepoIcon name="world" className="size-6" /></span>}
          <div className="min-w-0 flex-1 basis-32">
            <h3 className="break-all text-sm font-medium">
              {museumAvailable
                ? <button type="button" className={museumTarget} data-museum-row={world.name}
                    aria-describedby={metaId} disabled={!!pending}
                    onClick={() => openMuseum(world)}>{world.name}</button>
                : world.name}
            </h3>
            <p id={metaId} className="mt-1 text-xs text-muted">Modified {formatRecordedDate(world.modified_at)}</p>
          </div>
          <div className="flex items-center gap-2">
            <button className={button + " inline-flex items-center gap-2 hover:text-accent"} aria-label={"Save " + world.name}
              disabled={locked || !!pending} onClick={() => void save([world])}>
              <RepoIcon name="save" className="size-4" />Save
            </button>
            <button className={button + " inline-flex items-center gap-2 text-red-400 hover:bg-red-500/10"} aria-label={"Delete " + world.name}
              disabled={locked || !!pending} onClick={() => { setPending(world.name); setBackup(true); setMessage(""); setError(""); }}>
              <RepoIcon name="trash" className="size-4" />Delete
            </button>
          </div>
        </div>
        {pending === world.name && <div role="alertdialog" aria-label={"Delete " + world.name + "?"} className="mt-3 space-y-3 rounded-xl border border-red-500/30 p-3 text-sm"
          onKeyDown={e => { if (e.key === "Escape" && !busy) setPending(null); }}>
          <p className="break-words">Permanently delete <strong>{world.name}</strong> from {profile.name}? Existing backups in Saves will stay intact.</p>
          <label className="flex items-center gap-2"><input type="checkbox" checked={backup} disabled={locked}
            onChange={e => setBackup(e.target.checked)} />Save a backup first</label>
          <div className="flex flex-wrap justify-end gap-2">
            <button autoFocus className={button} disabled={busy} onClick={() => setPending(null)}>Cancel</button>
            <button className="rounded-xl bg-red-700 px-3 py-2 text-xs text-white disabled:opacity-50" disabled={locked}
              onClick={() => void remove(world.name)}>{backup ? "Save and delete" : "Delete permanently"}</button>
          </div>
        </div>}
      </article>;
      })}
    </div>
    <p role="status" className="break-words text-xs text-muted empty:hidden">{message}</p>
  </section>;
}

export function SavesView({ profiles }: { profiles: Profile[] }) {
  const [saves, setSaves] = useState<WorldSave[]>([]);
  const [target, setTarget] = useState(profiles[0]?.id ?? "");
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(false);
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState<WorldSave | null>(null);
  const [museum, setMuseum] = useState<WorldSave | null>(null);
  const museumKey = useRef("");
  const dialog = useRef<HTMLDialogElement>(null);
  // A backup records the profile name it came from, not the edition. When that
  // profile is a Rust Edition profile, the Java-only museum stays closed for it.
  const rustProfiles = new Set(profiles.filter(p => p.horizon).map(p => p.name.toLowerCase()));
  const museumAvailable = (save: WorldSave) => !rustProfiles.has(save.profile.toLowerCase());
  useEffect(() => {
    let active = true;
    LauncherBridge.listWorldSaves().then(items => {
      if (active) { setSaves(items); setReady(true); }
    }).catch(e => { if (active) setMessage(String(e)); });
    return () => { active = false; };
  }, []);
  useEffect(() => {
    if (pending) dialog.current?.showModal();
  }, [pending]);

  async function deleteBackup() {
    if (!pending || busy) return;
    setBusy(true);
    try {
      await LauncherBridge.deleteWorldSave(pending.id);
      setSaves(items => items.filter(item => item.id !== pending.id));
      setMessage("Deleted the backup of " + pending.world + ".");
    } catch (error) {
      setMessage("Could not delete backup. " + String(error));
    } finally {
      dialog.current?.close();
      setBusy(false);
    }
  }

  // The restore target is a profile of the moment: keep it valid when that
  // profile gets deleted while Saves is open.
  useEffect(() => {
    if (!profiles.some(p => p.id === target)) setTarget(profiles[0]?.id ?? "");
  }, [profiles, target]);
  function openBackupFromRow(event: ReactMouseEvent<HTMLElement>, save: WorldSave) {
    if (busy || pending) return;
    if ((event.target as HTMLElement | null)?.closest("button, a, input, label, select, dialog")) return;
    museumKey.current = save.id;
    setMuseum(save);
  }
  async function restore(id: string) {
    setBusy(true);
    try { setMessage("Restored as " + await LauncherBridge.restoreWorldSave(target, id)); }
    catch (error) { setMessage(String(error)); }
    finally { setBusy(false); }
  }
  if (museum) return <WorldMuseum entry={{ kind: "backup", save: museum }} onBack={() => {
    setMuseum(null);
    focusMuseumRow(museumKey.current);
  }} />;
  return <section className="max-w-3xl space-y-4">
    <header className="flex flex-wrap items-center justify-between gap-3"><h1 className="launcher-heading text-3xl">Saves</h1>
      {isTauriDesktop() && <button className={button} onClick={() => void LauncherBridge.openWorldSavesFolder().catch(e => setMessage(String(e)))}>Open ZIP folder</button>}
    </header>
    {ready && !saves.length && <p className="rounded-2xl bg-surface p-5 text-sm text-muted">Open a profile and choose Worlds to save a backup here.</p>}
    {!!saves.length && <label className="flex flex-wrap items-center gap-3 text-sm">Restore into
      <select className={button} value={target} onChange={e => setTarget(e.target.value)}>
        {!profiles.length && <option value="">Create a profile first</option>}
        {profiles.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
      </select></label>}
    {saves.some(museumAvailable) && <p className="text-xs text-muted">Open a backup to see it in the World Museum.</p>}
    {saves.map((save, index) => {
      const metaId = "backup-meta-" + index;
      return <article key={save.id}
        className={"flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-surface p-4" + (museumAvailable(save) ? " cursor-pointer" : "")}
        data-museum-row-target={museumAvailable(save) ? save.id : undefined}
        onClick={museumAvailable(save) ? event => openBackupFromRow(event, save) : undefined}>
      <div className="min-w-0 max-w-full flex-1 space-y-1 break-words">
        <h2 className="font-medium">
          {museumAvailable(save)
            ? <button type="button" className={museumTarget} data-museum-row={save.id}
                aria-describedby={metaId}
                onClick={() => { museumKey.current = save.id; setMuseum(save); }}>{save.world}</button>
            : save.world}
        </h2>
        <p id={metaId} className="text-xs text-muted">{save.profile} · {formatRecordedDate(save.created_at)}</p>
        {isTauriDesktop() && <p className="break-all text-xs text-muted">{save.id}.zip</p>}
      </div>
      <div className="flex flex-wrap gap-2">
        <button disabled={!target || busy} className={button} onClick={() => void restore(save.id)}>Restore as copy</button>
        <button disabled={busy} aria-label={"Delete backup of " + save.world}
          className={button + " inline-flex items-center gap-2 text-red-400 hover:bg-red-500/10"}
          onClick={() => { setMessage(""); setPending(save); }}>
          <RepoIcon name="trash" className="size-4" />Delete
        </button>
      </div>
    </article>;
    })}
    <dialog ref={dialog} aria-labelledby="delete-backup-title" aria-describedby="delete-backup-detail"
      className="m-auto w-[min(92vw,26rem)] rounded-2xl border border-border bg-surface p-5 text-fg backdrop:bg-black/70"
      onCancel={event => { if (busy) event.preventDefault(); }} onClose={() => setPending(null)}>
      <h2 id="delete-backup-title" className="font-semibold">Delete backup?</h2>
      {pending && <p id="delete-backup-detail" className="my-4 break-words text-sm">
        Permanently delete the backup of <strong>{pending.world}</strong> from {pending.profile} created on {formatRecordedDate(pending.created_at)}?
        Your playable world and other backups will stay intact.
      </p>}
      <div className="flex justify-end gap-2">
        <button className={button} disabled={busy} onClick={() => dialog.current?.close()}>Cancel</button>
        <button className={button + " bg-red-700 text-white"} disabled={busy} onClick={() => void deleteBackup()}>
          {busy ? "Deleting…" : "Delete permanently"}
        </button>
      </div>
    </dialog>
    <p role="status" className="text-sm text-muted">{message}</p>
  </section>;
}
