import { CloudControls, cloudPreview } from "./CloudControls";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import { Check, ChevronLeft, ChevronRight, Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { invokeCommand, isTauriDesktop, LauncherBridge, LauncherError, RECONNECT_CODES } from "../lib/bridge";
import { getDefaultSteveSkinDataUrl } from "../lib/defaultSteve";
import {
  PANEL_TRANSITION,
  type LauncherStateSnapshot,
  type OfficialMojangCape,
  type SkinVariant,
  type WardrobeAssetKind,
  type WardrobeItem,
} from "../types/launcher";
import { RubberSegment } from "./RubberSegment";
import { SkinHead } from "./SkinHead";
import type { ToastOptions } from "../lib/notifications";
import { SkinEditor } from "./SkinEditor";
import { SkinViewer3D } from "./SkinViewer3D";

type Card = { item: WardrobeItem; cape?: undefined } | { cape: OfficialMojangCape; item?: WardrobeItem };
const textureKey = (url: string) => url.replace(/^http:/, "https:");

interface Props {
  state: LauncherStateSnapshot;
  onStateChange: (next: LauncherStateSnapshot) => void;
  /** A card with a bold title, and the message as its muted second line. */
  onToast: (msg: string, options?: ToastOptions) => void;
  onRefresh: (accountId: string, next: LauncherStateSnapshot) => void;
  onReconnect: () => void;
}

const CapeThumbnail: React.FC<{ src: string; alt: string }> = ({ src, alt }) => {
  const [textureAtlas, setTextureAtlas] = useState(false);
  return (
    <div className="relative aspect-[10/16] w-14 shrink-0 overflow-hidden rounded-md bg-elevated">
      <img
        key={src}
        src={src}
        alt={alt}
        onLoad={event => {
          const image = event.currentTarget;
          setTextureAtlas(image.naturalWidth >= 32 && image.naturalHeight >= 16
            && image.naturalWidth === image.naturalHeight * 2);
        }}
        className={textureAtlas
          ? "absolute left-[-10%] top-[-6.25%] max-w-none [image-rendering:pixelated]"
          : "h-full w-full object-contain [image-rendering:pixelated]"}
        style={textureAtlas ? { width: "640%", height: "200%" } : undefined}
      />
    </div>
  );
};

/**
 * The name a freshly saved cape gets. An untouched name becomes "Cape 1", then
 * "Cape 2"; a typed name is kept unless something already answers to it, in
 * which case the next free number is used rather than overwriting the old cape.
 */
const nextCapeName = (taken: string[], requested: string): string => {
  const used = new Set(taken.map((name) => name.trim().toLowerCase()));
  const wanted = requested.trim();
  const base = wanted.replace(/\s+\d+$/, "").trim() || "Cape";
  if (wanted && wanted.toLowerCase() !== "cape" && !used.has(wanted.toLowerCase())) return wanted;
  let index = 1;
  while (used.has(`${base} ${index}`.toLowerCase())) index += 1;
  return `${base} ${index}`;
};

export const WardrobeView: React.FC<Props> = ({ state, onStateChange, onToast, onRefresh, onReconnect }) => {
  const [rename, setRename] = useState<{ sha256: string; name: string } | null>(null);
  const [savingName, setSavingName] = useState(false);
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [retryingSkinSync, setRetryingSkinSync] = useState(false);
  const leftPanelRef = useRef<HTMLDivElement | null>(null);
  const collapseBtnRef = useRef<HTMLButtonElement | null>(null);
  const skinInputRef = useRef<HTMLInputElement | null>(null);
  const capeInputRef = useRef<HTMLInputElement | null>(null);
  const wardrobeReqSeqRef = useRef(0);
  const uploads = useRef<Partial<Record<WardrobeAssetKind, FileReader>>>({});
  // The newest snapshot handed to this view, so an async rename can merge
  // its one changed field into current state instead of applying its own
  // (possibly older) snapshot over a newer equip.
  const latestState = useRef(state);

  const [wave, setWave] = useState<{ accountId: string; request: number } | null>(null);
  // What the editor is working on: a new texture, or an existing wardrobe item
  // whose name and hash drive the "replace or keep" prompt on save.
  const [editor, setEditor] = useState<{
    kind: WardrobeAssetKind;
    initial: string | null;
    name?: string;
    sha256?: string;
    /** The wardrobe this edit belongs to, whatever the picker says at save time. */
    accountId?: string;
    /** The model the edited asset was saved with, so a save keeps it. */
    variant?: SkinVariant;
  } | null>(null);

  const activeAccount =
    state.accounts.find((a) => a.active) ?? state.accounts[0];
  const isMicrosoft = activeAccount?.account_type === "microsoft";

  const [reconnectFor, setReconnectFor] = useState<string | null>(null);
  const noteError = (accountId: string, error: unknown) => {
    if (error instanceof LauncherError && RECONNECT_CODES.has(error.code)) setReconnectFor(accountId);
  };

  const accountId = activeAccount?.id;
  // Imports also equip the file. A late read must not undo a newer choice.
  const cancelRead = (kind: WardrobeAssetKind) => {
    const reader = uploads.current[kind];
    if (!reader) return;
    delete uploads.current[kind];
    reader.onload = reader.onerror = null;
    reader.abort();
  };
  // Leaving the wardrobe unmounts this view, but must not discard writes the
  // backend already saved: their late snapshots still land in App state.
  // Only an account switch (separate cleanup below, while still mounted)
  // invalidates in-flight results, since a previous player's snapshot
  // carries their old active-account flags.
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  useEffect(() => () => {
    if (mountedRef.current) ++wardrobeReqSeqRef.current;
    cancelRead("skin");
    cancelRead("cape");
  }, [accountId]);
  const [loadingAppearance, setLoadingAppearance] = useState(false);
  const [applying, setApplying] = useState<Record<string, number>>({});
  const remote = async <T,>(accountId: string, request: Promise<T>): Promise<T> => {
    const step = (delta: number) => setApplying(counts => {
      const next = { ...counts, [accountId]: (counts[accountId] ?? 0) + delta };
      if (next[accountId] <= 0) delete next[accountId];
      return next;
    });
    step(1);
    try {
      return await request;
    } finally {
      step(-1);
    }
  };
  const applyingHere = activeAccount ? (applying[activeAccount.id] ?? 0) > 0 : false;
  const callbacks = useRef({onRefresh, onToast, noteError});
  callbacks.current = {onRefresh, onToast, noteError};
  latestState.current = state;
  useEffect(() => {
    if (!accountId || !isMicrosoft || !isTauriDesktop()) return;
    let current = true;
    const seq = wardrobeReqSeqRef.current;
    setLoadingAppearance(true);
    invokeCommand<LauncherStateSnapshot>("refresh_wardrobe", {accountId})
      .then(next => {
        if (!current) return;
        setReconnectFor(id => id === accountId ? null : id);
        if (seq === wardrobeReqSeqRef.current) callbacks.current.onRefresh(accountId, next);
      })
      .catch(error => {
        if (!current) return;
        callbacks.current.noteError(accountId, error);
        callbacks.current.onToast(String(error), { tone: "error" });
      })
      .finally(() => { if (current) setLoadingAppearance(false); });
    return () => { current = false; };
  }, [accountId, isMicrosoft]);
  const skinVariant = activeAccount?.skin_variant ?? "classic";

  const steveDataUrl = useMemo(() => getDefaultSteveSkinDataUrl(), []);

  const allSkins = state.wardrobe.filter(w => w.kind === "skin");
  const savedSkins = allSkins.filter(w => w.preview_data_url !== steveDataUrl);
  const activeSkinUrl = allSkins.find(s => s.sha256 === activeAccount?.skin_sha256)?.preview_data_url ?? null;
  const custom = activeAccount?.custom_cape_sha256;
  const official = activeAccount?.official_cape_id;
  const cards = useMemo(() => {
    const local = new Map(state.wardrobe.filter(w => w.kind === "cape").map(w => [w.sha256, w]));
    const byUrl = new Map<string, WardrobeItem>();
    for (const item of local.values()) if (item.cape_url) byUrl.set(textureKey(item.cape_url), item);
    const cards: Card[] = [];
    const seen = new Map<string, Card>();
    for (const cape of isMicrosoft ? activeAccount.official_capes : []) {
      const texture = textureKey(cape.url);
      const duplicate = seen.get(cape.id) ?? (texture && seen.get(texture));
      if (duplicate) {
        if (cape.id === official) duplicate.cape = cape;
        continue;
      }
      // Before source URLs were saved, the texture digest was the only cache key.
      const digest = /^https:\/\/textures\.minecraft\.net\/texture\/([a-f0-9]{64})$/i.exec(texture)?.[1].toLowerCase();
      const cached = byUrl.get(texture) ?? (digest ? local.get(digest) : undefined);
      const item = cached && local.delete(cached.sha256) ? cached : undefined;
      const card = {cape, item};
      cards.push(card);
      seen.set(cape.id, card);
      if (texture) seen.set(texture, card);
    }
    for (const item of local.values()) cards.push({item});
    return cards;
  }, [state.wardrobe, activeAccount, isMicrosoft, official]);
  const equipped = cards.find(({item, cape}) => custom ? item?.sha256 === custom : official && cape?.id === official);
  const activeCapeUrl = equipped?.item?.preview_data_url ?? equipped?.cape?.url ?? null;

  const applyIfCurrent = (reqId: number, next: LauncherStateSnapshot, skinOwner?: string) => {
    if (wardrobeReqSeqRef.current !== reqId) return;
    if (!mountedRef.current) {
      // The view is gone, so `next` may predate an account switch made after
      // leaving: landing it verbatim would resurrect the previous player as
      // active. The backend already saved this write, so re-reading state
      // lands a snapshot that includes both the write and any later switch.
      void LauncherBridge.getState().then(fresh => {
        if (wardrobeReqSeqRef.current === reqId) onStateChange(fresh);
      }).catch(() => { /* Keep App state; the next mount reconciles. */ });
      return;
    }
    onStateChange(next);
    if (skinOwner) {
      setWave({ accountId: skinOwner, request: reqId });
      setReconnectFor(id => id === skinOwner ? null : id);
    }
  };

  const refreshLatestStateAfterSyncError = async (reqId: number, err: unknown, owner = activeAccount) => {
    if (owner) noteError(owner.id, err);
    onToast(String(err), { tone: "error" });
    // A local save may have succeeded before the upload failed. The saved
    // pending flag determines whether there is actually a skin to retry.
    try {
      applyIfCurrent(reqId, await LauncherBridge.getState());
    } catch {
      // Keep the last known snapshot if storage is unavailable.
    }
  };

  const handleToggleCollapse = () => {
    if (!leftCollapsed && leftPanelRef.current?.contains(document.activeElement)) collapseBtnRef.current?.focus();
    setLeftCollapsed(value => !value);
  };

  const handleUploadPng = (
    e: React.ChangeEvent<HTMLInputElement>,
    kind: WardrobeAssetKind
  ) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    // Choosing a replacement file supersedes any read already running, even
    // when the replacement itself is rejected below.
    cancelRead(kind);
    if (!activeAccount) return onToast("Add an account in Settings before importing a " + kind + ".", { tone: "error" });
    if (file.size > 1024 * 1024) return onToast("Choose a PNG up to 1 MiB.", { tone: "error" });
    const reader = new FileReader();
    uploads.current[kind] = reader;
    reader.onerror = () => {
      delete uploads.current[kind];
      onToast("Could not read this PNG. Choose the file again.", { tone: "error" });
    };
    reader.onload = async () => {
      delete uploads.current[kind];
      const reqId = ++wardrobeReqSeqRef.current;
      try {
        const b64 = String(reader.result || "");
        const cleanName = file.name.replace(/\.png$/i, "");
        const next = await remote(activeAccount.id, LauncherBridge.importAndEquipWardrobePng(
          activeAccount.id,
          cleanName,
          b64,
          kind,
          skinVariant
        ));
        applyIfCurrent(reqId, next, kind === "skin" ? activeAccount.id : undefined);
        const equipped = next.accounts.find(account => account.id === activeAccount.id);
        const hash = kind === "skin" ? equipped?.skin_sha256 : equipped?.custom_cape_sha256;
        const name = next.wardrobe.find(item => item.kind === kind && item.sha256 === hash)?.name;
        onToast(
          `${name ?? cleanName} is in the wardrobe.`,
          { title: `Added to ${kind === "cape" ? "capes" : "skins"}`, tone: "success" }
        );
      } catch (err) {
        await refreshLatestStateAfterSyncError(reqId, err);
      }
    };
    reader.readAsDataURL(file);
  };

  const handleEditorSave = async (png: string, replace: boolean, chosenVariant: SkinVariant, requested: string) => {
    const session = editor;
    if (!activeAccount || !session) throw new Error("Select a Minecraft account before saving.");
    // The account picker stays usable while the editor is open, so a save has to
    // land in the wardrobe the edit started in rather than on whoever happens to
    // be active by the time Save is pressed.
    const owner = session.accountId ? state.accounts.find(a => a.id === session.accountId) : activeAccount;
    if (!owner) throw new Error("The original account is unavailable. Export the PNG to keep your edits.");
    const reqId = ++wardrobeReqSeqRef.current;
    const kind = session.kind;
    cancelRead(kind);
    // A cape is never overwritten. Saving the one you opened lands beside it as
    // "Cape 2", the way a copy would, so an afternoon of tweaking never costs
    // the cape you started from.
    const name = kind === "cape"
      ? nextCapeName(cards.map(({item, cape}) => cape ? cape.alias : item.name), requested)
      : requested || session.name || "skin";
    const shouldReplace = kind === "skin" && replace;
    // The editor decides the model: it shows Steve and Alex, and an edited asset
    // opens on the model it was saved with.
    const variant = chosenVariant ?? session.variant ?? skinVariant;
    try {
      let next = await remote(owner.id, LauncherBridge.importAndEquipWardrobePng(
        owner.id,
        name,
        png,
        kind,
        variant
      ));
      // Wardrobe entries are addressed by their content hash, so an unchanged
      // texture lands on the same entry — deleting "the old one" would delete
      // what was just saved. Only drop a hash that actually differs.
      const equipped = next.accounts.find(account => account.id === owner.id);
      const saved = kind === "skin" ? equipped?.skin_sha256 : equipped?.custom_cape_sha256;
      // The backend numbers new skins and reuses matching hashes. Never
      // rename an unrelated existing skin when a texture is deduplicated.
      const fresh = !allSkins.some(item => item.sha256 === saved);
      if (kind === "skin" && saved && requested && (fresh || (shouldReplace && saved === session.sha256))) {
        try {
          next = await remote(owner.id, LauncherBridge.renameWardrobeSkin(saved, requested));
        } catch {
          onToast("Skin saved, but the name could not be changed.", { tone: "info" });
        }
      }
      if (shouldReplace && session.sha256 && saved && saved !== session.sha256) {
        // Another account may still be wearing the texture being replaced, and
        // removing it would blank that account's skin without a word.
        const stillWorn = next.accounts.some(account => account.id !== owner.id
          && account.skin_sha256 === session.sha256);
        if (!stillWorn) {
          next = await remote(owner.id, LauncherBridge.removeWardrobeItem(session.sha256, kind));
        }
      }
      applyIfCurrent(reqId, next, kind === "skin" ? owner.id : undefined);
      // A slow save must only close the session that started it: the player can
      // have opened another editor and started painting in the meantime.
      setEditor(current => current === session ? null : current);
      const savedName = next.wardrobe.find(item => item.sha256 === saved && item.kind === kind)?.name ?? name;
      const elsewhere = owner.id !== activeAccount.id ? ` in ${owner.username}'s wardrobe` : "";
      onToast(
        `${savedName} is in the wardrobe${elsewhere}.`,
        { title: shouldReplace ? `Replaced ${name}` : `${kind === "cape" ? "Cape" : "Skin"} saved`, tone: "success" }
      );
    } catch (err) {
      await refreshLatestStateAfterSyncError(reqId, err, owner);
      throw err;
    }
  };

  const selectItem = async (
    action: (id: string) => Promise<LauncherStateSnapshot>,
    kind: "skin" | "cape" | "official",
  ) => {
    if (!accountId) return;
    cancelRead(kind === "official" ? "cape" : kind);
    const reqId = ++wardrobeReqSeqRef.current;
    try {
      const request = action(accountId);
      const next = kind === "cape" ? await request : await remote(accountId, request);
      applyIfCurrent(reqId, next, kind === "skin" ? accountId : undefined);
      if (reqId === wardrobeReqSeqRef.current && kind === "official") setReconnectFor(id => id === accountId ? null : id);
    } catch (err) {
      await refreshLatestStateAfterSyncError(reqId, err);
    }
  };

  const handleEquipDefaultSteve = () => selectItem(id =>
    LauncherBridge.importAndEquipWardrobePng(id, "Steve", steveDataUrl, "skin", skinVariant), "skin");
  const handleEquipSkin = (hash: string, variant: SkinVariant) => selectItem(id =>
    LauncherBridge.equipExistingWardrobeItem(id, hash, "skin", variant), "skin");
  const handleEquipCape = (hash: string) => selectItem(id =>
    LauncherBridge.equipExistingWardrobeItem(id, hash, "cape", skinVariant), "cape");
  const selectOfficial = (cape: string | null) => selectItem(id =>
    LauncherBridge.selectOfficialCape(id, cape), "official");

  const handleRetrySkinSync = async () => {
    if (!activeAccount?.pending_skin_upload || !activeAccount.skin_sha256 || retryingSkinSync) return;
    setRetryingSkinSync(true);
    try {
      await handleEquipSkin(activeAccount.skin_sha256, skinVariant);
    } finally {
      setRetryingSkinSync(false);
    }
  };

  const handleRemoveAsset = async (
    e: React.MouseEvent,
    sha256: string,
    kind: WardrobeAssetKind
  ) => {
    e.stopPropagation();
    const reqId = ++wardrobeReqSeqRef.current;
    try {
      const next = await LauncherBridge.removeWardrobeItem(sha256, kind);
      applyIfCurrent(reqId, next);
    } catch (err) {
      onToast(String(err), { tone: "error" });
    }
  };

  useEffect(() => {
    if (leftCollapsed) return;

    let frame: number | null = null;
    let pointerX = 0;
    let pointerY = 0;

    const rotateHeads = () => {
      frame = null;
      const heads = Array.from(
        leftPanelRef.current?.querySelectorAll<HTMLElement>("[data-skin-head]") ?? []
      );
      const angles = heads.map((head) => {
        const { x, y, width, height } = head.parentElement!.getBoundingClientRect();
        return {
          yaw: Math.atan((pointerX - x - width / 2) / 80) * 34,
          pitch: -Math.atan((pointerY - y - height / 2) / 80) * 28,
        };
      });
      heads.forEach((head, index) => {
        head.style.setProperty("--head-yaw", `${angles[index].yaw}deg`);
        head.style.setProperty("--head-pitch", `${angles[index].pitch}deg`);
      });
    };

    const trackPointer = (event: PointerEvent) => {
      if (event.pointerType === "touch") return;
      pointerX = event.clientX;
      pointerY = event.clientY;
      frame ??= window.requestAnimationFrame(rotateHeads);
    };

    window.addEventListener("pointermove", trackPointer, { passive: true });
    return () => {
      window.removeEventListener("pointermove", trackPointer);
      if (frame !== null) window.cancelAnimationFrame(frame);
    };
  }, [leftCollapsed]);

  const steveSelected =
    (!isMicrosoft && !activeAccount?.skin_sha256) || activeSkinUrl === steveDataUrl;

  // The editor is a screen of its own rather than a dialog over the wardrobe.
  // Returning early unmounts the wardrobe's 3D player, so only one WebGL
  // context is ever alive.
  if (editor) {
    return (
      <SkinEditor
        recoveryScope={JSON.stringify([editor.accountId, editor.sha256 ?? "new"])}
        kind={editor.kind}
        initial={editor.initial}
        sourceName={editor.name}
        initialVariant={editor.variant ?? skinVariant}
        onSave={handleEditorSave}
        onClose={() => setEditor(null)}
      />
    );
  }

  const sectionHeader = (kind: WardrobeAssetKind, input: React.RefObject<HTMLInputElement>) => (
    <div className="h-11 shrink-0 px-4 flex items-center justify-between gap-2">
      <span className="text-xs font-semibold tracking-tight">{kind === "skin" ? "Skins" : "Capes"}</span>
      <div className="flex items-center gap-1.5">
        {(cloudPreview || state.settings.cloud_api_base_url) && activeAccount && <CloudControls key={activeAccount.id + kind} account={activeAccount}
          wardrobe={{kind, items: state.wardrobe, onChange: next => {
            cancelRead(kind);
            ++wardrobeReqSeqRef.current;
            onStateChange(next);
          }}}/>}
        <input ref={input} type="file" accept="image/png" className="hidden" onChange={e => handleUploadPng(e, kind)} />
        <button type="button" onClick={() => setEditor({ kind, initial: kind === "skin" ? steveDataUrl : null, accountId })}
          className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border text-fg text-[11px] font-semibold">
          <Pencil className="w-3.5 h-3.5" /> Create {kind}
        </button>
        <button type="button" onClick={() => input.current?.click()}
          className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-fg text-bg text-[11px] font-semibold">
          <Plus className="w-3.5 h-3.5" /> Add
        </button>
      </div>
    </div>
  );

  const renderItem = ({item, cape}: Card) => {
    const kind = item?.kind ?? "cape";
    const sha256 = item?.sha256;
    const name = cape ? cape.alias : item.name;
    const initial = item?.preview_data_url ?? cape?.url ?? "";
    const skin = item?.kind === "skin";
    const selected = skin ? sha256 === activeAccount?.skin_sha256
      : !!equipped && (cape ? equipped.cape === cape : equipped.item === item);
    // Other players can wear the same texture with a different arm model.
    const model = skin && !selected ? item.variant : skinVariant;
    const equip = () => cape ? selectOfficial(cape.id)
      : skin ? handleEquipSkin(item.sha256, model) : handleEquipCape(item.sha256);
    const shape = skin ? "rounded-2xl" : "rounded-xl min-h-[158px] justify-center";
    const surface = selected
      ? (skin ? "border-accent/60 bg-accent/10" : "border-accent bg-elevated")
      : (skin ? "border-border/70 bg-surface shadow-sm hover:-translate-y-px hover:border-border hover:bg-elevated"
          : "border-border bg-surface shadow-sm hover:-translate-y-px hover:border-fg/40");
    return (
      <div key={cape ? "official-" + cape.id : sha256} role="button" tabIndex={0} aria-pressed={selected}
        className={`group relative cursor-pointer p-2.5 border pressable flex flex-col items-center gap-2 ${shape} ${surface}`}
        onClick={equip} onKeyDown={e => {
          if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
            e.preventDefault();
            void equip();
          }
        }}>
        {item && !cape && <button type="button" aria-label={`Remove ${name}`} onClick={e => void handleRemoveAsset(e, item.sha256, kind)}
          className="opacity-0 group-hover:opacity-100 focus:opacity-100 absolute top-1.5 right-1.5 p-1 rounded-md bg-bg/85 border border-border text-muted hover:text-fg transition-opacity">
          <Trash2 className="w-3 h-3" />
        </button>}
        {item && <button type="button" aria-label={`Edit ${name}`} onClick={e => {
          e.stopPropagation();
          setEditor({ kind, initial, name, sha256, accountId, variant: skin ? model : undefined });
        }} className="absolute bottom-1.5 right-1.5 rounded-md border border-border bg-bg/85 p-1 text-muted hover:text-fg">
          <Pencil className="w-3 h-3" />
        </button>}
        {skin ? <>
          {selected && <Check aria-hidden="true" className="absolute left-2 top-2 size-3.5 text-accent" />}
          <SkinHead skinUrl={initial} plate />
          {rename?.sha256 === item.sha256 ? <form className="flex w-full flex-wrap justify-center gap-1"
            onClick={event => event.stopPropagation()} onSubmit={async event => {
              event.preventDefault();
              if (savingName || !rename.name.trim()) return;
              const seqAtSubmit = wardrobeReqSeqRef.current;
              setSavingName(true);
              try {
                const renamed = await LauncherBridge.renameWardrobeSkin(item.sha256, rename.name);
                const renamedName = renamed.wardrobe.find(w => w.kind === "skin" && w.sha256 === item.sha256)?.name;
                // A rename must not strand an equip still in flight: equip
                // can wait on the native sync lock (e.g. behind a wardrobe
                // refresh) while rename runs unlocked and returns the older
                // selection. So do not bump the request sequence (that would
                // make the equip's result stale); merge only the renamed
                // field into the latest snapshot and let the equip land on
                // top of it. The sequence check still drops the merge after
                // an account switch or any newer wardrobe action; after
                // unmount there is no newer local snapshot, so the backend's
                // renamed snapshot lands as-is.
                if (renamedName && wardrobeReqSeqRef.current === seqAtSubmit) {
                  if (mountedRef.current) {
                    const latest = latestState.current;
                    onStateChange({
                      ...latest,
                      wardrobe: latest.wardrobe.map(w => w.kind === "skin" && w.sha256 === item.sha256 ? {...w, name: renamedName} : w),
                    });
                  } else applyIfCurrent(seqAtSubmit, renamed);
                }
                setRename(null);
              } catch (error) { onToast(String(error), { tone: "error" }); }
              finally { setSavingName(false); }
            }}>
            <input autoFocus aria-label="Skin name" value={rename.name} maxLength={64} disabled={savingName}
              className="w-full rounded bg-elevated px-1 py-1 text-xs" onChange={event => setRename({ sha256: item.sha256, name: event.target.value })} />
            <button type="submit" disabled={savingName} className="text-xs">Save</button>
            <button type="button" disabled={savingName} className="text-xs text-muted" onClick={() => setRename(null)}>Cancel</button>
          </form> : <>
            <span className="w-full truncate text-center text-[11px] font-medium">{item.name}</span>
            <button type="button" disabled={savingName} aria-label={`Rename ${item.name}`} className="text-[11px] text-muted hover:text-fg disabled:opacity-50"
              onClick={event => { event.stopPropagation(); setRename({ sha256: item.sha256, name: item.name }); }}>Rename</button>
          </>}
        </> : <>
          {initial ? <CapeThumbnail src={initial} alt={name} /> : <span className="text-xs text-muted">CAPE</span>}
          <span className="text-[11px] font-medium truncate w-full text-center">{name}</span>
          {selected && <span className="rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-fg">Equipped</span>}
        </>}
      </div>
    );
  };

  return (
    <div className="wardrobe-frame relative flex overflow-hidden">
      {/* LEFT 50% (Collapsible): Vertical 50/50 Split -> Top Skins / Bottom Capes */}
      <motion.div
        ref={leftPanelRef}
        aria-hidden={leftCollapsed}
        initial={false}
        animate={{
          width: leftCollapsed ? "0%" : "50%",
          opacity: leftCollapsed ? 0 : 1,
        }}
        transition={PANEL_TRANSITION}
        className={`h-full flex flex-col overflow-hidden ${
          leftCollapsed ? "pointer-events-none" : ""
        }`}
      >
        {!leftCollapsed && (
          <>
            {/* TOP 50%: SKINS */}
            <section className="h-1/2 min-h-0 flex flex-col">
              {sectionHeader("skin", skinInputRef)}
              <div className="flex-1 min-h-0 overflow-y-auto p-3">
                <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5">
                  {/* Default Steve Card */}
                  {(!isMicrosoft || steveSelected) && <button
                    type="button"
                    onClick={() => void handleEquipDefaultSteve()}
                    aria-pressed={steveSelected}
                    className={`p-2.5 relative rounded-2xl border text-left pressable flex flex-col items-center gap-2 ${
                      steveSelected
                        ? "border-accent/60 bg-accent/10"
                        : "border-border/70 bg-surface shadow-sm hover:-translate-y-px hover:border-border hover:bg-elevated"
                    }`}
                  >
                    {steveSelected && <Check aria-hidden="true" className="absolute left-2 top-2 size-3.5 text-accent" />}
                    <SkinHead skinUrl={steveDataUrl} plate />
                    <span className="text-[11px] font-medium truncate w-full text-center">
                      Steve
                    </span>
                  </button>}

                  {/* Saved Skins */}
                  {savedSkins.map(item => renderItem({item}))}
                </div>
              </div>
            </section>

            {/* BOTTOM 50%: CAPES */}
            <section className="h-1/2 min-h-0 flex flex-col pt-3">
              {sectionHeader("cape", capeInputRef)}
              <div className="flex-1 min-h-0 overflow-y-auto p-3">
                <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5">
                  {/* No Cape Option */}
                  <button
                    type="button"
                    onClick={() => {
                      // Even when no cape is equipped (so no write follows),
                      // a pending cape read must not land after this choice.
                      cancelRead("cape");
                      // The official command clears both selections in one write.
                      if (isMicrosoft && activeAccount.official_cape_id) void selectOfficial(null);
                      else if (activeAccount?.custom_cape_sha256) void handleEquipCape("");
                    }}
                    className={`p-2.5 rounded-xl border pressable flex flex-col items-center justify-center gap-2 min-h-[158px] ${
                      !activeAccount?.custom_cape_sha256 &&
                      !activeAccount?.official_cape_id
                        ? "border-fg bg-elevated"
                        : "border-border bg-surface shadow-sm hover:-translate-y-px hover:border-fg/40"
                    }`}
                  >
                    <span className="text-[11px] font-medium">None</span>
                  </button>

                  {cards.map(renderItem)}
                </div>
              </div>
            </section>
          </>
        )}
      </motion.div>

      {/* SIDE COLLAPSE / EXPAND BUTTON + RIGHT 50% (Expands to 100% when Left is collapsed): 3D ROTATABLE CHARACTER */}
      <div className="relative flex-1 h-full min-w-0 wardrobe-scene">
        <button
          ref={collapseBtnRef}
          type="button"
          aria-label={leftCollapsed ? "Expand skins and capes" : "Collapse skins and capes"}
          onClick={handleToggleCollapse}
          className="absolute left-2 top-1/2 -translate-y-1/2 z-20 w-7 h-14 rounded-xl bg-surface flex items-center justify-center text-muted hover:text-fg shadow-md transition-colors"
        >
          {leftCollapsed ? (
            <ChevronRight className="w-4 h-4" />
          ) : (
            <ChevronLeft className="w-4 h-4" />
          )}
        </button>

        <div className="absolute top-4 right-4 z-20 flex items-center gap-2 rounded-xl p-1.5">
          {isMicrosoft && applyingHere && (
            <span role="status" className="inline-flex items-center gap-1.5 rounded-lg bg-surface px-2.5 py-1.5 text-xs font-medium text-muted shadow-sm">
              <RefreshCw className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
              Applying to Minecraft…
            </span>
          )}
          {isMicrosoft && activeAccount && reconnectFor === activeAccount.id && (
            <button
              type="button"
              onClick={onReconnect}
              className="inline-flex items-center gap-1.5 rounded-lg bg-accent px-2.5 py-1.5 text-xs font-semibold text-accent-fg shadow-sm"
            >
              Reconnect account
            </button>
          )}
          {isMicrosoft && activeAccount.pending_skin_upload && activeAccount.skin_sha256 && (
            <button
              type="button"
              disabled={retryingSkinSync || !activeAccount}
              onClick={() => void handleRetrySkinSync()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-surface px-2.5 py-1.5 text-xs font-medium text-fg shadow-sm hover:bg-elevated disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${retryingSkinSync ? "animate-spin" : ""}`} />
              Retry sync
            </button>
          )}
          <span className="pl-1.5 text-xs font-medium text-muted">Arm model</span>
          <RubberSegment
            label="Skin arm model"
            items={[{ value: "classic", label: "Wide" }, { value: "slim", label: "Slim" }]}
            value={skinVariant}
            disabled={!activeAccount || retryingSkinSync || (isMicrosoft && (loadingAppearance || !activeSkinUrl))}
            onChange={variant => { if (variant !== skinVariant) void handleEquipSkin(activeAccount?.skin_sha256 ?? "", variant); }}
          />
        </div>

        {isMicrosoft && !activeSkinUrl ? loadingAppearance ? <div role="status" className="m-auto text-sm text-muted">Loading skin…</div> : <div role="status" className="m-auto text-sm text-muted">Minecraft skin unavailable</div> : <SkinViewer3D
          skinUrl={activeSkinUrl}
          capeUrl={activeCapeUrl}
          waveRequest={wave && wave.accountId === activeAccount?.id ? wave.request : 0}
          variant={skinVariant}
          onDecodeError={onToast}
          allowSteveFallback={!isMicrosoft}
        />}
      </div>

    </div>
  );
};

export default WardrobeView;
