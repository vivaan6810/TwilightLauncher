import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import { Check, ChevronLeft, ChevronRight, Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { invokeCommand, isTauriDesktop, LauncherBridge, LauncherError, RECONNECT_CODES } from "../lib/bridge";
import { getDefaultSteveSkinDataUrl } from "../lib/defaultSteve";
import {
  PANEL_TRANSITION,
  type Account,
  type LauncherStateSnapshot,
  type SkinVariant,
  type WardrobeAssetKind,
} from "../types/launcher";
import { RubberSegment } from "./RubberSegment";
import { SkinHead } from "./SkinHead";
import type { ToastOptions } from "../lib/notifications";
import { SkinEditor } from "./SkinEditor";
import { SkinViewer3D } from "./SkinViewer3D";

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
  const [renderLeftContent, setRenderLeftContent] = useState(true);
  /** The account that still owes a skin upload; null when nothing is pending. */
  const [pendingSkinSyncRetry, setPendingSkinSyncRetry] = useState<string | null>(null);
  const [retryingSkinSync, setRetryingSkinSync] = useState(false);
  const leftPanelRef = useRef<HTMLDivElement | null>(null);
  const collapseBtnRef = useRef<HTMLButtonElement | null>(null);
  const skinInputRef = useRef<HTMLInputElement | null>(null);
  const capeInputRef = useRef<HTMLInputElement | null>(null);
  const wardrobeReqSeqRef = useRef(0);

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

  useEffect(() => {
    setPendingSkinSyncRetry(null);
  }, [activeAccount?.id]);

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
  useEffect(() => {
    if (!activeAccount || !isMicrosoft || !isTauriDesktop()) return;
    let current = true;
    const seq = wardrobeReqSeqRef.current;
    setLoadingAppearance(true);
    const accountId = activeAccount.id;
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
  }, [activeAccount?.id, isMicrosoft]);
  const skinVariant = activeAccount?.skin_variant ?? "classic";

  const steveDataUrl = useMemo(() => getDefaultSteveSkinDataUrl(), []);

  const allSkins = useMemo(
    () => state.wardrobe.filter((w) => w.kind === "skin"),
    [state.wardrobe]
  );
  const savedSkins = useMemo(
    () => allSkins.filter((w) => w.preview_data_url !== steveDataUrl),
    [allSkins, steveDataUrl]
  );
  const savedCapes = useMemo(
    () => state.wardrobe.filter((w) => w.kind === "cape"),
    [state.wardrobe]
  );

  const activeSkinUrl = useMemo(() => {
    if (!activeAccount?.skin_sha256) return null;
    return (
      allSkins.find((s) => s.sha256 === activeAccount.skin_sha256)
        ?.preview_data_url ?? null
    );
  }, [activeAccount?.skin_sha256, allSkins]);

  const activeCapeUrl = useMemo(() => {
    if (!activeAccount) return null;
    if (activeAccount.custom_cape_sha256) {
      return (
        savedCapes.find((c) => c.sha256 === activeAccount.custom_cape_sha256)
          ?.preview_data_url ?? null
      );
    }
    if (activeAccount.official_cape_id) {
      return (
        activeAccount.official_capes.find(
          (c) => c.id === activeAccount.official_cape_id
        )?.url ?? null
      );
    }
    return null;
  }, [activeAccount, isMicrosoft, savedCapes]);

  const applyIfCurrent = (reqId: number, next: LauncherStateSnapshot, equippedSkin = false) => {
    if (wardrobeReqSeqRef.current === reqId) {
      onStateChange(next);
      if (activeAccount) setReconnectFor(id => id === activeAccount.id ? null : id);
      if (equippedSkin && activeAccount) {
        setPendingSkinSyncRetry(null);
        setWave({ accountId: activeAccount.id, request: reqId });
      }
    }
  };

  const refreshLatestStateAfterSyncError = async (
    reqId: number,
    err: unknown,
    markSkinRetry = false,
    /** Whose upload failed: the retry has to belong to that account. */
    account: Account | undefined = activeAccount
  ) => {
    const message = String(err);
    if (account) noteError(account.id, err);
    onToast(message, { tone: "error" });
    if (markSkinRetry && account?.account_type === "microsoft") {
      setPendingSkinSyncRetry(account.id);
    }
    try {
      const latest = await LauncherBridge.getState();
      applyIfCurrent(reqId, latest);
    } catch {
      // ignore fallback read failure
    }
  };

  const handleToggleCollapse = () => {
    if (!leftCollapsed) {
      if (
        typeof document !== "undefined" &&
        leftPanelRef.current?.contains(document.activeElement)
      ) {
        collapseBtnRef.current?.focus();
      }
      setLeftCollapsed(true);
    } else {
      setRenderLeftContent(true);
      setLeftCollapsed(false);
    }
  };

  const handleUploadPng = (
    e: React.ChangeEvent<HTMLInputElement>,
    kind: WardrobeAssetKind
  ) => {
    const file = e.target.files?.[0];
    if (!file || !activeAccount) return;
    const reader = new FileReader();
    reader.onload = async () => {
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
        applyIfCurrent(reqId, next, kind === "skin");
        const equipped = next.accounts.find(account => account.id === activeAccount.id);
        const hash = kind === "skin" ? equipped?.skin_sha256 : equipped?.custom_cape_sha256;
        const name = next.wardrobe.find(item => item.kind === kind && item.sha256 === hash)?.name;
        onToast(
          `${name ?? cleanName} is in the wardrobe.`,
          { title: `Added to ${kind === "cape" ? "capes" : "skins"}`, tone: "success" }
        );
      } catch (err) {
        await refreshLatestStateAfterSyncError(reqId, err, kind === "skin");
      }
    };
    reader.readAsDataURL(file);
    e.target.value = "";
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
    // A cape is never overwritten. Saving the one you opened lands beside it as
    // "Cape 2", the way a copy would, so an afternoon of tweaking never costs
    // the cape you started from.
    const name = kind === "cape"
      ? nextCapeName(savedCapes.map((cape) => cape.name), requested)
      : requested || session.name || "skin";
    const shouldReplace = kind === "cape" ? false : replace;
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
      if (kind === "skin" && saved && requested && (fresh || (shouldReplace && saved === session.sha256))
          && (shouldReplace || requested !== session.name)) {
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
          && (kind === "skin" ? account.skin_sha256 : account.custom_cape_sha256) === session.sha256);
        if (!stillWorn) {
          next = await remote(owner.id, LauncherBridge.removeWardrobeItem(session.sha256, kind));
        }
      }
      applyIfCurrent(reqId, next, kind === "skin");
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
      await refreshLatestStateAfterSyncError(reqId, err, kind === "skin", owner);
      throw err;
    }
  };

  const handleEquipDefaultSteve = async () => {
    if (!activeAccount) return;
    const reqId = ++wardrobeReqSeqRef.current;
    try {
      const next = await remote(activeAccount.id, LauncherBridge.importAndEquipWardrobePng(
        activeAccount.id,
        "Steve",
        steveDataUrl,
        "skin",
        skinVariant
      ));
      applyIfCurrent(reqId, next, true);
    } catch (err) {
      await refreshLatestStateAfterSyncError(reqId, err, true);
    }
  };

  const handleEquipSkin = async (sha256: string, variant: SkinVariant): Promise<boolean> => {
    if (!activeAccount) return false;
    const reqId = ++wardrobeReqSeqRef.current;
    try {
      const next = await remote(activeAccount.id, LauncherBridge.equipExistingWardrobeItem(
        activeAccount.id,
        sha256,
        "skin",
        variant
      ));
      applyIfCurrent(reqId, next, true);
      return true;
    } catch (err) {
      await refreshLatestStateAfterSyncError(reqId, err, true);
      return false;
    }
  };

  const handleSwitchVariant = async (nextVariant: SkinVariant) => {
    if (nextVariant === skinVariant && !pendingSkinSyncRetry) return;
    await handleEquipSkin(activeAccount?.skin_sha256 ?? "", nextVariant);
  };

  const handleRetrySkinSync = async () => {
    if (!activeAccount || retryingSkinSync) return;
    // A retry belongs to the account that owes an upload: either the one whose
    // save failed here, or the one the server says still has a pending upload.
    // Another account's notice must not turn this button into a no-op.
    if (pendingSkinSyncRetry !== activeAccount.id && !activeAccount.pending_skin_upload) return;
    setRetryingSkinSync(true);
    try {
      if (await handleEquipSkin(activeAccount.skin_sha256 ?? "", skinVariant)
        && pendingSkinSyncRetry === activeAccount.id) {
        setPendingSkinSyncRetry(null);
      }
    } finally {
      setRetryingSkinSync(false);
    }
  };

  const handleEquipCape = async (sha256: string) => {
    if (!activeAccount) return;
    const reqId = ++wardrobeReqSeqRef.current;
    try {
      const next = await LauncherBridge.equipExistingWardrobeItem(
        activeAccount.id,
        sha256,
        "cape",
        skinVariant
      );
      applyIfCurrent(reqId, next);
    } catch (err) {
      await refreshLatestStateAfterSyncError(reqId, err);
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
        kind={editor.kind === "cape" ? "cape" : "skin"}
        initial={editor.initial}
        sourceName={editor.name}
        initialVariant={editor.variant ?? skinVariant}
        onSave={handleEditorSave}
        onClose={() => setEditor(null)}
      />
    );
  }

  return (
    <div className="wardrobe-frame relative flex overflow-hidden">
      <input
        ref={skinInputRef}
        type="file"
        accept="image/png"
        className="hidden"
        onChange={(e) => handleUploadPng(e, "skin")}
      />
      <input
        ref={capeInputRef}
        type="file"
        accept="image/png"
        className="hidden"
        onChange={(e) => handleUploadPng(e, "cape")}
      />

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
        onAnimationComplete={() => {
          if (leftCollapsed) {
            setRenderLeftContent(false);
          }
        }}
        className={`h-full flex flex-col overflow-hidden ${
          leftCollapsed ? "pointer-events-none" : ""
        }`}
      >
        {renderLeftContent && !leftCollapsed && (
          <>
            {/* TOP 50%: SKINS */}
            <section className="h-1/2 min-h-0 flex flex-col">
              <div className="h-11 shrink-0 px-4 flex items-center justify-between gap-2">
                <span className="text-xs font-semibold tracking-tight">Skins</span>

                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setEditor({ kind: "skin", initial: steveDataUrl, accountId: activeAccount?.id })}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border text-fg text-[11px] font-semibold"
                  >
                    <Pencil className="w-3.5 h-3.5" /> Create skin
                  </button>
                  <button
                    type="button"
                    onClick={() => skinInputRef.current?.click()}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-fg text-bg text-[11px] font-semibold"
                  >
                    <Plus className="w-3.5 h-3.5" /> Add
                  </button>
                </div>
              </div>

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
                  {savedSkins.map((skin) => {
                    const selected = activeAccount?.skin_sha256 === skin.sha256;
                    return (
                      <div
                        key={skin.sha256}
                        role="button"
                        tabIndex={0}
                        aria-pressed={selected}
                        onClick={() => void handleEquipSkin(skin.sha256, skin.variant)}
                        onKeyDown={(e) => {
                          if (e.target !== e.currentTarget) return;
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            void handleEquipSkin(skin.sha256, skin.variant);
                          }
                        }}
                        className={`group relative cursor-pointer p-2.5 rounded-2xl border pressable flex flex-col items-center gap-2 ${
                          selected
                            ? "border-accent/60 bg-accent/10"
                            : "border-border/70 bg-surface shadow-sm hover:-translate-y-px hover:border-border hover:bg-elevated"
                        }`}
                      >
                        <button
                          type="button"
                          aria-label={`Remove ${skin.name}`}
                          onClick={(e) => void handleRemoveAsset(e, skin.sha256, "skin")}
                          className="opacity-0 group-hover:opacity-100 focus:opacity-100 absolute top-1.5 right-1.5 p-1 rounded-md bg-bg/85 border border-border text-muted hover:text-fg transition-opacity"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                        <button
                          type="button"
                          aria-label={`Edit ${skin.name}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            setEditor({
                              kind: "skin",
                              initial: skin.preview_data_url,
                              name: skin.name,
                              sha256: skin.sha256,
                              variant: skin.variant,
                              accountId: activeAccount?.id,
                            });
                          }}
                          className="absolute bottom-1.5 right-1.5 rounded-md border border-border bg-bg/85 p-1 text-muted hover:text-fg"
                        >
                          <Pencil className="w-3 h-3" />
                        </button>

                        {selected && <Check aria-hidden="true" className="absolute left-2 top-2 size-3.5 text-accent" />}
                        <SkinHead skinUrl={skin.preview_data_url} plate />
                        {rename?.sha256 === skin.sha256 ? <form className="flex w-full flex-wrap justify-center gap-1"
                          onClick={event => event.stopPropagation()} onSubmit={async event => {
                            event.preventDefault();
                            if (savingName || !rename.name.trim()) return;
                            setSavingName(true);
                            try {
                              onStateChange(await LauncherBridge.renameWardrobeSkin(skin.sha256, rename.name));
                              setRename(null);
                            } catch (error) { onToast(String(error), { tone: "error" }); }
                            finally { setSavingName(false); }
                          }}>
                          <input autoFocus aria-label="Skin name" value={rename.name} maxLength={64} disabled={savingName}
                            className="w-full rounded bg-elevated px-1 py-1 text-xs" onChange={event => setRename({ sha256: skin.sha256, name: event.target.value })} />
                          <button type="submit" disabled={savingName} className="text-xs">Save</button>
                          <button type="button" disabled={savingName} className="text-xs text-muted" onClick={() => setRename(null)}>Cancel</button>
                        </form> : <>
                          <span className="w-full truncate text-center text-[11px] font-medium">{skin.name}</span>
                          <button type="button" disabled={savingName} aria-label={`Rename ${skin.name}`} className="text-[11px] text-muted hover:text-fg disabled:opacity-50"
                            onClick={event => { event.stopPropagation(); setRename({ sha256: skin.sha256, name: skin.name }); }}>Rename</button>
                        </>}
                      </div>
                    );
                  })}
                </div>
              </div>
            </section>

            {/* BOTTOM 50%: CAPES */}
            <section className="h-1/2 min-h-0 flex flex-col pt-3">
              <div className="h-11 shrink-0 px-4 flex items-center justify-between gap-2">
                <span className="text-xs font-semibold tracking-tight">Capes</span>

                <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => setEditor({ kind: "cape", initial: null, accountId: activeAccount?.id })}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border text-fg text-[11px] font-semibold"
                    >
                      <Pencil className="w-3.5 h-3.5" /> Create cape
                    </button>
                    <button
                      type="button"
                      onClick={() => capeInputRef.current?.click()}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-fg text-bg text-[11px] font-semibold"
                    >
                      <Plus className="w-3.5 h-3.5" /> Add
                    </button>
                  </div>
              </div>

              <div className="flex-1 min-h-0 overflow-y-auto p-3">
                <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5">
                  {/* No Cape Option */}
                  <button
                    type="button"
                    onClick={async () => {
                      if (!activeAccount) return;
                      const hasCustomCape = Boolean(
                        activeAccount.custom_cape_sha256
                      );
                      const hasOfficialCape =
                        isMicrosoft && Boolean(activeAccount.official_cape_id);
                      if (!hasCustomCape && !hasOfficialCape) return;

                      const reqId = ++wardrobeReqSeqRef.current;
                      try {
                        // Mojang first: the same write clears the custom cape, so a
                        // failure here leaves the account wearing what it had instead
                        // of stripping both capes at once.
                        let next: LauncherStateSnapshot | null = null;
                        if (hasOfficialCape) {
                          next = await remote(activeAccount.id, LauncherBridge.selectOfficialCape(
                            activeAccount.id,
                            null
                          ));
                        }
                        // Only a custom cape that is still there needs clearing: the
                        // official call already cleared it in the same write, and a
                        // second command sent later would erase a cape picked while
                        // this one was waiting.
                        const stillCustom = (next ?? state).accounts
                          .find((account) => account.id === activeAccount.id)
                          ?.custom_cape_sha256;
                        if (stillCustom) {
                          next = await LauncherBridge.equipExistingWardrobeItem(
                            activeAccount.id,
                            "",
                            "cape",
                            skinVariant
                          );
                        }
                        if (next) {
                          applyIfCurrent(reqId, next);
                        }
                      } catch (err) {
                        await refreshLatestStateAfterSyncError(reqId, err);
                      }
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

                  {/* Official Mojang Capes (when Microsoft account is active) */}
                  {isMicrosoft &&
                    activeAccount.official_capes.map((cape) => {
                      const selected = activeAccount.official_cape_id === cape.id;
                      return (
                        <button
                          key={cape.id}
                          type="button"
                          aria-pressed={selected}
                          onClick={async () => {
                            const reqId = ++wardrobeReqSeqRef.current;
                            try {
                              // One ordered step: the backend clears the custom cape in
                              // the same write, so a switch that fails leaves the account
                              // wearing the cape it already had.
                              const next = await remote(activeAccount.id, LauncherBridge.selectOfficialCape(
                                activeAccount.id,
                                cape.id
                              ));
                              applyIfCurrent(reqId, next);
                            } catch (err) {
                              await refreshLatestStateAfterSyncError(reqId, err);
                            }
                          }}
                          className={`min-h-[158px] p-2.5 rounded-xl border pressable flex flex-col items-center justify-center gap-2 ${
                            selected
                              ? "border-accent bg-elevated"
                              : "border-border bg-surface shadow-sm hover:-translate-y-px hover:border-fg/40"
                          }`}
                        >
                          {cape.url ? <CapeThumbnail src={cape.url} alt={cape.alias} /> : (
                            <div className="flex aspect-[10/16] w-14 items-center justify-center rounded-md bg-elevated">
                              <span className="text-[10px] font-mono text-muted">CAPE</span>
                            </div>
                          )}
                          <span className="text-[11px] font-medium truncate w-full text-center">
                            {cape.alias}
                          </span>
                          {selected && <span className="rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-fg">Equipped</span>}
                        </button>
                      );
                    })}

                  {/* Saved Custom Capes */}
                  {savedCapes.map((cape) => {
                      const selected =
                        activeAccount?.custom_cape_sha256 === cape.sha256;
                      return (
                        <div
                          key={cape.sha256}
                          role="button"
                          tabIndex={0}
                          onClick={() => void handleEquipCape(cape.sha256)}
                          onKeyDown={(e) => {
                            if (e.target !== e.currentTarget) return;
                            if (e.key === "Enter" || e.key === " ") {
                              e.preventDefault();
                              void handleEquipCape(cape.sha256);
                            }
                          }}
                          className={`group relative min-h-[158px] cursor-pointer p-2.5 rounded-xl border pressable flex flex-col items-center justify-center gap-2 ${
                            selected
                              ? "border-accent bg-elevated"
                              : "border-border bg-surface shadow-sm hover:-translate-y-px hover:border-fg/40"
                          }`}
                        >
                          <button
                            type="button"
                            aria-label={`Remove ${cape.name}`}
                            onClick={(e) =>
                              void handleRemoveAsset(e, cape.sha256, "cape")
                            }
                            className="opacity-0 group-hover:opacity-100 focus:opacity-100 absolute top-1.5 right-1.5 p-1 rounded-md bg-bg/85 border border-border text-muted hover:text-fg transition-opacity"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                          <button
                            type="button"
                            aria-label={`Edit ${cape.name}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              setEditor({ kind: "cape", initial: cape.preview_data_url, name: cape.name, sha256: cape.sha256, accountId: activeAccount?.id });
                            }}
                            className="absolute bottom-1.5 right-1.5 rounded-md border border-border bg-bg/85 p-1 text-muted hover:text-fg"
                          >
                            <Pencil className="w-3 h-3" />
                          </button>

                          <CapeThumbnail src={cape.preview_data_url} alt={cape.name} />
                          <span className="text-[11px] font-medium truncate w-full text-center">
                            {cape.name}
                          </span>
                          {selected && <span className="rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-fg">Equipped</span>}
                        </div>
                      );
                    })}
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
          {isMicrosoft && (pendingSkinSyncRetry === activeAccount?.id || activeAccount?.pending_skin_upload) && (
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
            onChange={(variant) => void handleSwitchVariant(variant)}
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
