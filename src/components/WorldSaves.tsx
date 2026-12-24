import { MapContextMenu } from "./MapContextMenu";
import { activity, notify } from "../lib/notifications";
import { useEffect, useRef, useState } from "react";
import type { Profile } from "../types/launcher";
import { isTauriDesktop, LauncherBridge, type WorldSave, type ProfileWorld } from "../lib/bridge";
import { formatRecordedDate } from "../lib/format";
import { Select } from "./Select";

import { RepoIcon } from "./RepoIcon";

const button = "min-h-11 sm:min-h-9 max-w-full shrink-0 rounded-xl bg-elevated px-3 py-2 text-xs disabled:opacity-50";

function ImportWorld({ profile, disabled, setBusy, onImported }: {
  profile?: Profile;
  disabled: boolean;
  setBusy: (value: boolean) => void;
  onImported: (name: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  if (!isTauriDesktop()) return null;

  async function choose(folder: boolean) {
    if (disabled || working) return;
    setWorking(true);
    setBusy(true);
    setError("");
    try {
      const name = await LauncherBridge.importWorld(profile?.id ?? null, folder);
      if (name) {
        dialog.current?.close();
        onImported(name);
      }
    } catch (cause) {
      setError(String(cause));
    } finally {
      setWorking(false);
      setBusy(false);
    }
  }

  return <>
    <button className={button + " inline-flex items-center gap-2 hover:text-accent"} disabled={disabled}
      onClick={() => { setError(""); dialog.current?.showModal(); }}>
      <RepoIcon name="download" className="size-4" />Import world
    </button>
    <dialog ref={dialog} aria-label="Import world" onCancel={e => { if (working) e.preventDefault(); }}
      className="m-auto w-[min(92vw,26rem)] rounded-2xl border border-border bg-surface p-5 text-fg backdrop:bg-black/70">
      <h2 className="font-semibold">Import world</h2>
      <p className="my-3 break-words text-sm text-muted">
        {profile ? <>Add a playable copy to <strong>{profile.name}</strong>. Existing worlds stay intact.</>
          : "Add a ZIP backup to Saves. You can restore it into any profile."}
      </p>
      <p className="mb-4 text-xs text-muted">Choose a folder containing level.dat or a ZIP with one world. Up to 8 GiB unpacked.</p>
      {error && <p role="alert" className="mb-3 break-words text-sm text-red-400">{error}</p>}
      {working && <p role="status" className="mb-3 text-sm">Importing world…</p>}
      <div className="flex flex-wrap justify-end gap-2">
        <button className={button + " mr-auto"} disabled={working} onClick={() => dialog.current?.close()}>Cancel</button>
        <button className={button} disabled={disabled} onClick={() => void choose(true)}>Choose folder</button>
        <button className={button + " bg-accent text-accent-fg"} disabled={disabled} onClick={() => void choose(false)}>Choose ZIP</button>
      </div>
    </dialog>
  </>;
}

export function ProfileWorlds({ profile, running, openSaves, openMap, returnWorld }: { openMap: (world: string) => void; returnWorld: React.MutableRefObject<string | null>; profile: Profile; running: boolean; openSaves: () => void }) {
  const [menu, setMenu] = useState<{ x: number; y: number; keyboard: boolean; row: HTMLElement; world: ProfileWorld } | null>(null);
  function confirmDelete(name: string) {
    setPending(name); setBackup(true); setMessage(""); setError("");
  }
  const [worlds, setWorlds] = useState<ProfileWorld[]>([]);
  const [revision, refresh] = useState(0);
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState<string | null>(null);
  const [backup, setBackup] = useState(true);
  const locked = busy || running || !ready;
  useEffect(() => {
    let active = true;
    setPending(null);
    setReady(false);
    setError("");
    LauncherBridge.profileWorlds(profile.id).then(items => {
      if (active) { setWorlds(items); setReady(true); }
    }).catch(cause => { if (active) setError(String(cause)); });
    return () => { active = false; };
  }, [profile.id, running, revision]);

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
      setMessage(`Deleted ${name}.${backup ? " A copy is in Saves." : ""}`);
    } catch (cause) {
      setMessage("");
      setError(String(cause));
    } finally { setPending(null); setBusy(false); }
  }

  return <section className="space-y-4 rounded-2xl border border-border bg-surface p-4">
    {menu && <MapContextMenu {...menu} preview={!isTauriDesktop()} close={() => { setMenu(null); menu.row.focus(); }}
      items={[
        { label: "Open map", disabled: locked || !!pending || !isTauriDesktop(), action: () => openMap(menu.world.name) },
        { label: "Reveal folder", disabled: !isTauriDesktop(), action: () => void LauncherBridge.revealWorld(profile.id, menu.world.name).catch(e => setError(String(e))) },
        { label: "Back up to Saves", disabled: locked || !!pending, action: () => void save([menu.world]) },
        { label: "Delete…", disabled: locked || !!pending, action: () => confirmDelete(menu.world.name) },
      ]} />}
    <header className="flex flex-wrap items-center gap-2">
      <div className="mr-auto">
        <h2 className="font-semibold">Worlds{ready && <span className="ml-2 text-sm text-muted">{worlds.length}</span>}</h2>
        <p className="mt-1 text-xs text-muted">
          Save a ZIP backup to restore later in any profile.
        </p>
      </div>
      <ImportWorld profile={profile} disabled={locked || !!pending} setBusy={setBusy}
        onImported={name => { setMessage("Imported " + name + "."); refresh(n => n + 1); }} />
      <button className={button} disabled={busy} onClick={openSaves}>Open Saves</button>
      <button className="inline-flex items-center gap-2 rounded-xl bg-accent px-3 py-2 text-xs font-medium text-accent-fg disabled:opacity-50"
        disabled={locked || !!pending || !worlds.length} onClick={() => void save(worlds)}>
        <RepoIcon name="save" className="size-4" />Save all worlds
      </button>
    </header>
    {running && <p className="text-xs text-muted">Close the game to import, save or delete worlds.</p>}
    {error && <p role="alert" className="break-words text-sm text-red-400">{error}</p>}
    {!ready && <p role="status" className="py-6 text-center text-sm text-muted">Loading worlds…</p>}
    {ready && !worlds.length && <p className="py-6 text-center text-sm text-muted">No worlds yet. Create one in Minecraft, import a world or restore a copy from Saves.</p>}
    <div className="divide-y divide-border">
      {worlds.map(world => {
        return <article key={world.name} className="py-3 focus-visible:ring-1 focus-visible:ring-accent"
          tabIndex={0} aria-haspopup="menu"
          aria-keyshortcuts="Shift+F10" aria-expanded={menu?.world.name === world.name}
          ref={node => { if (node && returnWorld.current === world.name) { node.focus(); returnWorld.current = null; } }}
          onContextMenu={event => {
            if (pending) return;
            event.preventDefault();
            setMenu({ world, keyboard: false, row: event.currentTarget, x: event.clientX, y: event.clientY });
          }}
          onKeyDown={event => {
            if (pending || !(event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) return;
            event.preventDefault();
            const rect = event.currentTarget.getBoundingClientRect();
            setMenu({ world, keyboard: true, row: event.currentTarget, x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
          }}>
        <div className="flex flex-wrap items-center gap-3">
          {world.icon ? <img className="size-12 shrink-0 rounded-lg object-cover" src={world.icon} alt="" />
            : <span className="grid size-12 shrink-0 place-items-center rounded-lg bg-elevated text-muted"><RepoIcon name="world" className="size-6" /></span>}
          <div className="min-w-0 flex-1 basis-32">
            <h3 className="break-all text-sm font-medium">{world.name}</h3>
            <p className="mt-1 text-xs text-muted">Modified {formatRecordedDate(world.modified_at)}</p>
          </div>
          <div className="flex items-center gap-2">
            <button className={button + " inline-flex items-center gap-2 hover:text-accent"} aria-label={"Save " + world.name}
              disabled={locked || !!pending} onClick={() => void save([world])}>
              <RepoIcon name="save" className="size-4" />Save
            </button>
            <button className={button + " inline-flex items-center gap-2 text-red-400 hover:bg-red-500/10"} aria-label={"Delete " + world.name}
              disabled={locked || !!pending} onClick={() => confirmDelete(world.name)}>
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
  const [revision, refresh] = useState(0);
  const [ready, setReady] = useState(false);
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState<WorldSave | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    let active = true;
    LauncherBridge.listWorldSaves().then(items => {
      if (active) { setSaves(items); setReady(true); }
    }).catch(e => { if (active) setMessage(String(e)); });
    return () => { active = false; };
  }, [revision]);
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
  async function restore(id: string) {
    setBusy(true);
    try { setMessage("Restored as " + await LauncherBridge.restoreWorldSave(target, id)); }
    catch (error) { setMessage(String(error)); }
    finally { setBusy(false); }
  }
  return <section className="max-w-3xl space-y-4">
    <header className="flex flex-wrap items-center justify-between gap-3"><h1 className="launcher-heading text-3xl">Saves</h1>
      <div className="flex flex-wrap gap-2">
        <ImportWorld disabled={busy || !ready || !!pending} setBusy={setBusy}
          onImported={name => { setMessage(name + " imported into Saves."); refresh(n => n + 1); }} />
        {isTauriDesktop() && <button className={button} onClick={() => void LauncherBridge.openWorldSavesFolder().catch(e => setMessage(String(e)))}>Open ZIP folder</button>}
      </div>
    </header>
    {!ready && <p role="status" className="rounded-2xl bg-surface p-5 text-sm text-muted">Loading backups…</p>}
    {ready && !saves.length && <p className="rounded-2xl bg-surface p-5 text-sm text-muted">Open a profile and choose Worlds to save a backup here.</p>}
    {!!saves.length && <div className="flex flex-wrap items-center gap-3 text-sm"><span>Restore into</span>
      <Select label="Restore into" className={button} value={target} onChange={setTarget}
        items={profiles.length
          ? profiles.map(p => ({ value: p.id, label: p.name }))
          : [{ value: "", label: "Create a profile first" }]} /></div>}
    {saves.map(save => {
      return <article key={save.id}
        className="flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-surface p-4">
      <div className="min-w-0 max-w-full flex-1 space-y-1 break-words">
        <h2 className="font-medium">{save.world}</h2>
        <p className="text-xs text-muted">{save.profile} · {formatRecordedDate(save.created_at)}</p>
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
