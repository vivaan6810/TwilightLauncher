import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriDesktop } from "../lib/bridge";
import { randomId } from "../lib/randomId";
import { assertDecodable } from "../lib/profileImage";
import {
  ArrowLeft, Blend, Circle, Contrast, Dices, Download, Eraser, FlipHorizontal2,
  History, Layers, Maximize, Move, PaintBucket, Palette, PanelRightClose, PanelRightOpen,
  Pencil, Pipette, Redo2, Save, Scissors, Slash, Sparkles, Square, Stamp, Trash2, Undo2,
  Upload, Users, X, ZoomIn, ZoomOut,
} from "lucide-react";
import { getDefaultSteveSkinDataUrl } from "../lib/defaultSteve";
import { notify } from "../lib/notifications";
import { holdNavigation } from "../lib/navigationLock";
import { SkinViewer3D } from "./SkinViewer3D";
import { CapeViewer3D } from "./CapeViewer3D";
import { liftPixels, placePixels, selectionOrigin, type PixelPatch } from "../lib/pixelSelection";
import { ColourPicker } from "./ColourPicker";
import { PartDiagram } from "./PartDiagram";
import type { SkinVariant } from "../types/launcher";
import {
  PART_LABELS, PART_ORDER, clearEverything, clearRegion, copyLimb, flipRegionVertical, modernizeLegacySkin,
  hexToRgb, layerMask, paletteFromTexture, paletteToGplFile, paletteToHexFile, parsePaletteFile,
  faceAt, partAt, partsFor, randomCharacter, rgbToHex, shadesOf, type EditorKind, type PartId,
  capeFaces, faceRects, reflectFaces, rectContains, type PartFaces,
} from "../lib/skinParts";
import {
  loadDrafts, loadPalettes, markTipsSeen, removeDraft, removePalette, saveDraft, savePalette,
  tipsSeen, type Draft, type SavedPalette,
} from "../lib/skinStudio";

export type { EditorKind };

type Tool =
  | "pencil" | "eraser" | "fill" | "picker" | "line" | "box" | "circle" | "select"
  | "move" | "shade" | "noise" | "fade" | "stamp" | "mirror" | "rotate";

type Layer = "base" | "overlay";
type Panel = "brush" | "parts" | "import" | "symmetry" | "palette" | "more";

interface ToolSpec {
  id: Tool;
  name: string;
  key: string;
  Icon: typeof Pencil;
}

const TOOLS: ToolSpec[] = [
  { id: "pencil", name: "Pencil", key: "P", Icon: Pencil },
  { id: "eraser", name: "Eraser", key: "E", Icon: Eraser },
  { id: "fill", name: "Fill", key: "B", Icon: PaintBucket },
  { id: "picker", name: "Pick colour", key: "I", Icon: Pipette },
  { id: "line", name: "Line", key: "L", Icon: Slash },
  { id: "box", name: "Box", key: "R", Icon: Square },
  { id: "circle", name: "Circle", key: "C", Icon: Circle },
  { id: "select", name: "Select", key: "S", Icon: Scissors },
  { id: "move", name: "Move", key: "M", Icon: Move },
  { id: "shade", name: "Shade", key: "H", Icon: Contrast },
  { id: "noise", name: "Noise", key: "N", Icon: Dices },
  { id: "fade", name: "Fade", key: "D", Icon: Blend },
  { id: "stamp", name: "Stamp", key: "T", Icon: Stamp },
  { id: "mirror", name: "Mirror", key: "F", Icon: FlipHorizontal2 },
];

/** Tools that need a flat surface to drag across, so they force the texture view. */
const isBrush = (tool: Tool) => ["pencil", "eraser", "stamp", "shade", "noise"].includes(tool);
const FLAT_TOOLS: Tool[] = ["line", "box", "circle", "select", "move", "fade"];

/** One line per tool, shown under its own settings so nothing is a mystery. */
const TOOL_HINTS: Partial<Record<Tool, string>> = {
  pencil: "Click or drag to paint with the main colour.",
  eraser: "Paints transparency back into the layer.",
  fill: "Floods the area that matches the pixel you click, within the tolerance.",
  picker: "Takes the colour under the pointer. Hold Shift to set the second colour.",
  line: "Drag from one point to the other; the thickness is the brush size.",
  box: "Drag a rectangle. Fill the shape, or leave it hollow.",
  circle: "Drag an ellipse. Fill the shape, or leave it hollow.",
  select: "Drag to select. Copy or cut, select the destination, then paste. Arrow keys move painted pixels.",
  move: "Drag the selected pixels to another place on the sheet.",
  shade: "Brush painted pixels to darken them. Hold Shift to lighten.",
  noise: "Scatters both colours in the brush, mixed by the slider below.",
  fade: "Drag to fade painted pixels toward transparency. On an empty area, draw a colour gradient.",
  stamp: "Click painted pixels to sample from the top left. Click or drag to stamp. Press T to resample.",
  mirror: "Mirrors the part under the pointer, left to right.",
};

const PANELS: { id: Panel; name: string; Icon: typeof Pencil }[] = [
  { id: "brush", name: "Tool settings & files", Icon: PaintBucket },
  { id: "parts", name: "Body parts", Icon: Layers },
  { id: "symmetry", name: "Symmetry", Icon: FlipHorizontal2 },
  { id: "palette", name: "Palette", Icon: Palette },
  { id: "import", name: "Import", Icon: Users },
  { id: "more", name: "Layers & more", Icon: History },
];

const SKIN_SIZES = [64, 128, 256];
const CAPE_SIZES: [number, number][] = [[64, 32], [128, 64], [256, 128], [512, 256]];
const HISTORY_BYTES = 16 * 1024 * 1024;

const BASE_SWATCHES = [
  "#f2d0b3", "#d8a07b", "#a86f4c", "#6f4630",
  "#e8e8e8", "#9aa0a6", "#3c3c3c", "#111114",
  "#c0392b", "#e07a1f", "#f1c40f", "#4d9a3a",
  "#2f7fb5", "#3b4fa0", "#7d4bb5", "#d05a9a",
];

interface Snapshot {
  oversized: { width: number; height: number } | null;
  label: string;
  variant: SkinVariant;
  draftName?: { before: string; after: string };
  move?: { before: Uint8Array | null; after: Uint8Array };
  base: ImageData;
  overlay: ImageData;
}

function snapshotBytes(s: Snapshot) {
  return s.base.data.byteLength + s.overlay.data.byteLength
    + (s.move?.before?.byteLength ?? 0) + (s.move?.after.byteLength ?? 0);
}

type Recovery = Draft & Pick<Snapshot, "oversized">;

function readRecovery(key: string, kind: Draft["kind"]): Recovery | null {
  if (!key) return null;
  try {
    const draft = JSON.parse(localStorage.getItem(key) ?? "null");
    const png = (url: unknown) => typeof url === "string" && url.startsWith("data:image/png;base64,");
    return draft?.kind === kind && typeof draft.name === "string" && png(draft.dataUrl)
      && (kind === "skin" ? png(draft.overlay) : !draft.overlay)
      && (draft.variant === "classic" || draft.variant === "slim")
      && (!draft.oversized || (Number.isInteger(draft.oversized.width) && Number.isInteger(draft.oversized.height)))
      ? draft : null;
  } catch { return null; }
}

function encodeLayer(image: ImageData) {
  const canvas = document.createElement("canvas");
  canvas.width = image.width;
  canvas.height = image.height;
  canvas.getContext("2d")!.putImageData(image, 0, 0);
  return canvas.toDataURL();
}

interface DragState {
  start: { x: number; y: number };
  last: { x: number; y: number };
  points: { x: number; y: number }[];
  active: boolean;
}

export interface SkinEditorProps {
  kind: EditorKind;
  /** Texture being edited, or null for a blank one. */
  initial: string | null;
  /** Name of the asset being edited; absent means this is a new one. */
  recoveryScope?: string;
  sourceName?: string;
  /** The model the edited asset was saved with. */
  initialVariant?: SkinVariant;
  onSave: (png: string, replace: boolean, variant: SkinVariant, name: string) => Promise<void>;
  onClose: () => void;
}

/** The game calls the two skin layers the body layer and the outer layer. */
export const LAYER_NAMES: Record<Layer, string> = { base: "Body", overlay: "Outer layer" };
export const LAYER_HINTS: Record<Layer, string> = {
  base: "The skin itself. Java draws it opaque, so a transparent pixel here turns black.",
  overlay: "A shell 0.5 px above the body (1 px over the head). Transparency works here.",
};

export const SkinEditor: React.FC<SkinEditorProps> = ({
  kind, initial, recoveryScope, sourceName, initialVariant, onSave, onClose,
}) => {
  const rootRef = useRef<HTMLDivElement | null>(null);
  // A click on another section would unmount the editor mid-stroke, so those
  // clicks wait in here until the discard/save prompt has had its say.
  const leaving = useRef<{ bypass: boolean; pending: HTMLElement | null }>({ bypass: false, pending: null });
  const viewRef = useRef<HTMLCanvasElement>(null);
  const decorRef = useRef<HTMLCanvasElement>(null);
  const baseRef = useRef<HTMLCanvasElement | null>(null);
  const overRef = useRef<HTMLCanvasElement | null>(null);
  const maskRef = useRef<Uint8Array | null>(null);
  const selectionRef = useRef<Uint8Array | null>(null);
  const historyRef = useRef<Snapshot[]>([]);
  const cursorRef = useRef(0);
  const dragRef = useRef<DragState>({ start: { x: 0, y: 0 }, last: { x: 0, y: 0 }, points: [], active: false });
  const samplingStamp = useRef(false);
  const stampRef = useRef<HTMLCanvasElement | null>(null);
  const [clipboard, setClipboard] = useState<PixelPatch | null>(null);
  const touched = useRef(new Set<number>());
  const floatRef = useRef<{ patch: PixelPatch; background: HTMLCanvasElement; canvas: HTMLCanvasElement; dx: number; dy: number } | null>(null);
  const [comparing, setComparing] = useState(false);
  const opened = useRef<Snapshot | undefined>(undefined);
  const openedVariant = useRef(initialVariant ?? "classic");

  if (!baseRef.current && typeof document !== "undefined") {
    baseRef.current = document.createElement("canvas");
    overRef.current = document.createElement("canvas");
  }

  const [tex, setTex] = useState({ w: 64, h: kind === "skin" ? 64 : 32 });
  const viewport = useRef<HTMLDivElement>(null);
  const fitTexture = useCallback(() => {
    const box = viewport.current;
    if (!box) return;
    const scale = Math.min((box.clientWidth - 48) / tex.w, (box.clientHeight - 48) / tex.h);
    setZoom(Math.min(24, scale >= 1 ? Math.floor(scale) : Math.max(0.1, Math.floor(scale * 100) / 100)));
    box.scrollTo(0, 0);
  }, [tex.w, tex.h]);
  const [tool, setTool] = useState<Tool>("pencil");
  // Per-tool settings: a brush size shared by everything that paints, plus what
  // each tool needs of its own.
  const [shadeBy, setShadeBy] = useState(14);
  const [noiseMix, setNoiseMix] = useState(50);
  const [fadeBy, setFadeBy] = useState(60);
  const [filled, setFilled] = useState(false);
  const [colour, setColour] = useState("#c0392b");
  const [colour2, setColour2] = useState("#111114");
  const [brush, setBrush] = useState(1);
  const [opacity, setOpacity] = useState(100);
  const [tolerance, setTolerance] = useState(16);
  const [zoom, setZoom] = useState(kind === "skin" ? 8 : 10);
  const [grid, setGrid] = useState(false);
  const [guides, setGuides] = useState(true);
  const [names, setNames] = useState(false);
  // The right column is a tool, not a given: a painter who only wants the model
  // and the texture can fold it away.
  const [railOpen, setRailOpen] = useState(true);
  const railRef = useRef<HTMLElement | null>(null);
  const railToggleRef = useRef<HTMLButtonElement | null>(null);
  // A cape and its elytra share one 64×32 sheet, so this only chooses what the
  // workspace shows and paints — never a second texture.
  const [capeMode, setCapeMode] = useState<"cape" | "elytra">("cape");
  const [wingPose, setWingPose] = useState<"folded" | "gliding">("folded");
  const [layer, setLayer] = useState<Layer>("base");
  const [hiddenParts, setHiddenParts] = useState<PartId[]>([]);
  const [show, setShow] = useState({ base: true, overlay: kind === "cape" });
  const [locked, setLocked] = useState(true);
  const [symmetry, setSymmetry] = useState({ x: false, y: false, scope: "both" as "base" | "sleeves" | "both" });
  const mirrorOn = symmetry.x || symmetry.y;
  // The lookup reports inside the Import panel, where the button is, instead of
  // only in the workspace footer.
  const [lookup, setLookup] = useState<{ busy: boolean; message: string; failed: boolean }>(
    { busy: false, message: "", failed: false },
  );
  const [panel, setPanel] = useState<Panel>("brush");
  // A hover (or focus) tip for the rail buttons: the icons alone do not say what
  // a tool is, and the browser's own tooltip takes a second and cannot carry the
  // shortcut plus the one-line description.
  const [tip, setTip] = useState<{ label: string; hint?: string; side: "left" | "right"; x: number; y: number } | null>(null);
  const [view, setView] = useState<"model" | "texture">("model");

  const showTip = (label: string, hint: string | undefined, side: "left" | "right") =>
    (event: React.MouseEvent<HTMLElement> | React.FocusEvent<HTMLElement>) => {
      const rect = event.currentTarget.getBoundingClientRect();
      setTip({
        label,
        hint,
        side,
        x: side === "right" ? rect.right + 8 : rect.left - 8,
        y: rect.top + rect.height / 2,
      });
    };
  const hideTip = () => setTip(null);

  // Picking a tool opens that tool's settings, in the very panel the brush
  // settings come from. Without this the rail looks like it has no options:
  // the panel only followed the tool if it happened to be open already.
  const chooseTool = useCallback((id: Tool) => {
    if (id === "stamp") stampRef.current = null;
    setTool(id);
    if (FLAT_TOOLS.includes(id)) setView("texture");
    setPanel("brush");
  }, []);
  const [variant, setVariant] = useState<SkinVariant>(initialVariant ?? "classic");
  const [history, setHistory] = useState({ entries: 0, cursor: 0 });
  const [preview, setPreview] = useState<string | null>(initial);
  const customPalette = useRef(false);
  const [swatches, setSwatches] = useState<string[]>(BASE_SWATCHES);
  const [shades, setShades] = useState<string[]>(shadesOf("#c0392b"));
  const [palettes, setPalettes] = useState<SavedPalette[]>([]);
  const [paletteName, setPaletteName] = useState("");
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const matchingDrafts = drafts.filter(draft => draft.kind === kind);
  const [hasSelection, setHasSelection] = useState(false);

  const [selectMode, setSelectMode] = useState<"rect" | "free">("rect");
  const [status, setStatus] = useState<"loading" | "ready" | "failed">(initial ? "loading" : "ready");
  const [protectSource, setProtectSource] = useState(false);
  // An import and its snapshot run in the same callback, before React renders.
  const importSize = useRef<Snapshot["oversized"]>(null);
  const oversized = historyRef.current[history.cursor]?.oversized;
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [tips, setTips] = useState(false);
  const [name, setName] = useState(sourceName ?? "");
  const steveDataUrl = getDefaultSteveSkinDataUrl();

  const parts: Record<PartId, PartFaces> = useMemo(() => partsFor(tex.w, tex.h), [tex.w, tex.h]);
  const noun = kind === "skin" ? "skin" : "cape";
  // A cape is never replaced: saving one always adds the next numbered cape, so
  // the editor only ever offers "replace" for a skin.
  const canReplace = kind === "skin" && Boolean(sourceName) && status === "ready" && !oversized && !protectSource;

  // Folding the panels hides them, but `aria-hidden`, zero width and
  // `pointer-events: none` all leave their buttons in the tab order, so a
  // keyboard could still land on a control nobody can see. `inert` takes the
  // whole column out of focus, and focus goes back to the toggle that closed it.
  useEffect(() => {
    const rail = railRef.current;
    if (!rail) return;
    (rail as HTMLElement & { inert: boolean }).inert = !railOpen;
    if (!railOpen && rail.contains(document.activeElement)) {
      railToggleRef.current?.focus();
    }
  }, [railOpen]);
  const dirty = historyRef.current[history.cursor] !== opened.current
    || (kind === "skin" && variant !== openedVariant.current) || name.trim() !== (sourceName ?? "");

  const recoveryKey = recoveryScope ? `twilight.recovery.${kind}.${recoveryScope}` : "";
  const [recovery, setRecovery] = useState(() => readRecovery(recoveryKey, kind));
  const [storageError, setStorageError] = useState(false);
  const recoveryRevision = useRef<string>();
  const clearRecovery = useCallback((expected?: string) => {
    if (!recoveryKey) return;
    try {
      if (expected && readRecovery(recoveryKey, kind)?.id !== expected) return;
      localStorage.removeItem(recoveryKey);
      recoveryRevision.current = undefined;
      setStorageError(false);
    } catch { setStorageError(true); }
  }, [kind, recoveryKey]);

  const committed = historyRef.current[history.cursor];
  const encoded = useRef<{ snapshot: Snapshot; dataUrl: string; overlay?: string }>();
  useEffect(() => {
    if (!recoveryKey || recovery || !committed) return;
    if (!dirty) {
      encoded.current = undefined;
      return clearRecovery();
    }
    try {
      if (encoded.current?.snapshot !== committed) {
        encoded.current = {
          snapshot: committed, dataUrl: encodeLayer(committed.base),
          overlay: kind === "skin" ? encodeLayer(committed.overlay) : undefined,
        };
      }
      const draft: Recovery = {
        id: randomId(), at: Date.now(), kind, variant, name, oversized: committed.oversized,
        width: committed.base.width, height: committed.base.height,
        dataUrl: encoded.current.dataUrl, overlay: encoded.current.overlay,
      };
      localStorage.setItem(recoveryKey, JSON.stringify(draft));
      recoveryRevision.current = draft.id;
      setStorageError(false);
    } catch { setStorageError(true); }
  }, [clearRecovery, committed, dirty, kind, name, recovery, recoveryKey, variant]);

  const layerCtx = useCallback((which: Layer) => {
    const node = which === "base" ? baseRef.current : overRef.current;
    return node?.getContext("2d", { willReadFrequently: true }) ?? null;
  }, []);

  const composite = useCallback(() => {
    const view = viewRef.current;
    const ctx = view?.getContext("2d");
    if (!view || !ctx) return;
    ctx.clearRect(0, 0, view.width, view.height);
    ctx.imageSmoothingEnabled = false;
    const background = floatRef.current?.background;
    if (show.base && baseRef.current) ctx.drawImage(layer === "base" && background || baseRef.current, 0, 0);
    if (show.overlay && overRef.current) ctx.drawImage(layer === "overlay" && background || overRef.current, 0, 0);
  }, [show.base, show.overlay, layer]);

  /**
   * Pixels of the finished texture. In the model view the display canvas is
   * unmounted, so the layers are composited on a scratch canvas instead of
   * reading a canvas that is not there.
   */
  const flattenedContext = useCallback((useView = true) => {
    const view = useView && viewRef.current?.getContext("2d", { willReadFrequently: true });
    if (view) return view;
    const temp = document.createElement("canvas");
    temp.width = tex.w;
    temp.height = tex.h;
    const ctx = temp.getContext("2d", { willReadFrequently: true });
    if (!ctx) return null;
    ctx.imageSmoothingEnabled = false;
    if (baseRef.current) ctx.drawImage(baseRef.current, 0, 0);
    if (overRef.current) ctx.drawImage(overRef.current, 0, 0);
    return ctx;
  }, [tex.w, tex.h]);

  // Export both layers even when the visible canvas has one hidden.
  const flatten = useCallback(() => flattenedContext(false)?.canvas.toDataURL("image/png") ?? "", [flattenedContext]);

  const previewTimer = useRef<number | undefined>(undefined);
  const refreshPreview = useCallback(() => {
    window.clearTimeout(previewTimer.current);
    previewTimer.current = undefined;
    setPreview(flatten());
  }, [flatten]);

  // Reading every pixel costs far more than encoding the texture, so the
  // palette is rebuilt when a texture is opened or replaced, not per stroke.
  const refreshSwatches = useCallback(() => {
    if (customPalette.current) return;
    const ctx = flattenedContext();
    if (!ctx) return;
    setSwatches([...new Set([...paletteFromTexture(ctx, tex.w, tex.h, 24), ...BASE_SWATCHES])].slice(0, 30));
  }, [flattenedContext, tex.w, tex.h]);

  // The 3D card reloads its texture on every new preview, so a drag asks for one
  // at most every 40 ms instead of once per painted pixel.
  const schedulePreview = useCallback(() => {
    previewTimer.current ??= window.setTimeout(refreshPreview, 40);
  }, [refreshPreview]);
  useEffect(() => () => window.clearTimeout(previewTimer.current), []);

  const pushSnapshot = useCallback((label: string, model = variant,
    changes: Pick<Snapshot, "draftName" | "move"> = {}) => {
    const base = layerCtx("base");
    const over = layerCtx("overlay");
    if (!base || !over) return;
    const snapshot: Snapshot = {
      label, variant: model, oversized: importSize.current, ...changes,
      base: base.getImageData(0, 0, base.canvas.width, base.canvas.height),
      overlay: over.getImageData(0, 0, over.canvas.width, over.canvas.height),
    };
    // Picking up a stamp or clicking a locked pixel must leave redo intact.
    const previous = historyRef.current[cursorRef.current];
    if (previous) {
      const samePixels = (a: ImageData, b: ImageData) => {
        if (a.width !== b.width || a.height !== b.height) return false;
        const left = new Uint32Array(a.data.buffer);
        const right = new Uint32Array(b.data.buffer);
        for (let i = 0; i < left.length; i++) if (left[i] !== right[i]) return false;
        return true;
      };
      if (!changes.draftName && previous.variant === model
          && previous.oversized?.width === snapshot.oversized?.width
          && previous.oversized?.height === snapshot.oversized?.height
          && samePixels(previous.base, snapshot.base) && samePixels(previous.overlay, snapshot.overlay)) return;
    }
    const list = historyRef.current.slice(0, cursorRef.current + 1);
    list.push(snapshot);
    // Compare retains the opening sheet even after it leaves undo history.
    let bytes = opened.current ? snapshotBytes(opened.current) : 0;
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i] !== opened.current) bytes += snapshotBytes(list[i]);
      if (bytes > HISTORY_BYTES && i < list.length - 1) {
        list.splice(0, i + 1);
        break;
      }
    }
    historyRef.current = list;
    cursorRef.current = list.length - 1;
    setHistory({ entries: list.length, cursor: cursorRef.current });
  }, [layerCtx, variant]);

  // Resize both backing stores synchronously. The display canvas is repainted
  // after React commits its dimensions, before the next frame.
  const prepareSheet = useCallback((w: number, h: number) => {
    for (const canvas of [baseRef.current!, overRef.current!]) {
      canvas.width = w;
      canvas.height = h;
    }
    if (previewTimer.current !== undefined) window.clearTimeout(previewTimer.current);
    previewTimer.current = undefined;
    selectionRef.current = null;
    stampRef.current = null;
    floatRef.current = null;
    dragRef.current.active = false;
    setHasSelection(false);

    setTex({ w, h });
  }, []);

  const restore = useCallback((index: number) => {
    const snapshot = historyRef.current[index];
    const base = layerCtx("base");
    const over = layerCtx("overlay");
    if (!snapshot || !base || !over) return;
    if (snapshot.base.width !== tex.w || snapshot.base.height !== tex.h) {
      prepareSheet(snapshot.base.width, snapshot.base.height);
    }
    const cursor = cursorRef.current;
    const step = index > cursor ? 1 : -1;
    const side = step === 1 ? "after" : "before";
    for (let i = cursor; i !== index; i += step) {
      const change = historyRef.current[step === 1 ? i + 1 : i];
      if (change.draftName) setName(change.draftName[side]);
      const mask = change.move?.[side];
      if (mask === null || mask?.length === snapshot.base.width * snapshot.base.height) {
        selectionRef.current = mask;
        setHasSelection(!!mask);
      }
    }
    importSize.current = snapshot.oversized;
    setVariant(snapshot.variant);
    base.putImageData(snapshot.base, 0, 0);
    over.putImageData(snapshot.overlay, 0, 0);
    cursorRef.current = index;
    setHistory({ entries: historyRef.current.length, cursor: index });
  }, [layerCtx, prepareSheet, tex.w, tex.h]);

  // --- selection mask -----------------------------------------------------

  const maskCanvas = useCallback(() => {
    const canvas = document.createElement("canvas");
    canvas.width = tex.w;
    canvas.height = tex.h;
    return canvas;
  }, [tex.w, tex.h]);

  const applySelectionMask = useCallback((mask: Uint8Array | null) => {
    // Only Drop removes the constraint. An all-zero mask selects no pixels.
    selectionRef.current = mask;
    setHasSelection(!!selectionRef.current);
  }, []);

  const selectionAllows = useCallback((index: number) => {
    const mask = selectionRef.current;
    if (!mask) return true;
    return mask[index] === 1;
  }, []);

  const layerAllows = useCallback((index: number) => {
    if (kind === "cape" || !locked) return true;
    const bit = maskRef.current?.[index] ?? 0;
    if (!bit) return true; // dead pixels between faces stay editable
    return Boolean(bit & (layer === "base" ? 1 : 2));
  }, [kind, locked, layer]);

  const pixelAllowed = useCallback((x: number, y: number) => {
    if (x < 0 || y < 0 || x >= tex.w || y >= tex.h) return false;
    const index = y * tex.w + x;
    if (!selectionAllows(index)) return false;
    return layerAllows(index);
  }, [layerAllows, selectionAllows, tex.w, tex.h]);

  // --- decorations (grid, guides, part names, shapes) ---------------------

  const drawDecorations = useCallback(() => {
    const node = decorRef.current;
    const ctx = node?.getContext("2d");
    if (!node || !ctx) return;
    ctx.clearRect(0, 0, node.width, node.height);
    const scale = Math.max(1, Math.round(node.width / 64));
    if (grid) {
      ctx.strokeStyle = "rgba(127,127,127,0.28)";
      ctx.lineWidth = 1;
      const step = Math.max(4, scale);
      for (let x = step; x < node.width; x += step) {
        ctx.beginPath();
        ctx.moveTo(x + 0.5, 0);
        ctx.lineTo(x + 0.5, node.height);
        ctx.stroke();
      }
      for (let y = step; y < node.height; y += step) {
        ctx.beginPath();
        ctx.moveTo(0, y + 0.5);
        ctx.lineTo(node.width, y + 0.5);
        ctx.stroke();
      }
    }
    if (guides && kind === "skin") {
      ctx.strokeStyle = "rgba(59,130,246,0.55)";
      ctx.setLineDash([3, 3]);
      for (const id of PART_ORDER) {
        for (const rect of [parts[id].base, parts[id].overlay]) {
          if (rect.w <= 0) continue;
          ctx.strokeRect(rect.x + 0.5, rect.y + 0.5, rect.w - 1, rect.h - 1);
        }
      }
      ctx.setLineDash([]);
    }
    if (kind === "cape" && (guides || names)) {
      const wing = capeMode === "elytra";
      const { nz, pz } = capeFaces(wing, node.width);
      ctx.strokeStyle = "rgba(59,130,246,0.55)";
      ctx.fillStyle = "rgba(59,130,246,0.9)";
      ctx.font = `${3 * scale}px system-ui`;
      for (const rect of [nz, pz]) {
        if (guides) ctx.strokeRect(rect.x + 0.5, rect.y + 0.5, rect.w - 1, rect.h - 1);
        if (names) ctx.fillText(rect === nz ? "Outer" : "Inner", rect.x + scale, rect.y + 4 * scale, rect.w - 2 * scale);
      }
    }
    if (names && kind === "skin") {
      ctx.fillStyle = "rgba(59,130,246,0.9)";
      ctx.font = `${Math.max(5, Math.round(node.width / 24))}px system-ui`;
      for (const id of PART_ORDER) {
        const rect = parts[id].base;
        if (rect.w > 0) ctx.fillText(PART_LABELS[id], rect.x + 1, rect.y + Math.max(7, Math.round(node.height / 24)));
      }
    }
    const selection = selectionRef.current;
    if (selection && !floatRef.current) {
      // Trace the actual boundary, including holes and freehand selections.
      ctx.fillStyle = "rgba(250,204,21,0.65)";
      const w = node.width;
      for (let i = 0; i < selection.length; i++) {
        if (!selection[i]) continue;
        const x = i % w;
        if (!x || x === w - 1 || !selection[i - 1] || !selection[i + 1] || !selection[i - w] || !selection[i + w])
          ctx.fillRect(x, Math.floor(i / w), 1, 1);
      }
    }
    const drag = dragRef.current;
    if (drag.active && ["line", "box", "circle", "select", "fade", "move"].includes(tool)) {
      ctx.strokeStyle = "rgba(250,204,21,0.95)";
      ctx.lineWidth = 1;
      if (tool === "line") {
        ctx.beginPath();
        ctx.moveTo(drag.start.x + 0.5, drag.start.y + 0.5);
        ctx.lineTo(drag.last.x + 0.5, drag.last.y + 0.5);
        ctx.stroke();
      } else if (tool === "box" || (tool === "select" && selectMode === "rect")) {
        ctx.strokeRect(Math.min(drag.start.x, drag.last.x) + 0.5, Math.min(drag.start.y, drag.last.y) + 0.5,
          Math.abs(drag.last.x - drag.start.x) + 1, Math.abs(drag.last.y - drag.start.y) + 1);
      } else if (tool === "circle") {
        const rx = Math.abs(drag.last.x - drag.start.x) / 2;
        const ry = Math.abs(drag.last.y - drag.start.y) / 2;
        ctx.beginPath();
        ctx.ellipse(Math.min(drag.start.x, drag.last.x) + rx, Math.min(drag.start.y, drag.last.y) + ry, Math.max(rx, 0.5), Math.max(ry, 0.5), 0, 0, Math.PI * 2);
        ctx.stroke();
      } else if (tool === "select" && drag.points.length > 1) {
        ctx.beginPath();
        ctx.moveTo(drag.start.x + 0.5, drag.start.y + 0.5);
        for (const point of drag.points) ctx.lineTo(point.x + 0.5, point.y + 0.5);
        ctx.stroke();
      }
    }
    if (floatRef.current) {
      ctx.imageSmoothingEnabled = false;
      ctx.globalAlpha = 0.9;
      ctx.drawImage(floatRef.current.canvas, floatRef.current.dx, floatRef.current.dy);
      ctx.globalAlpha = 1;
    }
  }, [grid, guides, names, parts, kind, capeMode, tool, selectMode]);

  useLayoutEffect(() => {
    maskRef.current = kind === "skin" ? layerMask(tex.w, tex.h) : null;
  }, [tex.w, tex.h, kind]);

  // --- loading ------------------------------------------------------------

  const paintImage = useCallback((image: HTMLImageElement, nativeSize = false, outer?: HTMLImageElement) => {
    const ctx = layerCtx("base");
    const overlay = layerCtx("overlay");
    if (!ctx || !overlay) return false;
    // A sheet has a fixed shape: square for a skin, 2:1 for a cape. A legacy
    // 64×32 skin is 2:1 as well and is accepted — the editor converts it to a
    // square sheet — but a file of any other shape used to be stretched into the
    // sheet (a 64×64 skin became a squashed face on the cape sheet), so it is
    // refused with the reason and the canvas is left untouched.
    const imageAspect = image.naturalWidth / image.naturalHeight;
    const allowed = kind === "skin" ? [1, 2] : [2];
    if (!allowed.some((ratio) => Math.abs(imageAspect - ratio) <= 0.01 * ratio)) {
      setError(kind === "cape" && Math.abs(imageAspect - 1) < 0.01
        ? `That file is ${image.naturalWidth}×${image.naturalHeight} — a player skin. A cape sheet is ${tex.w}×${tex.h} (2:1).`
        : `That file is ${image.naturalWidth}×${image.naturalHeight}; a ${kind} sheet is ${kind === "skin" ? "square" : `${tex.w}×${tex.h}`}.`);
      return false;
    }
    const w = image.naturalWidth;
    const h = image.naturalHeight;
    const supported = kind === "skin"
      ? SKIN_SIZES.includes(w) && (h === w || h * 2 === w)
      : CAPE_SIZES.some(([cw, ch]) => w === cw && h === ch);
    const size = nativeSize && supported ? { w, h: kind === "skin" ? w : h } : tex;
    prepareSheet(size.w, size.h);
    setError("");
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, size.w, size.h);
    const tooBig = image.naturalWidth > size.w || image.naturalHeight > size.h;
    importSize.current = tooBig ? { width: image.naturalWidth, height: image.naturalHeight } : null;
    overlay.clearRect(0, 0, size.w, size.h);
    const legacy = kind === "skin" && imageAspect > 1.5;
    ctx.drawImage(image, 0, 0, size.w, legacy ? size.h / 2 : size.h);
    if (legacy) modernizeLegacySkin(ctx);
    // The PNG combines both UV layouts. Keep the outer pixels on the canvas
    // that the outer eraser, visibility switch and part tools actually edit.
    if (outer) {
      overlay.drawImage(outer, 0, 0, size.w, size.h);
    } else if (kind === "skin") {
      const layout = partsFor(size.w, size.h);
      for (const id of PART_ORDER) {
        const { x, y, w, h } = layout[id].overlay;
        overlay.putImageData(ctx.getImageData(x, y, w, h), x, y);
        ctx.clearRect(x, y, w, h);
      }
    }
    setStatus("ready");
    return true;
  }, [kind, layerCtx, prepareSheet, tex]);

  useLayoutEffect(() => {
    prepareSheet(64, kind === "skin" ? 64 : 32);
  }, [kind, prepareSheet]);

  useEffect(() => {
    const start = (label: string) => {
      historyRef.current = [];
      cursorRef.current = 0;
      pushSnapshot(label);
      opened.current = historyRef.current[0];
    };
    if (!initial) {
      start("Opened blank");
      return;
    }
    const image = new Image();
    image.onload = () => {
      if (!paintImage(image, true)) {
        setProtectSource(true);
        setStatus("failed");
      } else if (image.naturalWidth > baseRef.current!.width || image.naturalHeight > baseRef.current!.height) {
        setProtectSource(true);
      }
      start("Opened");
    };
    image.onerror = () => {
      setProtectSource(true);
      setStatus("failed");
      setError("That texture could not be read. Import a valid image to continue.");
      start("Opened blank");
    };
    image.src = initial;
    return () => { image.onload = image.onerror = null; };
    // Open once. Re-running on resize or a model change would erase edits.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initial]);

  useEffect(() => {
    setPalettes(loadPalettes());
    setDrafts(loadDrafts());
    if (!tipsSeen()) setTips(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useLayoutEffect(() => {
    if (view !== "texture") return;
    composite();
    drawDecorations();
  }, [view, history, tex, composite, drawDecorations, hasSelection]);

  useLayoutEffect(() => { refreshPreview(); }, [history, tex, refreshPreview]);
  useEffect(() => { refreshSwatches(); }, [tex, refreshSwatches]);

  // --- painting primitives -------------------------------------------------

  const target = useCallback(() => layerCtx(layer), [layerCtx, layer]);

  // Painting into a hidden layer looked exactly like a dead pen: the stroke landed
  // in the canvas nobody was showing. So choosing a layer reveals it, and hiding
  // the layer that is being painted on hands the pen to the other one.
  const otherLayer = (id: Layer): Layer => (id === "base" ? "overlay" : "base");
  const chooseLayer = useCallback((id: Layer) => {
    setLayer(id);
    setShow({ base: true, overlay: id === "overlay" });
  }, []);
  const toggleLayerVisible = useCallback((id: Layer, visible: boolean) => {
    setShow((current) => {
      const next = { ...current, [id]: visible };
      if (!visible) next[otherLayer(id)] = true;
      return next;
    });
    if (!visible) setLayer((current) => (current === id ? otherLayer(id) : current));
  }, []);

  /**
   * Mirror a pixel *inside the face it belongs to*: the chest's front face mirrors
   * left ↔ right onto itself. Reflecting across the middle of the whole sheet —
   * which this used to do — sent a chest pixel into the arm rectangle next door,
   * so a stroke on the left of the chest appeared on the wrong limb entirely.
   * Capes have no parts to mirror, so they are left alone.
   */
  const mirrorPoints = useCallback((x: number, y: number, size = 1) => {
    const points = [{ x, y }];
    if (kind !== "skin" || !(symmetry.x || symmetry.y)) return points;
    const face = faceAt(parts, x, y, layer, tex.w, variant);
    if (!face || !face.w || !face.h) return points;
    // The whole brush block is reflected, not just the pixel it starts from:
    // paintDot extends right and down from the point it is given, so mirroring
    // the corner alone pushed a two-pixel brush one column into the next face.
    const block = Math.max(1, Math.min(size, face.w, face.h));
    const mx = face.x + face.w - block - (x - face.x);
    const my = face.y + face.h - block - (y - face.y);
    const fitsX = mx >= face.x && mx + block <= face.x + face.w;
    const fitsY = my >= face.y && my + block <= face.y + face.h;
    const bit = maskRef.current?.[y * tex.w + x];
    if (bit && symmetry.scope !== "both" && !(bit & (symmetry.scope === "base" ? 1 : 2))) return points;
    if (symmetry.x && fitsX && mx !== x) points.push({ x: mx, y });
    if (symmetry.y && fitsY && my !== y) points.push({ x, y: my });
    if (symmetry.x && symmetry.y && fitsX && fitsY && mx !== x && my !== y) points.push({ x: mx, y: my });
    return points;
  }, [kind, layer, parts, symmetry.scope, symmetry.x, symmetry.y, tex.w, variant]);

  const brushPixels = useCallback((x: number, y: number, visit: (px: number, py: number) => void) => {
    for (const point of mirrorPoints(x, y, brush)) {
      for (let py = point.y; py < point.y + brush; py++) {
        for (let px = point.x; px < point.x + brush; px++) {
          if (!pixelAllowed(px, py)) continue;
          // Overlapping brush footprints and reflections apply only once per stroke.
          const index = py * tex.w + px;
          if (touched.current.has(index)) continue;
          touched.current.add(index);
          visit(px, py);
        }
      }
    }
  }, [brush, mirrorPoints, pixelAllowed, tex.w]);

  const paintDot = useCallback((x: number, y: number, erase: boolean) => {
    const ctx = target();
    if (!ctx) return;
    ctx.save();
    if (erase) ctx.globalCompositeOperation = "destination-out";
    ctx.globalAlpha = Math.max(0, Math.min(1, opacity / 100));
    ctx.fillStyle = erase ? "#000" : colour;
    brushPixels(x, y, (px, py) => {
      ctx.fillRect(px, py, 1, 1);
    });
    ctx.restore();
  }, [brushPixels, colour, opacity, target]);

  const strokeLine = useCallback((from: { x: number; y: number }, to: { x: number; y: number },
    apply: (x: number, y: number) => void, continuing = false) => {
    const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
    if (!continuing) apply(from.x, from.y);
    for (let step = 1; step <= steps; step++) {
      apply(Math.round(from.x + (to.x - from.x) * step / steps), Math.round(from.y + (to.y - from.y) * step / steps));
    }
  }, []);

  const floodFill = useCallback((start: { x: number; y: number }) => {
    const ctx = target();
    if (!ctx) return;
    const image = ctx.getImageData(0, 0, tex.w, tex.h);
    const at = (x: number, y: number) => (y * tex.w + x) * 4;
    const origin = at(start.x, start.y);
    const base = [image.data[origin], image.data[origin + 1], image.data[origin + 2], image.data[origin + 3]];
    const [r, g, b] = hexToRgb(colour);
    const alpha = opacity / 100;
    const close = (index: number) => {
      if (Math.abs(image.data[index] - base[0]) > tolerance) return false;
      if (Math.abs(image.data[index + 1] - base[1]) > tolerance) return false;
      if (Math.abs(image.data[index + 2] - base[2]) > tolerance) return false;
      return Math.abs(image.data[index + 3] - base[3]) <= tolerance;
    };
    const stack: [number, number][] = [[start.x, start.y]];
    const seen = new Uint8Array(tex.w * tex.h);
    // Each pixel expands at most once, including on a 512×256 sheet.
    while (stack.length) {
      const [x, y] = stack.pop()!;
      if (x < 0 || y < 0 || x >= tex.w || y >= tex.h) continue;
      const flat = y * tex.w + x;
      if (seen[flat]) continue;
      seen[flat] = 1;
      const index = flat * 4;
      if (!close(index)) continue;
      if (!pixelAllowed(x, y)) continue;
      // Match the pencil's source-over blend on opaque and translucent paint.
      const under = image.data[index + 3] / 255 * (1 - alpha);
      const out = alpha + under;
      image.data[index] = (r * alpha + image.data[index] * under) / out;
      image.data[index + 1] = (g * alpha + image.data[index + 1] * under) / out;
      image.data[index + 2] = (b * alpha + image.data[index + 2] * under) / out;
      image.data[index + 3] = Math.round(out * 255);
      stack.push([x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]);
    }
    ctx.putImageData(image, 0, 0);
  }, [colour, opacity, pixelAllowed, target, tex.w, tex.h, tolerance]);

  const shadeAt = useCallback((x: number, y: number, lighten: boolean) => {
    const ctx = target();
    if (!ctx) return;
    const goal = lighten ? 255 : 0;
    brushPixels(x, y, (px, py) => {
      const pixel = ctx.getImageData(px, py, 1, 1);
      if (!pixel.data[3]) return;
      for (let i = 0; i < 3; i++) pixel.data[i] += (goal - pixel.data[i]) * shadeBy / 100;
      ctx.putImageData(pixel, px, py);
    });
  }, [brushPixels, shadeBy, target]);

  const noiseAt = useCallback((x: number, y: number) => {
    const ctx = target();
    if (!ctx) return;
    brushPixels(x, y, (px, py) => {
      ctx.fillStyle = Math.random() * 100 < noiseMix ? colour2 : colour;
      ctx.fillRect(px, py, 1, 1);
    });
  }, [brushPixels, colour, colour2, noiseMix, target]);

  const stampAt = useCallback((x: number, y: number) => {
    const ctx = target();
    if (!ctx) return;
    const patch = stampRef.current;
    if (!patch) {
      const size = Math.max(2, brush);
      const canvas = document.createElement("canvas");
      canvas.width = size;
      canvas.height = size;
      const pctx = canvas.getContext("2d");
      pctx?.drawImage(ctx.canvas, x, y, size, size, 0, 0, size, size);
      if (!pctx?.getImageData(0, 0, size, size).data.some((v, i) => i % 4 === 3 && v > 0)) {
        setNotice("Empty patch. Click painted pixels on the active layer.");
        return;
      }
      stampRef.current = canvas;
      setNotice(`Picked up a ${size}×${size} patch. Click again to stamp it.`);
      return;
    }
    for (const point of mirrorPoints(x, y, patch.width)) {
      ctx.imageSmoothingEnabled = false;
      ctx.globalAlpha = opacity / 100;
      for (let dy = 0; dy < patch.height; dy++) {
        for (let dx = 0; dx < patch.width; dx++) {
          const px = point.x + dx, py = point.y + dy;
          if (pixelAllowed(px, py)) ctx.drawImage(patch, dx, dy, 1, 1, px, py, 1, 1);
        }
      }
      ctx.globalAlpha = 1;
    }
  }, [brush, mirrorPoints, opacity, pixelAllowed, target]);

  /**
   * The elytra view wears the cape on empty wings (`capeOnWings` in the viewer), so
   * a pick *from that model* has to read the pixel the eye sees. The texture view
   * is left alone: there those wing pixels are simply blank, and filling the pick
   * with artwork that is not shown would change the colour for no reason.
   */
  const wingCapePixel = useCallback((ctx: CanvasRenderingContext2D, x: number, y: number) => {
    if (kind !== "cape") return null;
    const scale = tex.w / 64;
    const faces: [number, number][] = [[24, 2], [36, 2]];
    const face = faces.find(([fx, fy]) => x >= fx * scale && x < (fx + 10) * scale
      && y >= fy * scale && y < (fy + 20) * scale);
    if (!face) return null;
    const empty = faces.every(([fx, fy]) => {
      const data = ctx.getImageData(fx * scale, fy * scale, 10 * scale, 20 * scale).data;
      for (let index = 3; index < data.length; index += 4) if (data[index] > 8) return false;
      return true;
    });
    if (!empty) return null;
    if (y < 4 * scale || y >= 20 * scale) return null;
    const cx = x - (face[0] - 1) * scale;
    const cy = y - 3 * scale;
    return ctx.getImageData(cx, cy, 1, 1).data;
  }, [kind, tex.w]);

  const pickAt = useCallback((x: number, y: number, second: boolean) => {
    const ctx = flattenedContext();
    if (!ctx) return;
    let pixel = ctx.getImageData(x, y, 1, 1).data;
    const wearingCape = view === "model" && kind === "cape" && capeMode === "elytra";
    if (pixel[3] === 0 && wearingCape) pixel = wingCapePixel(ctx, x, y) ?? pixel;
    if (pixel[3] === 0) return;
    const hex = rgbToHex(pixel[0], pixel[1], pixel[2]);
    if (second) setColour2(hex);
    else {
      setColour(hex);
      setShades(shadesOf(hex));
    }
  }, [capeMode, flattenedContext, kind, view, wingCapePixel]);

  // --- shape commits -------------------------------------------------------

  const commitShape = useCallback((toolId: Tool, start: { x: number; y: number }, end: { x: number; y: number }) => {
    const ctx = target();
    if (!ctx) return;
    const [r, g, b] = hexToRgb(colour);
    ctx.save();
    ctx.globalAlpha = opacity / 100;
    ctx.fillStyle = `rgb(${r} ${g} ${b})`;
    const left = Math.min(start.x, end.x);
    const top = Math.min(start.y, end.y);
    const width = Math.abs(end.x - start.x) + 1;
    const height = Math.abs(end.y - start.y) + 1;
    if (toolId === "line") {
      ctx.globalAlpha = 1;
      ctx.restore();
      strokeLine(start, end, (x, y) => paintDot(x, y, false));
      return;
    }
    if (toolId === "box") {
      if (filled) {
        for (let y = top; y < top + height; y += 1) {
          for (let x = left; x < left + width; x += 1) {
            if (pixelAllowed(x, y)) ctx.fillRect(x, y, 1, 1);
          }
        }
        ctx.restore();
        return;
      }
      // Draw each corner once, including one-pixel-wide rectangles.
      for (let y = top; y < top + height; y++) {
        for (let x = left; x < left + width; x++) {
          const edge = Math.min(x - left, left + width - 1 - x, y - top, top + height - 1 - y);
          if (edge < brush && pixelAllowed(x, y)) ctx.fillRect(x, y, 1, 1);
        }
      }
      ctx.restore();
      return;
    }
    if (toolId === "circle") {
      const rx = width / 2;
      const ry = height / 2;
      const cx = left + rx;
      const cy = top + ry;
      // The border is a second ellipse `brush` pixels inside the first, so the
      // width is measured on each axis separately: shrinking both radii by one
      // ratio would erase the middle of a wide or tall ellipse's flat edges.
      const innerRx = rx - brush;
      const innerRy = ry - brush;
      for (let y = top; y < top + height; y += 1) {
        for (let x = left; x < left + width; x += 1) {
          const nx = (x + 0.5 - cx) / Math.max(rx, 0.5);
          const ny = (y + 0.5 - cy) / Math.max(ry, 0.5);
          if (nx * nx + ny * ny > 1) continue;
          if (!filled && innerRx > 0 && innerRy > 0) {
            const ix = (x + 0.5 - cx) / innerRx;
            const iy = (y + 0.5 - cy) / innerRy;
            if (ix * ix + iy * iy <= 1) continue;
          }
          if (pixelAllowed(x, y)) ctx.fillRect(x, y, 1, 1);
        }
      }
      ctx.restore();
      return;
    }
    if (toolId === "fade") {
      const pixels = ctx.getImageData(left, top, width, height).data;
      const painted = pixels.some((v, i) => i % 4 === 3 && v > 0 &&
        pixelAllowed(left + ((i >> 2) % width), top + Math.floor((i >> 2) / width)));
      if (painted) ctx.globalCompositeOperation = "destination-out";
      for (let y = top; y < top + height; y++) {
        for (let x = left; x < left + width; x++) {
          if (!pixelAllowed(x, y)) continue;
          const distance = width >= height ? Math.abs(x - start.x) : Math.abs(y - start.y);
          const amount = fadeBy / 100 * distance / Math.max(1, width - 1, height - 1);
          ctx.globalAlpha = opacity / 100 * (painted ? amount : 1 - amount);
          ctx.fillRect(x, y, 1, 1);
        }
      }
    }
    ctx.restore();
  }, [brush, colour, fadeBy, filled, opacity, paintDot, pixelAllowed, strokeLine, target]);

  const mirrorPart = useCallback((at: { x: number; y: number }) => {
    const ctx = target();
    if (!ctx) return;
    if (kind === "cape") {
      for (const wing of [false, true]) {
        const faces = capeFaces(wing, tex.w);
        if (Object.values(faces).some(rect => rectContains(rect, at.x, at.y))) {
          reflectFaces(ctx, faces);
          return;
        }
      }
      return;
    }
    const id = partAt(parts, at.x, at.y, layer);
    if (id) reflectFaces(ctx, faceRects(id, layer, tex.w, variant));
  }, [kind, layer, parts, target, tex.w, variant]);

  const fillSelection = useCallback((erase: boolean) => {
    const ctx = target();
    const mask = selectionRef.current;
    if (!ctx) return;
    const [r, g, b] = hexToRgb(colour);
    for (let y = 0; y < tex.h; y += 1) {
      for (let x = 0; x < tex.w; x += 1) {
        const index = y * tex.w + x;
        const inside = mask ? mask[index] === 1 : true;
        if (!inside || !layerAllows(index)) continue;
        if (erase) {
          ctx.clearRect(x, y, 1, 1);
        } else {
          ctx.fillStyle = `rgb(${r} ${g} ${b})`;
          ctx.fillRect(x, y, 1, 1);
        }
      }
    }
  }, [colour, layerAllows, target, tex.w, tex.h]);

  // --- pointer handling ----------------------------------------------------

  const pixelOf = useCallback((event: React.PointerEvent<HTMLCanvasElement>) => {
    const node = viewRef.current;
    if (!node) return null;
    const rect = node.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    const x = Math.floor((event.clientX - rect.left) / rect.width * tex.w);
    const y = Math.floor((event.clientY - rect.top) / rect.height * tex.h);
    if (x < 0 || y < 0 || x >= tex.w || y >= tex.h) return null;
    return { x, y };
  }, [tex.w, tex.h]);

  const applyBrush = useCallback((x: number, y: number, shift: boolean) => {
    if (tool === "pencil" || tool === "eraser") paintDot(x, y, tool === "eraser");
    else if (tool === "shade") shadeAt(x, y, shift);
    else if (tool === "noise") noiseAt(x, y);
    else if (tool === "stamp") stampAt(x, y);
  }, [noiseAt, paintDot, shadeAt, stampAt, tool]);

  const startTool = useCallback((x: number, y: number, shift: boolean) => {
    touched.current.clear();
    samplingStamp.current = tool === "stamp" && !stampRef.current;
    if (tool === "shade" && pixelAllowed(x, y) && !target()?.getImageData(x, y, 1, 1).data[3]) {
      setNotice("Shade needs painted pixels on the active layer.");
    }
    if (isBrush(tool)) applyBrush(x, y, shift);
    else if (tool === "fill") floodFill({ x, y });
    else if (tool === "picker") pickAt(x, y, shift);
    else if (tool === "mirror") mirrorPart({ x, y });
  }, [applyBrush, floodFill, mirrorPart, pickAt, pixelAllowed, target, tool]);

  const beginDrag = useCallback((point: { x: number; y: number }, event: React.PointerEvent<HTMLCanvasElement>) => {
    dragRef.current = { start: point, last: point, points: [point], active: true };
    startTool(point.x, point.y, event.shiftKey || event.button === 2);
    if (tool === "move") {
      const ctx = target();
      const patch = ctx && liftPixels(ctx, selectionRef.current, layerAllows);
      if (!ctx || !patch) {
        setNotice("No painted pixels to move on this layer.");
        return;
      }
      const canvas = maskCanvas();
      const background = maskCanvas();
      canvas.getContext("2d")!.putImageData(patch.pixels, 0, 0);
      const remaining = ctx.getImageData(0, 0, tex.w, tex.h);
      const rgba = new Uint32Array(remaining.data.buffer);
      for (let i = 0; i < rgba.length; i++) if (patch.pixels.data[i * 4 + 3]) rgba[i] = 0;
      background.getContext("2d")!.putImageData(remaining, 0, 0);
      floatRef.current = { patch, background, canvas, dx: 0, dy: 0 };
    }
  }, [layerAllows, maskCanvas, startTool, target, tex.w, tex.h, tool]);

  const place = useCallback((patch: PixelPatch, dx: number, dy: number, moving: boolean) => {
    const ctx = target();
    if (!ctx) return;
    const before = selectionRef.current;
    const after = placePixels(ctx, patch, dx, dy, layerAllows, moving);
    if (!after) {
      setNotice("Keep all painted pixels on the sheet and inside the editable layer.");
      return;
    }
    const move = before || !moving ? { before, after } : undefined;
    if (move) applySelectionMask(after);
    pushSnapshot(moving ? "Moved" : "Pasted", variant, { move });
    setNotice(moving ? "Moved pixels." : "Pasted pixels. Use the arrow keys to adjust.");
  }, [applySelectionMask, layerAllows, pushSnapshot, target, variant]);

  const editSelection = useCallback((action: string) => {
    const ctx = target();
    if (!ctx || saving || status !== "ready") return;
    const mask = selectionRef.current;
    if (action === "a") {
      applySelectionMask(new Uint8Array(tex.w * tex.h).fill(1));
    } else if (action === "d") {
      applySelectionMask(null);
    } else if (action === "v") {
      if (!clipboard) return;
      const origin = mask && selectionOrigin(mask, tex.w);
      place(clipboard, (origin?.x ?? clipboard.x) - clipboard.x, (origin?.y ?? clipboard.y) - clipboard.y, false);
    } else if (mask) {
      if (action === "delete") {
        fillSelection(true);
        pushSnapshot("Cleared selection");
      } else {
        const patch = liftPixels(ctx, mask, layerAllows);
        if (!patch) {
          setNotice("Select painted pixels on this layer first.");
          return;
        }
        if (action === "c" || action === "x") {
          setClipboard(patch);
          if (action === "x") {
            fillSelection(true);
            pushSnapshot("Cut selection");
          }
          setNotice("Select a destination, then paste with Ctrl+V.");
        } else {
          place(patch, Number(action === "arrowright") - Number(action === "arrowleft"),
            Number(action === "arrowdown") - Number(action === "arrowup"), true);
        }
      }
    }
    composite();
    drawDecorations();
  }, [applySelectionMask, clipboard, composite, drawDecorations, fillSelection, layerAllows, place,
    pushSnapshot, saving, status, target, tex.w, tex.h]);

  const moveDrag = useCallback((point: { x: number; y: number }, lighten: boolean) => {
    const drag = dragRef.current;
    if (isBrush(tool)) {
      if (samplingStamp.current) return;
      strokeLine(drag.last, point, (x, y) => applyBrush(x, y, lighten), true);
    } else if (tool === "select") {
      drag.points.push(point);
    } else if (tool === "move" && floatRef.current) {
      floatRef.current.dx = point.x - drag.start.x;
      floatRef.current.dy = point.y - drag.start.y;
    }
    drag.last = point;
    composite();
    drawDecorations();
    schedulePreview();
  }, [applyBrush, composite, drawDecorations, schedulePreview, strokeLine, tool]);

  const endDrag = useCallback((label: string) => {
    const drag = dragRef.current;
    if (!drag.active) return;
    drag.active = false;
    const { start, last } = drag;

    if (["line", "box", "circle", "fade"].includes(tool)) {
      commitShape(tool, start, last);
      pushSnapshot(label);
    } else if (tool === "select") {
      const mask = new Uint8Array(tex.w * tex.h);
      if (selectMode === "rect") {
        const left = Math.min(start.x, last.x), right = Math.max(start.x, last.x);
        const top = Math.min(start.y, last.y), bottom = Math.max(start.y, last.y);
        for (let y = top; y <= bottom; y += 1) for (let x = left; x <= right; x += 1) mask[y * tex.w + x] = 1;
        applySelectionMask(mask);
      } else if (drag.points.length > 2) {
        const path = new Path2D();
        path.moveTo(start.x + 0.5, start.y + 0.5);
        for (const point of drag.points) path.lineTo(point.x + 0.5, point.y + 0.5);
        path.closePath();
        const canvas = maskCanvas();
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.fillStyle = "#fff";
          ctx.fill(path);
          const data = ctx.getImageData(0, 0, tex.w, tex.h).data;
          for (let index = 0; index < mask.length; index += 1) mask[index] = data[index * 4 + 3] > 96 ? 1 : 0;
          applySelectionMask(mask);
        }
      }
      // A two- or three-point freehand paints nothing, so it must not claim a selection.
      if (mask.some((value) => value)) setNotice("Selection made. Fill, clear or move it, or press Escape to drop it.");
      drawDecorations();
      return;
    } else if (tool === "move" && floatRef.current) {
      const { patch, dx, dy } = floatRef.current;
      floatRef.current = null;
      if (dx || dy) place(patch, dx, dy, true);
    } else {
      pushSnapshot(label);
    }

    composite();
    drawDecorations();
  }, [applySelectionMask, commitShape, composite, drawDecorations, maskCanvas, pushSnapshot,
    place, selectMode, tex.w, tex.h, tool]);

  const onPointerDown = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (status !== "ready" || saving || comparing) return;
    if (!event.isPrimary || dragRef.current.active || (event.button !== 0 && !(tool === "picker" && event.button === 2))) return;
    const point = pixelOf(event);
    if (!point) return;
    if (!["select", "move", "picker", "rotate"].includes(tool)) {
      const index = point.y * tex.w + point.x;
      if (!selectionAllows(index)) setNotice("Outside the selection. Press Escape to clear it.");
      else if (!layerAllows(index)) setNotice("Switch to " + LAYER_NAMES[otherLayer(layer)] + " to edit this part.");
      else if (kind === "skin" && !maskRef.current?.[index]) setNotice("This area of the sheet is unused on the model.");
      else setNotice("");
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    beginDrag(point, event);
    schedulePreview();
    composite();
    drawDecorations();
  };

  const onPointerMove = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (!event.isPrimary || !dragRef.current.active) return;
    const point = pixelOf(event);
    if (!point) return;
    moveDrag(point, event.shiftKey);
  };

  const modelLast = useRef<{ x: number; y: number; surface?: string } | null>(null);
  const cancelDrag = useCallback(() => {
    if (!dragRef.current.active && !modelLast.current) return;
    modelLast.current = null;
    dragRef.current.active = false;
    floatRef.current = null;
    const snapshot = historyRef.current[cursorRef.current];
    if (snapshot) {
      layerCtx("base")?.putImageData(snapshot.base, 0, 0);
      layerCtx("overlay")?.putImageData(snapshot.overlay, 0, 0);
    }
    composite();
    drawDecorations();
    refreshPreview();
  }, [composite, drawDecorations, layerCtx, refreshPreview]);

  const onPointerUp = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (!event.isPrimary) return;
    const point = pixelOf(event);
    const drag = dragRef.current;
    if (point && drag.active && (point.x !== drag.last.x || point.y !== drag.last.y)) moveDrag(point, event.shiftKey);
    const label = TOOLS.find((entry) => entry.id === tool)?.name ?? "Edit";
    if (tool === "picker") {
      dragRef.current.active = false;
      return;
    }
    endDrag(label);
  };

  // --- painting straight onto the model ------------------------------------

  /**
   * A hit on the model arrives as a texture pixel, so the same brush, mask,
   * symmetry, layer and undo apply as in the flat view. Consecutive hits are
   * joined only while they stay on one face: a seam is a jump in the texture,
   * and joining across it would smear paint over pixels nobody pointed at.
   */
  const handleModelPixel = useCallback((x: number, y: number, phase: "down" | "move" | "up" | "cancel", surface?: string, shift = false) => {
    if (status !== "ready" || saving || comparing) return;
    if (phase === "cancel") return cancelDrag();
    const label = TOOLS.find((entry) => entry.id === tool)?.name ?? "Paint";
    if (phase === "up") {
      const painted = modelLast.current !== null;
      modelLast.current = null;
      if (!painted || tool === "picker" || tool === "rotate") return;
      pushSnapshot(label);
      return;
    }
    if (phase === "down") {
      modelLast.current = { x, y, surface };
      startTool(x, y, shift);
      composite();
      schedulePreview();
      return;
    }
    const last = modelLast.current;
    if (!last || (last.x === x && last.y === y && last.surface === surface)) return;
    if (!isBrush(tool) || samplingStamp.current) return;
    // Never interpolate through unrelated faces on the texture sheet.
    const near = last.surface === surface && Math.abs(last.x - x) <= 24 && Math.abs(last.y - y) <= 24;
    if (near) strokeLine(last, { x, y }, (px, py) => applyBrush(px, py, shift), true);
    else applyBrush(x, y, shift);
    modelLast.current = { x, y, surface };
    composite();
    schedulePreview();
  }, [applyBrush, cancelDrag, composite, startTool, pushSnapshot,
    comparing, saving, schedulePreview, status, strokeLine, tool]);

  // --- files, palettes, sizes ---------------------------------------------

  // Slow decodes and player lookups cannot replace edits made while waiting.
  const importSequence = useRef(0);
  const beginImport = useCallback(() => {
    const request = ++importSequence.current;
    const start = historyRef.current[cursorRef.current];
    return () => {
      if (request !== importSequence.current) return false;
      if (start === historyRef.current[cursorRef.current] && !dragRef.current.active && !modelLast.current) return true;
      setNotice("The texture changed while loading. Import again to replace it.");
      return false;
    };
  }, []);

  const loadFile = useCallback(async (file: File) => {
    if (file.size > 12 * 1024 * 1024) {
      setError("That file is over 12 MB. Use a smaller texture.");
      return;
    }
    // Refuse decompression bombs before the decode allocates the bitmap:
    // a small file can still claim enormous dimensions in its header.
    // Capture the history entry before any await: edits made while the
    // header check runs must trip the changed-mid-import guard below.
    const current = beginImport();
    try { await assertDecodable(file); } catch (cause) { setError(String(cause)); return; }
    const reader = new FileReader();
    reader.onload = async () => {
      const dataUrl = String(reader.result ?? "");
      const image = new Image();
      image.onload = () => {
        // A refused file leaves the canvas alone, so it must not add history
        // either: an "Imported" snapshot would cut off redo for no change.
        if (!current() || !paintImage(image, true)) return;
        pushSnapshot("Imported");
      };
      image.onerror = () => setError("That file is not an image the editor can read.");
      image.src = dataUrl;
    };
    reader.onerror = () => setError("Could not read this texture.");
    reader.readAsDataURL(file);
  }, [beginImport, paintImage, pushSnapshot]);

  const download = useCallback((dataUrl: string, extension: string, label: string) => {
    const link = document.createElement("a");
    link.href = dataUrl;
    link.download = `${(name || label).trim().replace(/[^\w\- ]+/g, "").replace(/\s+/g, "_") || label}.${extension}`;
    link.click();
  }, [name]);

  const resizeTexture = useCallback((width: number, height: number) => {
    const base = baseRef.current;
    const over = overRef.current;
    if (!base || !over) return;
    const scale = (source: HTMLCanvasElement) => {
      const temp = document.createElement("canvas");
      temp.width = width;
      temp.height = height;
      const ctx = temp.getContext("2d");
      if (ctx) {
        ctx.imageSmoothingEnabled = false;
        ctx.drawImage(source, 0, 0, width, height);
      }
      return temp;
    };
    const baseScaled = scale(base);
    const overScaled = scale(over);
    prepareSheet(width, height);
    layerCtx("base")?.drawImage(baseScaled, 0, 0);
    layerCtx("overlay")?.drawImage(overScaled, 0, 0);
    pushSnapshot(`Resized to ${width}px`);
  }, [prepareSheet, layerCtx, pushSnapshot]);

  const save = useCallback(async (replace: boolean) => {
    if (saving || status !== "ready") return false;
    setSaving(true);
    setError("");
    try {
      const png = flatten();
      // A later edit or a reopened editor can reuse this key while saving.
      const revision = recoveryRevision.current;
      await onSave(png, replace, variant, name.trim());
      if (revision) clearRecovery(revision);
      return true;
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      return false;
    } finally {
      setSaving(false);
    }
  }, [clearRecovery, flatten, name, onSave, saving, status, variant]);

  const close = useCallback(() => {
    // Backing out of an open prompt is the same answer as "keep editing"; only
    // the prompt's own buttons may discard.
    if (confirming) {
      leaving.current.pending = null;
      setConfirming(false);
      return;
    }
    if (dirty) {
      setConfirming(true);
      return;
    }
    onClose();
  }, [dirty, confirming, onClose]);

  /** Replay the navigation click that the prompt held back, once, on the way out. */
  const leaveTo = useCallback(() => {
    const pending = leaving.current.pending;
    leaving.current.pending = null;
    // Nothing was held back, so there is nothing to let through — and no hold to
    // drop, since the editor that raised it is the one unmounting.
    if (!pending) return;
    // The work has been answered for: drop this editor's own hold so the click it
    // held back reaches the router.
    releaseHold.current?.();
    leaving.current.bypass = true;
    pending.click();
    requestAnimationFrame(() => { leaving.current.bypass = false; });
  }, []);

  // The screen router refuses to move while this hold is up, which is what stops
  // the command palette or any other route out from dropping unsaved edits. The
  // release is kept per editor: a save that finishes after this editor was
  // replaced must drop only its own hold, never the one the new editor raised.
  const releaseHold = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!dirty) return;
    const release = holdNavigation();
    releaseHold.current = release;
    return () => {
      if (releaseHold.current === release) releaseHold.current = null;
      release();
    };
  }, [dirty]);

  useEffect(() => {
    if (!dirty) return;
    const intercept = (event: MouseEvent) => {
      if (leaving.current.bypass) return;
      const target = event.target as HTMLElement | null;
      if (!target || rootRef.current?.contains(target)) return;
      if (target.closest("[data-palette-trigger]")) {
        // The palette navigates straight through setScreen, so it cannot be
        // allowed to open on top of edits that have no answer yet.
        event.preventDefault();
        event.stopPropagation();
        notify("Save or discard your changes before searching.", undefined, { tone: "info" });
        return;
      }
      const button = target.closest<HTMLElement>(".launcher-dock button");
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      leaving.current.pending = button;
      setConfirming(true);
    };
    document.addEventListener("click", intercept, true);
    return () => document.removeEventListener("click", intercept, true);
  }, [dirty]);

  // --- keyboard ------------------------------------------------------------

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (recovery) return;
      const command = event.ctrlKey || event.metaKey;
      const shortcut = event.key.toLowerCase();
      if (command && shortcut === "s") {
        event.preventDefault();
        if (!saving && !confirming && !event.repeat && !dragRef.current.active && !modelLast.current && status === "ready")
          void save(!event.shiftKey && canReplace);
        return;
      }
      if (event.key === "Escape" && (dragRef.current.active || modelLast.current)) {
        event.preventDefault();
        cancelDrag();
        return;
      }
      if (saving || dragRef.current.active || modelLast.current) return;
      if (confirming) {
        if (event.key === "Escape") {
          leaving.current.pending = null;
          setConfirming(false);
        }
        return;
      }
      const element = event.target as HTMLElement | null;
      if (element && (element.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(element.tagName))) return;
      if (view === "texture" && !event.altKey && !event.shiftKey && (command
          ? (["a", "d"].includes(shortcut) || (hasSelection && ["c", "x"].includes(shortcut)) || (clipboard && shortcut === "v"))
          : hasSelection && ["delete", "arrowup", "arrowdown", "arrowleft", "arrowright"].includes(shortcut))) {
        event.preventDefault();
        editSelection(shortcut);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k" && dirty) {
        event.preventDefault();
        event.stopPropagation();
        notify("Save or discard your changes before searching.", undefined, { tone: "info" });
        return;
      }
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key.toLowerCase() === "z") {
        event.preventDefault();
        if (cursorRef.current > 0) restore(cursorRef.current - 1);
        return;
      }
      if ((event.ctrlKey || event.metaKey) && (event.key.toLowerCase() === "y"
        || (event.shiftKey && event.key.toLowerCase() === "z"))) {
        event.preventDefault();
        if (cursorRef.current < historyRef.current.length - 1) restore(cursorRef.current + 1);
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const key = event.key;
      const match = TOOLS.find((entry) => entry.key.toLowerCase() === key.toLowerCase());
      if (match) {
        chooseTool(match.id);
        return;
      }
      if (key === "[") setBrush((current) => Math.max(1, current - 1));
      else if (key === "]") setBrush((current) => Math.min(16, current + 1));
      else if (view === "texture" && key === "0") fitTexture();
      else if (view === "texture" && (key === "+" || key === "=")) setZoom((current) => Math.min(24, Math.floor(current) + 1));
      else if (view === "texture" && key === "-") setZoom((current) => Math.max(0.1, Math.round((current - 1) * 100) / 100));
      else if (key.toLowerCase() === "g") setGrid((current) => !current);
      else if (key.toLowerCase() === "x") {
        setColour(colour2);
        setColour2(colour);
        setShades(shadesOf(colour2));
      } else if (key.toLowerCase() === "y") {
        const ctx = target();
        if (ctx) {
          flipRegionVertical(ctx, { x: 0, y: 0, w: tex.w, h: tex.h });
          pushSnapshot("Flipped");
        }
      } else if (key === "Escape") {
        if (hasSelection) applySelectionMask(null);
        else close();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [recovery, chooseTool, cancelDrag, fitTexture, view, clipboard, editSelection, save, canReplace, status, saving, confirming, applySelectionMask, close, colour, colour2, dirty, hasSelection, pushSnapshot, restore, target, tex.w, tex.h]);

  const undo = () => {
    if (cursorRef.current > 0) restore(cursorRef.current - 1);
  };
  const redo = () => {
    if (cursorRef.current < historyRef.current.length - 1) restore(cursorRef.current + 1);
  };

  const chooseColour = (hex: string) => {
    setColour(hex);
    setShades(shadesOf(hex));
  };

  const addPalette = () => {
    const next = savePalette(paletteName || `${noun} colours`, swatches);
    if (!next) {
      setNotice("Palette could not be saved. Check available storage.");
      return;
    }
    setPalettes(next);
    setPaletteName("");
    setNotice("Palette saved.");
  };

  const importPalette = (file: File) => {
    if (file.size > 4 << 20) { setNotice("Choose a palette file smaller than 4 MiB."); return; }
    const reader = new FileReader();
    reader.onload = () => {
      const colours = parsePaletteFile(String(reader.result ?? ""));
      if (!colours.length) {
        setError("No colours found in that palette file.");
        return;
      }
      customPalette.current = true;
      setError("");
      setSwatches(colours);
      setNotice(`${colours.length} colours read from the palette file.`);
    };
    reader.onerror = () => setError("Could not read this palette.");
    reader.readAsText(file);
  };

  // B-1: closing or reloading used to discard unsaved pixels with no warning.
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (!dirty) return;
      event.preventDefault();
      event.returnValue = "";
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  useEffect(() => {
    if (!isTauriDesktop()) return;
    let unlisten: (() => void) | undefined;
    let active = true;
    void getCurrentWindow().onCloseRequested((event) => {
      if (!dirty) return;
      if (!window.confirm("Close the editor and lose your unsaved changes?")) event.preventDefault();
    }).then((stop) => { if (active) unlisten = stop; else stop(); }).catch(() => {});
    return () => { active = false; unlisten?.(); };
  }, [dirty]);

  const importPaletteFromImage = async (file: File) => {
    if (file.size > 24 << 20) { setNotice("Choose a palette picture smaller than 24 MiB."); return; }
    try { await assertDecodable(file); } catch (cause) { setNotice(String(cause)); return; }
    const reader = new FileReader();
    reader.onload = () => {
      const image = new Image();
      image.onload = () => {
        const canvas = document.createElement("canvas");
        const scale = Math.min(1, 1024 / Math.max(image.naturalWidth, image.naturalHeight));
        canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
        canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) return;
        ctx.imageSmoothingEnabled = false;
        ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
        const colours = paletteFromTexture(ctx, canvas.width, canvas.height, 24);
        if (!colours.length) {
          setError("That picture contains no visible colours.");
          return;
        }
        customPalette.current = true;
        setError("");
        setSwatches(colours);
        setNotice(`${colours.length} colours taken from that picture.`);
      };
      image.onerror = () => setError("Could not decode this palette picture.");
      image.src = String(reader.result ?? "");
    };
    reader.onerror = () => setError("Could not read this palette picture.");
    reader.readAsDataURL(file);
  };

  const saveAsDraft = () => {
    const next = saveDraft({ kind, name: name || undefined, width: tex.w, height: tex.h,
      variant, dataUrl: baseRef.current!.toDataURL(),
      overlay: kind === "skin" ? overRef.current!.toDataURL() : undefined });
    if (!next) {
      setNotice("Draft could not be saved. Check available storage or export the PNG.");
      return;
    }
    setDrafts(next);
    setNotice("Draft saved. You can pick it up from Layers & more.");
  };

  const restoreDraft = async (draft: Draft) => {
    const current = beginImport();
    const decode = async (src: string) => {
      const image = new Image();
      image.src = src;
      await image.decode();
      return image;
    };
    try {
      const [image, outer] = await Promise.all([decode(draft.dataUrl), draft.overlay ? decode(draft.overlay) : undefined]);
      if (!current() || !paintImage(image, true, outer)) return;
      if (draft === recovery) {
        importSize.current ??= recovery.oversized;
        setRecovery(null);
      }
      const model = draft.variant ?? variant;
      setVariant(model);
      setName(draft.name ?? "");
      pushSnapshot("Restored draft", model, {
        draftName: name === (draft.name ?? "") ? undefined : { before: name, after: draft.name ?? "" },
      });
      setNotice("Draft restored.");
    } catch {
      setError("Could not read this draft.");
    }
  };

  const clearPartAt = (at: { x: number; y: number } | null) => {
    const ctx = target();
    if (!ctx) return;
    if (!at) {
      for (const id of ["base", "overlay"] as const) {
        const context = layerCtx(id);
        if (context) clearEverything(context, tex.w, tex.h);
      }
    } else {
      const id = partAt(parts, at.x, at.y, layer) ?? partAt(parts, at.x, at.y, layer === "base" ? "overlay" : "base");
      if (id) clearRegion(ctx, parts[id][layer]);
      else return;
    }
    pushSnapshot("Cleared");
  };

  const buildCharacter = () => {
    const base = layerCtx("base");
    if (!base) return;
    randomCharacter(base, tex.w, tex.h, swatches);
    pushSnapshot("Character builder");
    refreshSwatches();
  };


  const partCentre = (id: PartId) => {
    const rect = parts[id][layer];
    return { x: rect.x + Math.min(1, rect.w - 1), y: rect.y + Math.min(1, rect.h - 1) };
  };

  const importByUsername = async (username: string) => {
    const clean = username.trim();
    if (!/^[A-Za-z0-9_]{2,16}$/.test(clean)) {
      setLookup({ busy: false, message: "2 to 16 letters, numbers or underscores.", failed: true });
      return;
    }
    const current = beginImport();
    setLookup({ busy: true, message: `Looking up ${clean}…`, failed: false });
    try {
      const { fetchPlayerTextures } = await import("../lib/bridge");
      const textures = await fetchPlayerTextures(clean);
      const url = kind === "skin" ? textures.skin : textures.cape;
      if (!url) {
        setLookup({
          busy: false,
          message: kind === "skin" ? `${textures.name} has no skin set.` : `${textures.name} has no cape set.`,
          failed: true,
        });
        return;
      }
      const image = new Image();
      image.onload = () => {
        if (!current()) {
          setLookup({ busy: false, message: "Import cancelled because the texture changed.", failed: false });
          return;
        }
        if (!paintImage(image, true)) {
          setLookup({ busy: false, message: `That ${noun} is not a ${kind} sheet.`, failed: true });
          return;
        }
        pushSnapshot(`Imported ${textures.name}`);
        setLookup({ busy: false, message: `Loaded the ${noun} of ${textures.name}.`, failed: false });
      };
      image.onerror = () => setLookup({ busy: false, message: "That texture could not be decoded.", failed: true });
      image.src = url;
    } catch (err) {
      setLookup({
        busy: false,
        message: err instanceof Error ? err.message : String(err),
        failed: true,
      });
    }
  };

  /**
   * The wing is a different part of the sheet from the cape, so opening Elytra on
   * a finished cape shows blank wings and no sign of the artwork. This copies the
   * cape's outside face onto both wing faces, centred, as a starting point.
   */
  const copyCapeOntoWings = () => {
    const ctx = target();
    if (!ctx) return;
    const scaleX = tex.w / 64;
    const scaleY = tex.h / 32;
    const sized = (x: number, y: number, w: number, h: number) => ({
      x: Math.round(x * scaleX),
      y: Math.round(y * scaleY),
      w: Math.round(w * scaleX),
      h: Math.round(h * scaleY),
    });
    const source = sized(1, 1, 10, 16);
    const art = ctx.getImageData(source.x, source.y, Math.max(1, source.w), Math.max(1, source.h));
    const painted = art.data.some((value, index) => index % 4 === 3 && value > 0);
    if (!painted) {
      setNotice("Paint something on the cape first — there is nothing to copy yet.");
      return;
    }
    // Centre the 16-row art on each 20-row wing. Copy RGBA directly so
    // repeated copies never accumulate alpha over existing artwork.
    for (const x of [24, 36]) {
      const face = sized(x, 2, 10, 20);
      ctx.clearRect(face.x, face.y, face.w, face.h);
      ctx.putImageData(art, face.x, face.y + (face.h - source.h) / 2);
    }
    pushSnapshot("Copied the cape onto the wings");
    setNotice("Copied the cape onto both wings.");
  };

  const sizeOptions = kind === "skin"
    ? SKIN_SIZES.map((value) => [value, value] as [number, number])
    : CAPE_SIZES;

  const selectionPanel = (
    <PanelSection title="Selection">
      <div className="mb-1 flex gap-1">
        {(["rect", "free"] as const).map((mode) => (
          <button key={mode} type="button" onClick={() => setSelectMode(mode)}
            className={`flex-1 rounded-lg border border-border px-1 py-1 text-[10px] ${selectMode === mode ? "bg-accent text-accent-fg" : ""}`}>
            {mode === "rect" ? "Rectangle" : "Free hand"}
          </button>
        ))}
      </div>
      <div className="grid grid-cols-2 gap-1">
        {([["a", "Select all"], ["c", "Copy"], ["x", "Cut"], ["v", "Paste"]] as const).map(([key, label]) => (
          <button key={key} type="button" disabled={key === "v" ? !clipboard : key !== "a" && !hasSelection}
            title={"Ctrl+" + key.toUpperCase()} onClick={() => editSelection(key)}
            className="rounded-lg border border-border px-2 py-1 text-[10px] disabled:opacity-40">{label}</button>
        ))}
        <button type="button" disabled={!hasSelection}
          onClick={() => { const mask = selectionRef.current; if (!mask) return; const flipped = new Uint8Array(mask.length); for (let i = 0; i < mask.length; i += 1) flipped[i] = mask[i] ? 0 : 1; applySelectionMask(flipped); drawDecorations(); }}
          className="rounded-lg border border-border px-2 py-1 text-[10px] disabled:opacity-40">Invert</button>
        <button type="button" onClick={() => applySelectionMask(null)}
          className="rounded-lg border border-border px-2 py-1 text-[10px]">Drop</button>
        <button type="button" disabled={!hasSelection}
          onClick={() => { fillSelection(false); pushSnapshot("Filled selection"); }}
          className="rounded-lg border border-border px-2 py-1 text-[10px] disabled:opacity-40">Fill</button>
        <button type="button" disabled={!hasSelection}
          onClick={() => { fillSelection(true); pushSnapshot("Cleared selection"); }}
          className="rounded-lg border border-border px-2 py-1 text-[10px] disabled:opacity-40">Clear</button>
      </div>
    </PanelSection>
  );

  // Render the opened snapshot (including converted legacy limbs) without
  // painting over the edited pixels. Transparent areas must stay transparent.
  const original = useMemo(() => {
    const start = opened.current;
    if (!comparing || !start) return null;
    const canvas = document.createElement("canvas");
    canvas.width = start.base.width;
    canvas.height = start.base.height;
    const outer = canvas.cloneNode() as HTMLCanvasElement;
    canvas.getContext("2d")!.putImageData(start.base, 0, 0);
    outer.getContext("2d")!.putImageData(start.overlay, 0, 0);
    canvas.getContext("2d")!.drawImage(outer, 0, 0);
    return canvas.toDataURL();
  }, [comparing]);

  return (
    // A screen of its own, the way the other sections of the launcher open, rather
    // than a dialog floating over the wardrobe.
    <div
      ref={rootRef}
      role="region"
      aria-label={kind === "skin" ? "Skin editor" : "Cape editor"}
      className="relative flex h-full min-h-0 w-full flex-col overflow-hidden text-fg"
    >
      {/* No opaque shell here: the launcher's own background shows behind the
          header, the tool rail and the panels. Only the drawing surface keeps a
          background of its own, because paint needs a known colour under it. */}
      <div className="flex min-h-0 flex-1 flex-col">
        <header className="m-3 mb-0 flex flex-wrap items-center gap-1.5 rounded-2xl border border-border bg-surface/85 px-3 py-2 backdrop-blur-sm">
          <button
            type="button"
            onClick={close}
            title="Back (Esc)"
            aria-label={dirty ? "Back — unsaved changes" : "Back"}
            className="mr-1 grid h-8 w-8 shrink-0 place-items-center rounded-xl border border-border bg-surface hover:bg-elevated"
          >
            <ArrowLeft className="h-4 w-4" aria-hidden="true" />
          </button>
          <div className="mr-2 min-w-0">
            <p className="launcher-heading truncate text-base">
              {kind === "skin" ? "Skin editor" : "Cape editor"}
            </p>
            <p className="truncate text-[11px] text-muted">
              {sourceName ? `Editing ${sourceName} · ` : `New ${noun} · `}
              {tex.w} × {tex.h} · {kind === "skin" ? (variant === "slim" ? "Alex (slim)" : "Steve (classic)") : "cape"}
              {dirty ? " · unsaved" : ""}
            </p>
          </div>

          <div className="flex items-center gap-1 rounded-lg border border-border p-0.5">
            <button type="button" onClick={() => {
              if (FLAT_TOOLS.includes(tool)) setTool("pencil");
              setView("model");
            }}
              className={`rounded-md px-2 py-1 text-[11px] font-semibold transition ${view === "model" ? "bg-accent text-accent-fg" : "text-muted hover:text-fg"}`}>Model</button>
            <button type="button" onClick={() => setView("texture")}
              className={`rounded-md px-2 py-1 text-[11px] font-semibold transition ${view === "texture" ? "bg-accent text-accent-fg" : "text-muted hover:text-fg"}`}>Texture</button>
          </div>

          <label className="flex items-center gap-1 text-[11px] text-muted">
            Size
            <select
              disabled={saving || status !== "ready"}
              value={`${tex.w}x${tex.h}`}
              onChange={(event) => {
                const [w, h] = event.target.value.split("x").map(Number);
                resizeTexture(w, h);
              }}
              className="rounded-md border border-border bg-bg px-1.5 py-1 text-[11px] text-fg"
            >
              {sizeOptions.map(([w, h]) => (
                <option key={`${w}x${h}`} value={`${w}x${h}`}>{w}×{h}{w === 64 ? " (standard)" : " (HD)"}</option>
              ))}
            </select>
          </label>

          {/* Everything that is not a brush stroke lives in the panels: the header
              keeps undo, redo, save and the switch for the right-hand column. */}
          <div className="ml-auto flex items-center gap-1">
            <button type="button" title="Undo (Ctrl+Z)" aria-label="Undo" disabled={history.cursor === 0} onClick={undo}
              className="grid h-8 w-8 place-items-center rounded-xl border border-border bg-surface hover:bg-elevated disabled:opacity-40"><Undo2 size={14} /></button>
            <button type="button" title="Redo (Ctrl+Y)" aria-label="Redo" disabled={history.cursor >= history.entries - 1} onClick={redo}
              className="grid h-8 w-8 place-items-center rounded-xl border border-border bg-surface hover:bg-elevated disabled:opacity-40"><Redo2 size={14} /></button>
            <button type="button" onClick={() => void save(canReplace)} disabled={saving || status !== "ready"}
              title={canReplace ? `Replace ${sourceName}` : `Save ${noun}`}
              className="ml-1 rounded-xl bg-accent px-3 py-1.5 text-[11px] font-semibold text-accent-fg transition hover:brightness-110 disabled:opacity-50">
              {saving ? "Saving…" : "Save"}
            </button>
            <button type="button" ref={railToggleRef} onClick={() => setRailOpen((open) => !open)}
              aria-expanded={railOpen} aria-controls="editor-panels"
              title={railOpen ? "Hide the panels" : "Show the panels"}
              className="grid h-8 w-8 place-items-center rounded-xl border border-border bg-surface hover:bg-elevated">
              {railOpen ? <PanelRightClose size={15} /> : <PanelRightOpen size={15} />}
              <span className="sr-only">{railOpen ? "Hide the panels" : "Show the panels"}</span>
            </button>
          </div>
        </header>

        <div className="flex min-h-0 flex-1 gap-3 p-3">
          <nav className="flex w-11 shrink-0 flex-col items-center gap-1 overflow-y-auto rounded-2xl border border-border bg-surface/85 py-2 backdrop-blur-sm">
            {TOOLS.map(({ id, name, key, Icon }) => (
              <button
                key={id}
                type="button"
                aria-label={`${name} (${key})`}
                aria-describedby={tip?.label === `${name} (${key})` ? "editor-tip" : undefined}
                onMouseEnter={showTip(`${name} (${key})`, TOOL_HINTS[id], "right")}
                onMouseLeave={hideTip}
                onFocus={showTip(`${name} (${key})`, TOOL_HINTS[id], "right")}
                onBlur={hideTip}
                onClick={() => chooseTool(id)}
                className={`grid h-8 w-8 shrink-0 place-items-center rounded-lg transition ${tool === id ? "bg-accent text-accent-fg" : "text-muted hover:bg-panel hover:text-fg"}`}
              >
                <Icon size={15} />
              </button>
            ))}
          </nav>

          {/* The drawing area keeps its own background: paint needs a known
              colour underneath, which is the one thing the launcher wallpaper
              cannot provide. */}
          <div className="relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-2xl border border-border bg-bg bg-[repeating-conic-gradient(#00000012_0%_25%,transparent_0%_50%)] bg-[length:16px_16px]">
            <div ref={viewport} className="flex min-h-0 min-w-0 flex-1 overflow-auto p-6">
              {view === "model" ? (
                <div className="relative m-auto h-full min-h-[420px] w-full max-w-[520px]">
                  {kind === "cape" ? (
                    <CapeViewer3D
                      textureUrl={original ?? preview}
                      mode={capeMode}
                      pose={wingPose}
                      textureSize={tex}
                      onPixel={handleModelPixel}
                      hint={capeMode === "cape"
                        ? "Drag to turn · left paints · right turns"
                        : "Both wings share these pixels, so they always mirror"}
                    />
                  ) : (
                  <SkinViewer3D
                    skinUrl={original ?? preview}
                    capeUrl={null}
                    variant={original ? openedVariant.current : variant}
                    waveRequest={0}
                    allowSteveFallback
                    mode="paint"
                    textureSize={tex}
                    onPixel={handleModelPixel}
                    paintBaseOnly={kind === "skin" && layer === "base"}
                    showBase={show.base}
                    showOuter={show.overlay}
                    hiddenParts={hiddenParts}
                    hitFilter={kind === "skin" ? "skin" : "cape"}
                  />
                  )}
                  {kind === "skin" && (
                    <p className="pointer-events-none absolute inset-x-0 bottom-0 text-center text-[11px] text-muted">
                      {`Painting the ${layer === "base" ? "body layer" : "outer layer"} · drag with the right button to turn the model`}
                    </p>
                  )}
                </div>
              ) : (
                <div
                  className="relative m-auto shrink-0 shadow-lg"
                  style={{ width: tex.w * zoom, height: tex.h * zoom }}
                >
                  {original && <img src={original} alt="Original texture" className="h-full w-full [image-rendering:pixelated]" />}
                  <canvas
                    hidden={!!original} ref={viewRef}
                    width={tex.w}
                    height={tex.h}
                    onPointerDown={onPointerDown}
                    onPointerMove={onPointerMove}
                    onPointerUp={onPointerUp}
                    onPointerCancel={cancelDrag} onLostPointerCapture={cancelDrag}
                    onContextMenu={(event) => event.preventDefault()}
                    className="absolute inset-0 h-full w-full cursor-crosshair touch-none [image-rendering:pixelated]"
                  />
                  <canvas
                    hidden={!!original} ref={decorRef}
                    width={tex.w}
                    height={tex.h}
                    className="pointer-events-none absolute inset-0 h-full w-full [image-rendering:pixelated]"
                  />
                </div>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2 border-t border-border px-3 py-1.5 text-[11px] text-muted">
              {view === "texture" && <>
              <button type="button" title="Zoom out" disabled={zoom <= 0.1} onClick={() => setZoom((z) => Math.max(0.1, Math.round((z - 1) * 100) / 100))} className="rounded border border-border p-1"><ZoomOut size={12} /></button>
              <span>{zoom}×</span>
              <button type="button" title="Zoom in" disabled={zoom >= 24} onClick={() => setZoom((z) => Math.min(24, Math.floor(z) + 1))} className="rounded border border-border p-1"><ZoomIn size={12} /></button>
              <button type="button" title="Fit texture (0)" onClick={fitTexture} className="rounded border border-border p-1"><Maximize size={12} /></button>
              </>}
              {kind === "cape" && (
                <>
                  <span className="ml-2 flex items-center gap-0.5 rounded-lg border border-border p-0.5">
                    {(["cape", "elytra"] as const).map((id) => (
                      <button key={id} type="button" onClick={() => setCapeMode(id)}
                        aria-pressed={capeMode === id}
                        className={`rounded-md px-2 py-1 text-[11px] font-semibold capitalize transition ${
                          capeMode === id ? "bg-accent text-accent-fg" : "text-muted hover:text-fg"
                        }`}>
                        {id}
                      </button>
                    ))}
                  </span>
                  {capeMode === "elytra" && (
                    <>
                      <button type="button" onClick={() => setWingPose((current) => current === "folded" ? "gliding" : "folded")}
                        aria-pressed={wingPose === "gliding"}
                        className="rounded-lg border border-border px-2 py-1 text-[11px]">
                        {wingPose === "folded" ? "Folded" : "Gliding"}
                      </button>
                      <button type="button" onClick={copyCapeOntoWings}
                        title="Copy the cape's own artwork onto both wing faces"
                        className="rounded-lg border border-border px-2 py-1 text-[11px]">
                        Copy cape here
                      </button>
                    </>
                  )}
                </>
              )}
              {/* A cape has one sheet and no layers, so the layer readout only
                  makes sense for a skin. */}
              {kind === "skin" && (
                <span className="ml-2">Layer: <strong className="text-fg">{LAYER_NAMES[layer]}</strong>{locked ? " (locked)" : " (free draw)"}</span>
              )}
              {hasSelection && <span className="text-amber-500">Selection active</span>}
              {notice && <span className="truncate text-fg">{notice}</span>}
              {error && <span className="truncate text-red-500">{error}</span>}
              {status === "loading" && <span>Reading the texture…</span>}
              {status === "failed" && <span className="text-red-500">Import a readable texture to enable saving.</span>}
            </div>

            {tips && (
              <div className="absolute bottom-10 left-1/2 w-[min(560px,90%)] -translate-x-1/2 rounded-xl border border-border bg-bg p-4 shadow-xl">
                <div className="mb-2 flex items-center justify-between">
                  <p className="text-sm font-semibold">Keys worth knowing</p>
                  <button type="button" onClick={() => { setTips(false); markTipsSeen(); }} className="rounded border border-border p-1"><X size={12} /></button>
                </div>
                <ul className="grid grid-cols-2 gap-1 text-[11px] text-muted">
                  <li><strong className="text-fg">P E B I</strong> pencil, eraser, fill, picker</li>
                  <li><strong className="text-fg">L R C</strong> line, box, circle</li>
                  <li><strong className="text-fg">S M</strong> select, move</li>
                  <li><strong className="text-fg">H N D</strong> shade, noise, fade</li>
                  <li><strong className="text-fg">T F</strong> stamp, mirror part</li>
                  <li><strong className="text-fg">Y</strong> flip active sheet vertically</li>
                  <li><strong className="text-fg">Ctrl+S</strong> save</li>
                  <li><strong className="text-fg">Ctrl+Shift+S</strong> save as new</li>
                  <li><strong className="text-fg">Ctrl+A / D</strong> select all / deselect</li>
                  <li><strong className="text-fg">Ctrl+C / X / V</strong> copy, cut, paste</li>
                  <li><strong className="text-fg">Arrows</strong> move one pixel</li>
                  <li><strong className="text-fg">Delete</strong> clear selection</li>
                  <li><strong className="text-fg">[ ]</strong> brush size</li>
                  <li><strong className="text-fg">+ − / 0</strong> zoom / fit</li>
                  <li><strong className="text-fg">G</strong> grid</li>
                  <li><strong className="text-fg">X</strong> swap the two colours</li>
                  <li><strong className="text-fg">Ctrl+Z / Ctrl+Y</strong> undo, redo</li>
                  <li><strong className="text-fg">Esc</strong> drop the selection</li>
                </ul>
                <p className="mt-2 text-[11px] text-muted">
                  Shift with the picker sets the second colour; Shift with shade lightens instead of darkening.
                </p>
                <button type="button" onClick={() => { setTips(false); markTipsSeen(); }}
                  className="mt-3 rounded-lg bg-accent px-3 py-1.5 text-xs font-semibold text-accent-fg">Got it</button>
              </div>
            )}
          </div>

          <aside
            id="editor-panels"
            ref={railRef}
            aria-hidden={!railOpen}
            className={`flex shrink-0 flex-col overflow-hidden rounded-2xl border border-border bg-surface/85 backdrop-blur-sm transition-[width,opacity] duration-200 ease-out ${
              railOpen ? "w-[300px] opacity-100" : "pointer-events-none w-0 border-transparent opacity-0"
            }`}
          >
            {/* One WebGL canvas at a time: in the model view the big canvas is it. */}
            {view === "texture" && (
              <div className="border-b border-border p-2">
                <div className="relative h-[190px] overflow-hidden rounded-xl border border-border bg-elevated">
                  {kind === "cape" ? (
                    <CapeViewer3D textureUrl={original ?? preview} mode={capeMode} pose={wingPose} />
                  ) : (
                  <SkinViewer3D
                    skinUrl={original ?? preview}
                    capeUrl={null}
                    variant={original ? openedVariant.current : variant}
                    waveRequest={0}
                    allowSteveFallback
                    compact
                    hiddenParts={hiddenParts}
                    paintBaseOnly={kind === "skin" && layer === "base"}
                    showBase={show.base}
                    showOuter={show.overlay}
                  />
                  )}
                </div>
                <p className="mt-1 text-center text-[10px] text-muted">
                  {kind === "skin" ? "The player updates as you paint." : "The cape updates as you paint."}
                </p>
              </div>
            )}
            <div className="grid grid-cols-6 gap-0.5 border-b border-border p-1">
              {PANELS.filter(({ id }) => kind === "skin" || (id !== "parts" && id !== "symmetry")).map(({ id, name, Icon }) => (
                <button key={id} type="button" aria-label={name} onClick={() => setPanel(id)}
                  onMouseEnter={showTip(name, undefined, "left")}
                  onMouseLeave={hideTip}
                  onFocus={showTip(name, undefined, "left")}
                  onBlur={hideTip}
                  aria-pressed={panel === id}
                  className={`grid place-items-center rounded-md py-1.5 transition ${panel === id ? "bg-accent text-accent-fg" : "text-muted hover:bg-panel hover:text-fg"}`}>
                  <Icon size={13} />
                </button>
              ))}
            </div>

            <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-3 text-xs">
              {panel === "brush" && (
                <>
                  {/* The settings belong to the tool that is selected, not to a
                      generic "brush": an eraser has no colour, a rectangle has a
                      fill switch, and the shade tool has a strength. */}
                  <PanelSection title={TOOLS.find((entry) => entry.id === tool)?.name ?? "Tool"}>
                    {isBrush(tool) && (
                      <Range label="Size" value={brush} min={1} max={16} onChange={setBrush} suffix="px" />
                    )}
                    {["line", "box", "circle"].includes(tool) && (
                      <Range label="Thickness" value={brush} min={1} max={16} onChange={setBrush} suffix="px" />
                    )}
                    {["pencil", "eraser", "line", "box", "circle", "stamp", "fill", "fade"].includes(tool) && (
                      <Range label="Opacity" value={opacity} min={5} max={100} onChange={setOpacity} suffix="%" />
                    )}
                    {tool === "fill" && (
                      <Range label="Tolerance" value={tolerance} min={0} max={128} onChange={setTolerance} />
                    )}
                    {(tool === "box" || tool === "circle") && (
                      <Toggle label="Fill the shape" on={filled} onChange={setFilled} />
                    )}
                    {tool === "shade" && (
                      <Range label="Strength" value={shadeBy} min={5} max={50} onChange={setShadeBy} suffix="%" />
                    )}
                    {tool === "noise" && (
                      <Range label="Second colour" value={noiseMix} min={0} max={100} onChange={setNoiseMix} suffix="%" />
                    )}
                    {tool === "fade" && (
                      <Range label="Fade amount" value={fadeBy} min={0} max={100} onChange={setFadeBy} suffix="%" />
                    )}
                    <p className="text-[10px] leading-snug text-muted">{TOOL_HINTS[tool]}</p>
                  </PanelSection>
                  {["pencil", "fill", "line", "box", "circle", "noise", "fade"].includes(tool) && (
                  <PanelSection title="Colours">
                    <div className="flex items-center gap-2">
                      <ColourPicker colour={colour} onChange={chooseColour}
                        swatches={[...shades, ...swatches]} label="main" />
                      <label className="flex items-center gap-1">
                        <input type="color" value={colour2} onChange={(event) => setColour2(event.target.value)}
                          className="h-7 w-9 rounded border border-border bg-transparent" />
                        <span className="text-[10px] text-muted">second</span>
                      </label>
                      <button type="button" title="Swap (X)"
                        onClick={() => { setColour(colour2); setColour2(colour); setShades(shadesOf(colour2)); }}
                        className="ml-auto rounded border border-border px-2 py-1 text-[10px]">Swap</button>
                    </div>
                    <div className="mt-2 grid grid-cols-9 gap-1">
                      {shades.map((hex) => (
                        <button key={hex} type="button" onClick={() => chooseColour(hex)} title={hex}
                          className="h-4 w-4 rounded-sm border border-black/20" style={{ backgroundColor: hex }} />
                      ))}
                    </div>
                    <div className="mt-2 grid grid-cols-9 gap-1">
                      {swatches.map((hex, index) => (
                        <button key={`${hex}-${index}`} type="button" onClick={() => chooseColour(hex)} title={hex}
                          className="h-4 w-4 rounded-sm border border-black/20" style={{ backgroundColor: hex }} />
                      ))}
                    </div>
                  </PanelSection>
                  )}
                  {(tool === "select" || tool === "move") && selectionPanel}
                  <PanelSection title="Files">
                    <FileButton label="Upload a texture" accept="image/png,image/webp" onFile={loadFile} />
                    <button type="button" onClick={() => download(flatten(), "png", noun)}
                      className="flex w-full items-center gap-1.5 rounded-lg border border-border px-2 py-1.5 text-[11px]">
                      <Download size={12} /> Export PNG ({tex.w}×{tex.h})
                    </button>
                    <button type="button" onClick={saveAsDraft}
                      className="flex w-full items-center gap-1.5 rounded-lg border border-border px-2 py-1.5 text-[11px]">
                      <Save size={12} /> Keep as a draft
                    </button>
                  </PanelSection>
                </>
              )}

              {panel === "parts" && (
                <>
                  <PanelSection title="Layer">
                    <div className="flex gap-1">
                      {(["base", "overlay"] as Layer[]).map((id) => (
                        <button key={id} type="button" onClick={() => chooseLayer(id)}
                          title={LAYER_HINTS[id]}
                          className={`flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] ${layer === id ? "bg-accent text-accent-fg" : ""}`}>
                          {LAYER_NAMES[id]}
                        </button>
                      ))}
                    </div>
                    <p className="mt-1 text-[10px] leading-snug text-muted">{LAYER_HINTS[layer]}</p>
                    <div className="mt-2 flex items-center gap-2">
                      <Toggle label="Show body" on={show.base} onChange={(value) => toggleLayerVisible("base", value)} />
                      <Toggle label="Show outer" on={show.overlay} onChange={(value) => toggleLayerVisible("overlay", value)} />
                    </div>
                    <Toggle label="Free draw (paint outside the layer)" on={!locked} onChange={(value) => setLocked(!value)} />
                    <p className="text-[10px] leading-snug text-muted">
                      {locked
                        ? `Locked: only ${LAYER_NAMES[layer]} pixels take paint.`
                        : "Free draw: paint lands on both layers, wherever you click."}
                    </p>
                  </PanelSection>
                  <PanelSection title="Clear">
                    <div className="flex gap-1">
                      <button type="button" onClick={() => clearPartAt({ x: Math.floor(tex.w / 2), y: Math.floor(tex.h / 2) })}
                        className="flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] hover:bg-elevated">
                        Clear a part
                      </button>
                      <button type="button" onClick={() => clearPartAt(null)}
                        className="flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] hover:bg-elevated">
                        Clear everything
                      </button>
                    </div>
                    <p className="text-[10px] leading-snug text-muted">
                      Clearing a part empties the pixels under the middle of the texture; everything clears both layers.
                    </p>
                  </PanelSection>
                  <PanelSection title="Parts">
                    <PartDiagram hidden={hiddenParts}
                      onToggle={(id) => setHiddenParts((list) => list.includes(id) ? list.filter((other) => other !== id) : [...list, id])}
                      onShowAll={() => setHiddenParts([])} />
                    <div className="grid grid-cols-2 gap-1">
                      {PART_ORDER.map((id) => (
                        <button key={id} type="button"
                          onClick={() => { setNotice(`Cleared ${PART_LABELS[id].toLowerCase()}`); clearPartAt(partCentre(id)); }}
                          className="rounded-lg border border-border px-2 py-1 text-[10px]">
                          Clear {PART_LABELS[id].toLowerCase()}
                        </button>
                      ))}
                    </div>
                  </PanelSection>
                  {kind === "skin" && (
                    <PanelSection title="Model">
                      <div className="flex gap-1">
                        {(["classic", "slim"] as SkinVariant[]).map((id) => (
                          <button key={id} type="button" onClick={() => { setVariant(id); pushSnapshot("Changed model", id); }}
                            className={`flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] ${variant === id ? "bg-accent text-accent-fg" : ""}`}>
                            {id === "classic" ? "Steve" : "Alex"}
                          </button>
                        ))}
                      </div>
                    </PanelSection>
                  )}
                  <PanelSection title="Templates">
                    <div className="flex flex-wrap gap-1">
                      <button type="button" onClick={() => { setNotice("Blank canvas"); clearPartAt(null); }}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Blank</button>
                      <button type="button"
                        onClick={() => {
                          const current = beginImport();
                          const image = new Image();
                          image.onload = () => {
                            if (!current() || !paintImage(image)) return;
                            setVariant("classic");
                            pushSnapshot("Steve template", "classic");
                          };
                          image.src = steveDataUrl;
                        }}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Steve template</button>
                      <button type="button" onClick={buildCharacter}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]"><Sparkles size={10} className="inline" /> Character builder</button>
                    </div>
                  </PanelSection>
                </>
              )}

              {panel === "symmetry" && (
                <>
                  <PanelSection title="Mirror">
                    <div className="space-y-1">
                      {/* Two mirrors, both through the middle of the face being
                          painted: left ↔ right, and top ↔ bottom, of that one
                          surface. Nothing crosses into a neighbouring part. */}
                      <AxisSwitch label="Left and right" hint="Through the middle of the face you paint"
                        on={symmetry.x} onChange={(value) => setSymmetry((s) => ({ ...s, x: value }))} />
                      <AxisSwitch label="Top and bottom" hint="Through its horizontal middle"
                        on={symmetry.y} onChange={(value) => setSymmetry((s) => ({ ...s, y: value }))} />

                      <p className="text-[10px] leading-snug text-muted">
                        Both mirrors stay on the face under the pen: a stroke on the left of the chest
                        lands on its right, never on the arm.
                      </p>
                    </div>
                    {kind === "skin" && (
                      <div className={`mt-2 transition-opacity ${mirrorOn ? "" : "pointer-events-none opacity-40"}`}>
                        <p className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-muted">Copies into</p>
                        <div className="flex gap-1">
                          {([["base", "Body"], ["sleeves", "Outer layer"], ["both", "Both"]] as const).map(([id, label]) => (
                            <button key={id} type="button" onClick={() => setSymmetry((s) => ({ ...s, scope: id }))}
                              aria-pressed={symmetry.scope === id}
                              // `pointer-events-none` alone leaves the buttons in the tab
                              // order, where Enter still changes a state nobody can see.
                              disabled={!mirrorOn}
                              className={`flex-1 rounded-lg border border-border px-1 py-1 text-[10px] font-semibold transition disabled:cursor-not-allowed ${
                                symmetry.scope === id ? "border-transparent bg-accent text-accent-fg" : "text-muted hover:text-fg"
                              }`}>
                              {label}
                            </button>
                          ))}
                        </div>
                        <p className="mt-1 text-[10px] leading-snug text-muted">Where the mirrored copy of a stroke lands.</p>
                      </div>
                    )}
                    <p className="mt-1 text-[10px] leading-snug text-muted">
                      {symmetry.x && symmetry.y
                        ? "Each point lands four times: itself and its reflection on both axes."
                        : mirrorOn
                          ? "Each point lands twice: itself and its reflection across the middle."
                          : "Off: strokes land only where you paint."}
                    </p>
                  </PanelSection>
                  <PanelSection title="Copy a limb">
                    <div className="grid grid-cols-2 gap-1">
                      <button type="button" onClick={() => { const ctx = target(); if (ctx) { copyLimb(ctx, "arm", layer, variant); pushSnapshot("Copied arm"); } }}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Arm → other arm</button>
                      <button type="button" onClick={() => { const ctx = target(); if (ctx) { copyLimb(ctx, "leg", layer, variant); pushSnapshot("Copied leg"); } }}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Leg → other leg</button>
                    </div>
                  </PanelSection>
                  <PanelSection title="Flip a part">
                    <div className="grid grid-cols-2 gap-1">
                      {PART_ORDER.map((id) => (
                        <button key={id} type="button"
                          onClick={() => { const ctx = target(); if (ctx) { flipRegionVertical(ctx, parts[id][layer]); pushSnapshot("Flipped"); } }}
                          className="rounded-lg border border-border px-2 py-1 text-[10px]">
                          {PART_LABELS[id]}
                        </button>
                      ))}
                    </div>
                  </PanelSection>
                </>
              )}

              {panel === "palette" && (
                <>
                  <PanelSection title="This texture">
                    <button type="button"
                      onClick={() => { customPalette.current = false; refreshSwatches(); setNotice("Swatches refreshed from the texture."); }}
                      className="w-full rounded-lg border border-border px-2 py-1.5 text-[11px]">
                      Palette from this {noun}
                    </button>
                  </PanelSection>
                  <PanelSection title="Saved palettes">
                    <div className="flex gap-1">
                      <input value={paletteName} onChange={(event) => setPaletteName(event.target.value)}
                        placeholder="Palette name"
                        className="min-w-0 flex-1 rounded-lg border border-border bg-bg px-2 py-1 text-[11px]" />
                      <button type="button" onClick={addPalette}
                        className="rounded-lg border border-border px-2 py-1 text-[11px]">Add</button>
                    </div>
                    {palettes.length === 0 && <p className="text-[10px] text-muted">No palettes saved yet.</p>}
                    {palettes.map((palette) => (
                      <div key={palette.name} className="flex items-center gap-1">
                        <button type="button" onClick={() => { customPalette.current = true; setSwatches(palette.colours); setNotice(`${palette.name} loaded.`); }}
                          className="min-w-0 flex-1 truncate rounded-lg border border-border px-2 py-1 text-left text-[10px]">
                          {palette.name} · {palette.colours.length}
                        </button>
                        <button type="button" title="Delete palette"
                          onClick={() => setPalettes(removePalette(palette.name))}
                          className="rounded border border-border p-1"><Trash2 size={10} /></button>
                      </div>
                    ))}
                  </PanelSection>
                  <PanelSection title="Import">
                    <FileButton label="Palette from a picture" accept="image/*" onFile={importPaletteFromImage} />
                    <FileButton label="Import .hex / .gpl" accept=".hex,.gpl,text/plain" onFile={importPalette} />
                    <div className="grid grid-cols-2 gap-1">
                      <button type="button"
                        onClick={() => download(`data:text/plain;charset=utf-8,${encodeURIComponent(paletteToHexFile(swatches))}`, "hex", `${noun}-palette`)}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Download .hex</button>
                      <button type="button"
                        onClick={() => download(`data:text/plain;charset=utf-8,${encodeURIComponent(paletteToGplFile(noun, swatches))}`, "gpl", `${noun}-palette`)}
                        className="rounded-lg border border-border px-2 py-1 text-[10px]">Download .gpl</button>
                    </div>
                  </PanelSection>
                </>
              )}

              {panel === "import" && (
                <>
                  <PanelSection title="From a player name">
                    <UsernameImport onImport={importByUsername} state={lookup} />
                    <p className="text-[10px] text-muted">
                      Reads the public skin and cape Minecraft publishes for that name. Works offline from your own files too.
                    </p>
                  </PanelSection>
                  <PanelSection title="From your files">
                    <FileButton label="Upload a texture" accept="image/png,image/webp" onFile={loadFile} />
                  </PanelSection>
                  <PanelSection title="Share">
                    <button type="button"
                      onClick={async () => {
                        try {
                          const blob = await (await fetch(flatten())).blob();
                          await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
                          setNotice("Texture copied to the clipboard.");
                        } catch {
                          setError("This build cannot copy an image to the clipboard; export the PNG instead.");
                        }
                      }}
                      className="w-full rounded-lg border border-border px-2 py-1.5 text-[11px]">
                      Copy the texture to the clipboard
                    </button>
                    <p className="text-[10px] text-muted">
                      There is no upload host behind a share link, so the texture travels as a file.
                    </p>
                  </PanelSection>
                </>
              )}

              {panel === "more" && (
                <>
                  <PanelSection title="View">
                    <button type="button" title="Hold to see the texture as it was"
                      onPointerDown={() => setComparing(true)} onPointerUp={() => setComparing(false)}
                      onPointerCancel={() => setComparing(false)} onPointerLeave={() => setComparing(false)}
                      className="w-full rounded-lg border border-border px-2 py-1.5 text-[11px] hover:bg-elevated">
                      Compare (hold)
                    </button>
                    <div className="flex gap-1">
                      <button type="button" onClick={() => setGuides(value => !value)}
                        aria-pressed={guides}
                        className={`flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] ${guides ? "bg-accent text-accent-fg" : ""}`}>
                        Guides
                      </button>
                      <button type="button" onClick={() => setNames((current) => !current)}
                        aria-pressed={names}
                        className={`flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] transition ${names ? "bg-accent text-accent-fg" : ""}`}>
                        Part names
                      </button>
                      <button type="button" onClick={() => setGrid((current) => !current)}
                        aria-pressed={grid}
                        className={`flex-1 rounded-lg border border-border px-2 py-1.5 text-[11px] transition ${grid ? "bg-accent text-accent-fg" : ""}`}>
                        Grid
                      </button>
                    </div>
                    <button type="button" onClick={() => setTips(true)}
                      className="w-full rounded-lg border border-border px-2 py-1.5 text-[11px] hover:bg-elevated">
                      Show the tips again
                    </button>
                  </PanelSection>
                  {kind === "skin" && <PanelSection title="Layers">
                    {(["base", "overlay"] as Layer[]).map((id) => (
                      <div key={id} className={`flex items-center gap-1 rounded-lg border px-2 py-1 ${layer === id ? "border-fg" : "border-border"}`}>
                        <button type="button" onClick={() => chooseLayer(id)} className="flex-1 text-left text-[11px]"
                          title={LAYER_HINTS[id]}>
                          {LAYER_NAMES[id]}
                        </button>
                        <input type="checkbox" checked={id === "base" ? show.base : show.overlay}
                          onChange={(event) => toggleLayerVisible(id, event.target.checked)} />
                      </div>
                    ))}
                  </PanelSection>}
                  <PanelSection title="History">
                    <div className="max-h-40 space-y-0.5 overflow-y-auto">
                      {historyRef.current.map((entry, index) => (
                        <button key={`${entry.label}-${index}`} type="button" onClick={() => restore(index)}
                          className={`block w-full truncate rounded px-2 py-1 text-left text-[10px] ${index === history.cursor ? "bg-accent text-accent-fg" : "hover:bg-panel"}`}>
                          {index + 1}. {entry.label}
                        </button>
                      ))}
                    </div>
                  </PanelSection>
                  {selectionPanel}
                  <PanelSection title="Drafts">
                    <button type="button" onClick={saveAsDraft}
                      className="w-full rounded-lg border border-border px-2 py-1.5 text-[11px]">Keep this as a draft</button>
                    {matchingDrafts.length === 0 && <p className="text-[10px] text-muted">No drafts kept yet.</p>}
                    {matchingDrafts.map((draft) => (
                      <div key={draft.id} className="flex items-center gap-1">
                        <button type="button" onClick={() => restoreDraft(draft)}
                          className="min-w-0 flex-1 truncate rounded-lg border border-border px-2 py-1 text-left text-[10px]">
                          {draft.kind} · {draft.width}px · {new Date(draft.at).toLocaleString()}
                        </button>
                        <button type="button" title="Delete draft" onClick={() => setDrafts(removeDraft(draft.id))}
                          className="rounded border border-border p-1"><Trash2 size={10} /></button>
                      </div>
                    ))}
                  </PanelSection>

                </>
              )}
            </div>

            <div className="space-y-1 border-t border-border p-2">
              <input maxLength={64} value={name} onChange={(event) => setName(event.target.value)}
                placeholder={sourceName ?? `Name for the new ${noun}`}
                className="w-full rounded-lg border border-border bg-bg px-2 py-1.5 text-[11px]" />
              {canReplace && kind === "skin" && (
                <button type="button" disabled={saving} onClick={() => void save(false)}
                  className="w-full rounded-lg border border-border px-3 py-1.5 text-[11px] font-semibold disabled:opacity-50">
                  Save as new
                </button>
              )}
              <button type="button" disabled={saving || status !== "ready"} onClick={() => void save(canReplace)}
                className="w-full rounded-lg bg-accent px-3 py-1.5 text-xs font-semibold text-accent-fg disabled:opacity-50">
                {saving ? "Saving…" : canReplace ? `Replace ${sourceName}` : kind === "cape" ? "Save as a new cape" : `Save ${noun}`}
              </button>
              {kind === "cape" && (
                <p className="text-[10px] text-muted">
                  A cape is never overwritten — this lands in the wardrobe as the next Cape.
                </p>
              )}
              {oversized && (
                <p className="text-[10px] text-amber-500">
                  This texture is {oversized.width} × {oversized.height}; the editor paints {tex.w} × {tex.h}, so it can only be
                  saved as a new {noun}.
                </p>
              )}
            </div>
          </aside>
        </div>

        {storageError && <p role="alert" className="text-sm text-red-400">Recovery storage unavailable. Export a PNG before closing.</p>}
        {recovery && (
          <dialog ref={node => { if (node && !node.open) node.showModal(); }}
            onCancel={event => event.preventDefault()} aria-label="Recover unsaved work"
            className="m-auto rounded-xl border border-border bg-bg p-4 text-fg backdrop:bg-black/60">
            <p>Recover your unsaved {noun}?</p>
            {error && <p role="alert">{error}</p>}
            <div className="mt-3 flex justify-end gap-4">
              <button onClick={() => { ++importSequence.current; clearRecovery(); setRecovery(null); }}>Discard recovery</button>
              <button disabled={status === "loading"} onClick={() => void restoreDraft(recovery)}>Restore edits</button>
            </div>
          </dialog>
        )}
        {confirming && (
          <div className="absolute inset-0 z-50 grid place-items-center bg-black/50">
            <div role="alertdialog" aria-modal="true" aria-labelledby="editor-leave-title"
              className="w-[min(440px,92%)] rounded-xl border border-border bg-bg p-4">
              <p id="editor-leave-title" className="text-sm font-semibold">You have unsaved changes</p>
              <p className="mt-1 text-xs text-muted">
                Save before going back, or leave the {noun} as it was.
              </p>
              <div className="mt-3 flex flex-wrap justify-end gap-2">
                <button type="button" onClick={() => { leaving.current.pending = null; setConfirming(false); }}
                  className="rounded-lg border border-border px-3 py-1.5 text-xs">Keep editing</button>
                <button type="button" onClick={() => { clearRecovery(); onClose(); leaveTo(); }}
                  className="rounded-lg border border-red-700/60 px-3 py-1.5 text-xs font-semibold text-red-400">Discard</button>
                <button type="button" disabled={saving || status !== "ready"}
                  onClick={async () => {
                    // A failed save keeps the editor open with the error showing.
                    setConfirming(false);
                    if (await save(canReplace)) leaveTo();
                  }}
                  className="rounded-lg bg-fg px-3 py-1.5 text-xs font-semibold text-bg disabled:opacity-50">
                  {saving ? "Saving…" : "Save and go back"}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
      {tip && (
        <div
          id="editor-tip"
          role="tooltip"
          style={{
            left: tip.x,
            top: tip.y,
            transform: `translateY(-50%)${tip.side === "left" ? " translateX(-100%)" : ""}`,
          }}
          className="pointer-events-none fixed z-50 max-w-56 rounded-lg border border-border bg-elevated px-2 py-1 text-[11px] text-fg shadow-xl"
        >
          <span className="font-semibold">{tip.label}</span>
          {tip.hint && <span className="mt-0.5 block text-[10px] leading-snug text-muted">{tip.hint}</span>}
        </div>
      )}
    </div>
  );
};

const PanelSection: React.FC<{ title: string; children: React.ReactNode }> = ({ title, children }) => (
  <section className="space-y-1.5">
    <p className="text-[10px] font-semibold uppercase tracking-wide text-muted">{title}</p>
    {children}
  </section>
);

/** A named switch with a line about what it does, on the launcher's accent. */
const AxisSwitch: React.FC<{
  label: string; hint: string; on: boolean; onChange: (value: boolean) => void;
}> = ({ label, hint, on, onChange }) => (
  <button type="button" onClick={() => onChange(!on)} aria-pressed={on}
    className="flex w-full items-center justify-between gap-2 rounded-xl border border-border bg-surface px-2 py-1.5 text-left transition hover:bg-elevated">
    <span className="min-w-0">
      <span className="block text-[11px] font-semibold text-fg">{label}</span>
      <span className="block text-[10px] text-muted">{hint}</span>
    </span>
    <span aria-hidden="true"
      className={`relative h-4 w-7 shrink-0 rounded-full transition-colors ${on ? "bg-accent" : "border border-border bg-elevated"}`}>
      <span className={`absolute top-0.5 h-3 w-3 rounded-full transition-[left] ${on ? "left-3.5 bg-accent-fg" : "left-0.5 bg-muted"}`} />
    </span>
  </button>
);

const Toggle: React.FC<{ label: string; on: boolean; onChange: (value: boolean) => void }> = ({ label, on, onChange }) => (
  <label className="flex items-center gap-2 text-[10px]">
    <input type="checkbox" checked={on} onChange={(event) => onChange(event.target.checked)} />
    {label}
  </label>
);

const Range: React.FC<{
  label: string; value: number; min: number; max: number; step?: number;
  onChange: (value: number) => void; suffix?: string;
}> = ({ label, value, min, max, step = 1, onChange, suffix }) => (
  <label className="block text-[10px] text-muted">
    <span className="flex justify-between">
      <span>{label}</span>
      <span className="text-fg">{value}{suffix}</span>
    </span>
    <input type="range" min={min} max={max} step={step} value={value}
      onChange={(event) => onChange(Number(event.target.value))}
      className="w-full" />
  </label>
);

const FileButton: React.FC<{ label: string; accept: string; onFile: (file: File) => void }> = ({ label, accept, onFile }) => {
  const picker = useRef<HTMLInputElement>(null);
  return <>
    <button type="button" onClick={() => picker.current?.click()}
      className="flex w-full items-center gap-1.5 rounded-lg border border-border px-2 py-1.5 text-[11px] hover:bg-panel">
      <Upload size={12} /> {label}
    </button>
    <input ref={picker} type="file" accept={accept} className="hidden" tabIndex={-1} aria-hidden="true"
      onChange={(event) => {
        const file = event.target.files?.[0];
        if (file) onFile(file);
        event.target.value = "";
      }} />
  </>;
};

const UsernameImport: React.FC<{
  onImport: (name: string) => void;
  state: { busy: boolean; message: string; failed: boolean };
}> = ({ onImport, state }) => {
  const [value, setValue] = useState("");
  const [history, setHistory] = useState<string[]>(() => {
    try {
      const raw = localStorage.getItem("twilight.skinLookups.v1");
      const parsed: unknown = raw ? JSON.parse(raw) : [];
      return Array.isArray(parsed)
        ? parsed.filter((entry): entry is string => typeof entry === "string").slice(0, 6)
        : [];
    } catch {
      return [];
    }
  });
  const submit = () => {
    const clean = value.trim();
    if (!clean) return;
    onImport(clean);
    const next = [clean, ...history.filter((entry) => entry.toLowerCase() !== clean.toLowerCase())].slice(0, 6);
    setHistory(next);
    try {
      localStorage.setItem("twilight.skinLookups.v1", JSON.stringify(next));
    } catch {
      // Lookup history is a convenience; failing to keep it changes nothing.
    }
  };
  return (
    <div className="space-y-1">
      <div className="flex gap-1">
        <input value={value} onChange={(event) => setValue(event.target.value)}
          placeholder="Minecraft name"
          className="min-w-0 flex-1 rounded-lg border border-border bg-bg px-2 py-1 text-[11px]" />
        <button type="button" onClick={submit} disabled={state.busy || !value.trim()}
          className="rounded-lg bg-accent px-2.5 py-1 text-[11px] font-semibold text-accent-fg disabled:opacity-50">
          {state.busy ? "Getting…" : "Get"}
        </button>
      </div>
      {(state.busy || state.message) && (
        <p role="status" aria-live="polite"
          className={`text-[10px] leading-snug ${state.failed ? "text-red-400" : "text-muted"}`}>
          {state.message}
        </p>
      )}
      {history.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {history.map((entry) => (
            <button key={entry} type="button" onClick={() => { setValue(entry); onImport(entry); }}
              className="rounded border border-border px-1.5 py-0.5 text-[10px] text-muted">{entry}</button>
          ))}
        </div>
      )}
    </div>
  );
};
