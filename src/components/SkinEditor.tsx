import React, { useCallback, useEffect, useRef, useState } from "react";
import { Eraser, PaintBucket, Pencil, Pipette, Redo2, Undo2, X } from "lucide-react";
import { SkinHead } from "./SkinHead";

export type EditorKind = "skin" | "cape";

type Tool = "pencil" | "eraser" | "fill" | "picker";

/** Texture size Minecraft reads for each asset, and the words used in the UI. */
const SIZES: Record<EditorKind, { width: number; height: number; noun: string }> = {
  skin: { width: 64, height: 64, noun: "skin" },
  cape: { width: 64, height: 32, noun: "cape" },
};

/**
 * The UV islands Minecraft reads. Drawn as a faint outline so a pixel lands on
 * the part the player expects; the overlay layer of each part sits in its own
 * box beside the base one.
 */
const GUIDES: Record<EditorKind, { x: number; y: number; w: number; h: number; name: string }[]> = {
  skin: [
    { x: 0, y: 0, w: 32, h: 16, name: "Head" },
    { x: 32, y: 0, w: 32, h: 16, name: "Hat" },
    { x: 0, y: 16, w: 16, h: 16, name: "Right leg" },
    { x: 16, y: 16, w: 24, h: 16, name: "Body" },
    { x: 40, y: 16, w: 16, h: 16, name: "Right arm" },
    { x: 0, y: 32, w: 56, h: 16, name: "Clothing" },
    { x: 0, y: 48, w: 16, h: 16, name: "Left leg" },
    { x: 16, y: 48, w: 16, h: 16, name: "Left leg" },
    { x: 32, y: 48, w: 16, h: 16, name: "Left arm" },
    { x: 48, y: 48, w: 16, h: 16, name: "Left sleeve" },
  ],
  cape: [
    { x: 1, y: 1, w: 10, h: 16, name: "Cape" },
    { x: 12, y: 1, w: 10, h: 16, name: "Elytra" },
  ],
};

const SWATCHES = [
  "#f2d0b3", "#d8a07b", "#a86f4c", "#6f4630",
  "#e8e8e8", "#9aa0a6", "#3c3c3c", "#111114",
  "#c0392b", "#e07a1f", "#f1c40f", "#4d9a3a",
  "#2f7fb5", "#3b4fa0", "#7d4bb5", "#d05a9a",
];

const TOOLS: { id: Tool; name: string; key: string; Icon: typeof Pencil }[] = [
  { id: "pencil", name: "Pencil", key: "P", Icon: Pencil },
  { id: "eraser", name: "Eraser", key: "E", Icon: Eraser },
  { id: "fill", name: "Fill", key: "B", Icon: PaintBucket },
  { id: "picker", name: "Pick colour", key: "I", Icon: Pipette },
];

const MAX_UNDO = 40;

/**
 * Give a 64×32 legacy skin the left arm and leg a 64×64 texture is expected to
 * carry. The game mirrors the right limbs for a legacy texture; once the editor
 * saves a square one, nothing mirrors for it, so the copies are baked in here.
 */
function modernizeLegacySkin(ctx: CanvasRenderingContext2D) {
  const mirror = (sx: number, sy: number, w: number, h: number, dx: number, dy: number) => {
    const source = ctx.getImageData(sx, sy, w, h);
    const target = ctx.createImageData(w, h);
    for (let y = 0; y < h; y += 1) {
      for (let x = 0; x < w; x += 1) {
        const from = (y * w + (w - 1 - x)) * 4;
        const to = (y * w + x) * 4;
        target.data[to] = source.data[from];
        target.data[to + 1] = source.data[from + 1];
        target.data[to + 2] = source.data[from + 2];
        target.data[to + 3] = source.data[from + 3];
      }
    }
    ctx.putImageData(target, dx, dy);
  };
  // Right leg -> left leg, face by face, flipped across the seam.
  mirror(4, 16, 4, 4, 20, 48);
  mirror(8, 16, 4, 4, 24, 48);
  mirror(8, 20, 4, 12, 16, 52);
  mirror(4, 20, 4, 12, 20, 52);
  mirror(0, 20, 4, 12, 24, 52);
  mirror(12, 20, 4, 12, 28, 52);
  // Right arm -> left arm.
  mirror(44, 16, 4, 4, 36, 48);
  mirror(48, 16, 4, 4, 40, 48);
  mirror(48, 20, 4, 12, 32, 52);
  mirror(44, 20, 4, 12, 36, 52);
  mirror(40, 20, 4, 12, 40, 52);
  mirror(52, 20, 4, 12, 44, 52);
}

function hexOf(rgba: Uint8ClampedArray | number[]): string {
  return "#" + [rgba[0], rgba[1], rgba[2]].map(value => value.toString(16).padStart(2, "0")).join("");
}

function parseHex(hex: string): [number, number, number] {
  const clean = /^#[0-9a-f]{6}$/i.test(hex) ? hex : "#000000";
  return [1, 3, 5].map(at => Number.parseInt(clean.slice(at, at + 2), 16)) as [number, number, number];
}

/** Colours already on the texture, so a skin's own palette is one click away. */
function textureSwatches(ctx: CanvasRenderingContext2D, width: number, height: number): string[] {
  const data = ctx.getImageData(0, 0, width, height).data;
  const seen = new Set<string>();
  for (let at = 0; at < data.length && seen.size < 12; at += 4) {
    if (data[at + 3] < 24) continue;
    seen.add(hexOf(data.slice(at, at + 3)));
  }
  return [...seen];
}

export interface SkinEditorProps {
  kind: EditorKind;
  /** Texture being edited, or null for a blank one. */
  initial: string | null;
  /** Name of the asset being edited; absent means this is a new one. */
  sourceName?: string;
  /** Called with the painted PNG. `replace` asks to take the old asset's place. */
  onSave: (png: string, replace: boolean) => Promise<void>;
  onClose: () => void;
}

export const SkinEditor: React.FC<SkinEditorProps> = ({ kind, initial, sourceName, onSave, onClose }) => {
  const size = SIZES[kind];
  const dialog = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const past = useRef<ImageData[]>([]);
  const future = useRef<ImageData[]>([]);
  const drawing = useRef(false);
  const lastPixel = useRef<{ x: number; y: number } | null>(null);

  const [tool, setTool] = useState<Tool>("pencil");
  const [color, setColor] = useState("#c0392b");
  const [brush, setBrush] = useState(1);
  const [zoom, setZoom] = useState(kind === "skin" ? 8 : 10);
  const [guides, setGuides] = useState(true);
  const [swatches, setSwatches] = useState<string[]>(SWATCHES);
  const [history, setHistory] = useState({ past: 0, future: 0, dirty: false });
  const [preview, setPreview] = useState<string | null>(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  // A texture larger than the canvas would be cropped on save, so it may not
  // replace the original: the player keeps the big one and gets a new copy.
  const [oversized, setOversized] = useState<{ width: number; height: number } | null>(null);
  // Nothing may be painted or exported until the texture is actually on the
  // canvas: saving a half-loaded one would overwrite the original with blank.
  const [status, setStatus] = useState<"loading" | "ready" | "failed">(initial ? "loading" : "ready");
  const [confirming, setConfirming] = useState(false);

  const context = useCallback(() => canvas.current?.getContext("2d", { willReadFrequently: true }) ?? null, []);

  const remember = useCallback(() => {
    const ctx = context();
    const node = canvas.current;
    if (!ctx || !node) return;
    past.current.push(ctx.getImageData(0, 0, node.width, node.height));
    if (past.current.length > MAX_UNDO) past.current.shift();
    future.current = [];
    setHistory({ past: past.current.length, future: 0, dirty: true });
  }, [context]);

  const refreshPreview = useCallback(() => {
    const node = canvas.current;
    const ctx = context();
    if (!node || !ctx) return;
    setSwatches([...new Set([...textureSwatches(ctx, node.width, node.height).slice(0, 8), ...SWATCHES])].slice(0, 18));
    setPreview(node.toDataURL("image/png"));
  }, [context]);

  // Load the texture once the dialog exists: data URLs never taint the canvas,
  // so saving back to a PNG stays allowed.
  useEffect(() => {
    const node = canvas.current;
    const ctx = context();
    if (!node || !ctx) return;
    ctx.clearRect(0, 0, node.width, node.height);
    if (!initial) {
      refreshPreview();
      return;
    }
    const image = new Image();
    image.onload = () => {
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, node.width, node.height);
      const width = image.naturalWidth;
      const height = image.naturalHeight;
      const tooBig = width > node.width || height > node.height;
      setOversized(tooBig ? { width, height } : null);
      if (tooBig) ctx.drawImage(image, 0, 0, node.width, node.height);
      // A 64x32 legacy skin lands in the top half exactly as the game reads it,
      // so it keeps its pixels instead of being stretched.
      else ctx.drawImage(image, 0, 0);
      if (kind === "skin" && height === 32) modernizeLegacySkin(ctx);
      setStatus("ready");
      refreshPreview();
    };
    image.onerror = () => {
      setStatus("failed");
      setError("That texture could not be read, so it is left untouched. Saving adds a new blank one instead.");
    };
    image.src = initial;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initial]);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  const pixelAt = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const node = canvas.current;
    if (!node) return null;
    const rect = node.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    const x = Math.floor((event.clientX - rect.left) / rect.width * node.width);
    const y = Math.floor((event.clientY - rect.top) / rect.height * node.height);
    if (x < 0 || y < 0 || x >= node.width || y >= node.height) return null;
    return { x, y };
  };

  const stamp = (ctx: CanvasRenderingContext2D, x: number, y: number) => {
    const node = canvas.current;
    if (!node) return;
    if (tool === "eraser") {
      ctx.clearRect(x, y, brush, brush);
      return;
    }
    const [r, g, b] = parseHex(color);
    ctx.fillStyle = `rgb(${r} ${g} ${b})`;
    ctx.fillRect(x, y, brush, brush);
  };

  /** Pixels along the line between two points, so a fast drag never skips. */
  const strokeTo = (ctx: CanvasRenderingContext2D, from: { x: number; y: number }, to: { x: number; y: number }) => {
    const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y), 1);
    for (let step = 0; step <= steps; step += 1) {
      stamp(ctx, Math.round(from.x + (to.x - from.x) * step / steps), Math.round(from.y + (to.y - from.y) * step / steps));
    }
  };

  const floodFill = (ctx: CanvasRenderingContext2D, start: { x: number; y: number }) => {
    const node = canvas.current;
    if (!node) return;
    const image = ctx.getImageData(0, 0, node.width, node.height);
    const data = image.data;
    const width = node.width;
    const height = node.height;
    const at = (x: number, y: number) => (y * width + x) * 4;
    const target = data.slice(at(start.x, start.y), at(start.x, start.y) + 4);
    const [r, g, b] = parseHex(color);
    const replacement = [r, g, b, 255];
    if (target[0] === replacement[0] && target[1] === replacement[1] && target[2] === replacement[2] && target[3] === replacement[3]) return;
    const stack: [number, number][] = [[start.x, start.y]];
    const seen = new Set<number>();
    while (stack.length) {
      const [x, y] = stack.pop()!;
      if (x < 0 || y < 0 || x >= width || y >= height) continue;
      const index = y * width + x;
      if (seen.has(index)) continue;
      seen.add(index);
      const offset = index * 4;
      if (data[offset] !== target[0] || data[offset + 1] !== target[1]
        || data[offset + 2] !== target[2] || data[offset + 3] !== target[3]) continue;
      data[offset] = replacement[0];
      data[offset + 1] = replacement[1];
      data[offset + 2] = replacement[2];
      data[offset + 3] = replacement[3];
      stack.push([x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]);
    }
    ctx.putImageData(image, 0, 0);
  };

  const pickColour = (ctx: CanvasRenderingContext2D, point: { x: number; y: number }) => {
    const data = ctx.getImageData(point.x, point.y, 1, 1).data;
    if (data[3] < 8) return;
    setColor(hexOf(data));
    setTool("pencil");
  };

  const onPointerDown = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const ctx = context();
    const point = pixelAt(event);
    if (!ctx || !point || saving || status !== "ready") return;
    event.currentTarget.setPointerCapture(event.pointerId);
    if (tool === "picker") {
      pickColour(ctx, point);
      return;
    }
    remember();
    drawing.current = true;
    lastPixel.current = point;
    if (tool === "fill") {
      floodFill(ctx, point);
      refreshPreview();
      return;
    }
    stamp(ctx, point.x, point.y);
  };

  const onPointerMove = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (!drawing.current || tool === "fill" || tool === "picker") return;
    const ctx = context();
    const point = pixelAt(event);
    if (!ctx || !point) return;
    strokeTo(ctx, lastPixel.current ?? point, point);
    lastPixel.current = point;
  };

  const endStroke = () => {
    if (!drawing.current) return;
    drawing.current = false;
    lastPixel.current = null;
    refreshPreview();
  };

  const undo = () => {
    const ctx = context();
    const node = canvas.current;
    const previous = past.current.pop();
    if (!ctx || !node || !previous) return;
    future.current.push(ctx.getImageData(0, 0, node.width, node.height));
    ctx.putImageData(previous, 0, 0);
    setHistory({ past: past.current.length, future: future.current.length, dirty: true });
    refreshPreview();
  };

  const redo = () => {
    const ctx = context();
    const node = canvas.current;
    const next = future.current.pop();
    if (!ctx || !node || !next) return;
    past.current.push(ctx.getImageData(0, 0, node.width, node.height));
    ctx.putImageData(next, 0, 0);
    setHistory({ past: past.current.length, future: future.current.length, dirty: true });
    refreshPreview();
  };

  const close = useCallback(() => dialog.current?.close(), []);

  const requestClose = () => {
    if (history.dirty) setConfirming(true);
    else close();
  };

  // P / E / B / I pick a tool, Ctrl+Z steps back, Escape asks before dropping work.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const typing = event.target instanceof HTMLElement
        && event.target.closest("input, textarea, select, [contenteditable='true']");
      if (typing) return;
      if (event.key === "Escape") {
        event.preventDefault();
        requestClose();
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z") {
        event.preventDefault();
        if (event.shiftKey) redo();
        else undo();
        return;
      }
      const match = TOOLS.find(entry => entry.key.toLowerCase() === event.key.toLowerCase());
      if (match && !event.ctrlKey && !event.metaKey && !event.altKey) {
        event.preventDefault();
        setTool(match.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const save = async (replace: boolean) => {
    const node = canvas.current;
    if (!node || saving || status === "loading") return;
    setSaving(true);
    setError("");
    try {
      await onSave(node.toDataURL("image/png"), replace);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setSaving(false);
    }
  };

  const canReplace = Boolean(sourceName) && status === "ready" && !oversized;
  const pixelSize = { width: size.width * zoom, height: size.height * zoom };

  return (
    <dialog
      ref={dialog}
      aria-label={`${sourceName ? "Edit" : "Create"} ${kind}`}
      onCancel={event => { event.preventDefault(); requestClose(); }}
      onClose={onClose}
      className="m-auto w-[min(96vw,64rem)] rounded-2xl border border-border bg-surface p-0 text-fg backdrop:bg-black/70"
    >
      <div className="flex max-h-[88vh] flex-col">
        <header className="flex flex-wrap items-center gap-3 border-b border-border px-5 py-3">
          <h2 className="mr-auto text-sm font-semibold">
            {sourceName ? `Editing ${sourceName}` : `New ${size.noun}`}
            <span className="ml-2 font-normal text-muted">{size.width} × {size.height}</span>
          </h2>
          <button type="button" onClick={requestClose} aria-label="Close editor"
            className="rounded-lg border border-border p-1.5 text-muted hover:text-fg">
            <X className="size-4" />
          </button>
        </header>

        <div className="flex min-h-0 flex-1 flex-wrap gap-4 overflow-auto p-5">
          <div className="flex min-w-0 flex-1 flex-col gap-3">
            <div className="flex flex-wrap items-center gap-1.5">
              {TOOLS.map(({ id, name, key, Icon }) => (
                <button key={id} type="button" title={`${name} (${key})`} aria-pressed={tool === id}
                  onClick={() => setTool(id)}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-[11px] ${
                    tool === id ? "border-accent bg-accent/10 text-fg" : "border-border text-muted hover:text-fg"
                  }`}>
                  <Icon className="size-3.5" /> {name}
                </button>
              ))}
              <span className="mx-1 h-5 w-px bg-border" />
              <button type="button" onClick={undo} disabled={!history.past} aria-label="Undo (Ctrl+Z)"
                className="rounded-lg border border-border p-1.5 text-muted hover:text-fg disabled:opacity-40">
                <Undo2 className="size-3.5" />
              </button>
              <button type="button" onClick={redo} disabled={!history.future} aria-label="Redo (Ctrl+Shift+Z)"
                className="rounded-lg border border-border p-1.5 text-muted hover:text-fg disabled:opacity-40">
                <Redo2 className="size-3.5" />
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-3 text-xs">
              <label className="flex items-center gap-2">
                Colour
                <input type="color" value={color} aria-label="Colour" onChange={event => setColor(event.target.value)}
                  className="size-7 cursor-pointer rounded border border-border bg-transparent" />
              </label>
              <label className="flex items-center gap-2">
                Brush
                <input type="range" min={1} max={6} value={brush} aria-label="Brush size"
                  onChange={event => setBrush(event.target.valueAsNumber)} />
                <span className="w-4 tabular-nums text-muted">{brush}</span>
              </label>
              <label className="flex items-center gap-2">
                Zoom
                <input type="range" min={4} max={16} value={zoom} aria-label="Zoom"
                  onChange={event => setZoom(event.target.valueAsNumber)} />
              </label>
              <label className="flex items-center gap-1.5">
                <input type="checkbox" checked={guides} onChange={event => setGuides(event.target.checked)} />
                Part guides
              </label>
            </div>

            <div className="flex flex-wrap gap-1">
              {swatches.map(swatch => (
                <button key={swatch} type="button" aria-label={`Use ${swatch}`} onClick={() => { setColor(swatch); setTool("pencil"); }}
                  style={{ background: swatch }}
                  className={`size-5 rounded border ${color.toLowerCase() === swatch.toLowerCase() ? "border-fg" : "border-border"}`} />
              ))}
            </div>

            <div className="relative self-start overflow-auto rounded-xl border border-border bg-[repeating-conic-gradient(#0003_0_25%,transparent_0_50%)] bg-[length:16px_16px]"
              style={{ maxWidth: "100%" }}>
              <div className="relative" style={pixelSize}>
                <canvas
                  ref={canvas}
                  width={size.width}
                  height={size.height}
                  tabIndex={0}
                  aria-label={`${size.noun} texture`}
                  onPointerDown={onPointerDown}
                  onPointerMove={onPointerMove}
                  onPointerUp={endStroke}
                  onPointerCancel={endStroke}
                  onPointerLeave={endStroke}
                  style={{ width: pixelSize.width, height: pixelSize.height, touchAction: "none", display: "block" }}
                  className="[image-rendering:pixelated] cursor-crosshair"
                />
                {guides && (
                  <svg aria-hidden="true" viewBox={`0 0 ${size.width} ${size.height}`} preserveAspectRatio="none"
                    className="pointer-events-none absolute inset-0 size-full">
                    {GUIDES[kind].map((guide, index) => (
                      <rect key={`${guide.name}-${index}`} x={guide.x} y={guide.y} width={guide.w} height={guide.h}
                        fill="none" stroke="rgb(var(--tw-accent-rgb) / .55)" strokeWidth={0.25}
                        vectorEffect="non-scaling-stroke" />
                    ))}
                  </svg>
                )}
              </div>
            </div>
          </div>

          <aside className="flex w-44 shrink-0 flex-col items-center gap-2 self-start rounded-xl border border-border bg-bg/40 p-3">
            <p className="text-[11px] font-medium text-muted">Preview</p>
            {kind === "skin"
              ? <SkinHead skinUrl={preview ?? ""} plate />
              : <div className="relative aspect-[10/16] w-16 overflow-hidden rounded-md bg-elevated">
                  {preview && <img src={preview} alt="" className="absolute max-w-none [image-rendering:pixelated]"
                    style={{ width: "640%", height: "200%", left: "-10%", top: "-6.25%" }} />}
                </div>}
            <p className="text-center text-[10px] leading-relaxed text-muted">
              {kind === "skin"
                ? "The head updates as you paint."
                : "Cape and elytra areas are outlined on the texture."}
            </p>
          </aside>
        </div>

        {error && <p role="alert" className="border-t border-border px-5 py-2 text-xs text-red-400">{error}</p>}

        {confirming ? (
          <footer className="flex flex-wrap items-center gap-2 border-t border-border px-5 py-3">
            <p className="mr-auto text-xs text-muted">Discard the changes you have not saved?</p>
            <button type="button" onClick={() => setConfirming(false)}
              className="rounded-lg border border-border px-3 py-1.5 text-xs">Keep editing</button>
            <button type="button" onClick={close}
              className="rounded-lg bg-red-700 px-3 py-1.5 text-xs font-semibold text-white">Discard</button>
          </footer>
        ) : (
          <footer className="flex flex-wrap items-center gap-2 border-t border-border px-5 py-3">
            <p className="mr-auto text-[11px] text-muted">
              {status === "loading"
                ? "Reading the texture…"
                : status === "failed"
                  ? "The original is untouched. Saving here adds a new blank texture."
                  : oversized
                    ? `This texture is ${oversized.width} × ${oversized.height}. The editor paints ${size.width} × ${size.height}, so it can only be saved as a new ${size.noun}.`
                    : sourceName
                      ? `Saving asks whether to replace ${sourceName} or keep it.`
                      : `This becomes a new ${size.noun} in your wardrobe and is equipped on save.`}
            </p>
            {sourceName && status !== "loading" && (
              <button type="button" disabled={saving} onClick={() => void save(false)}
                className={`rounded-lg border border-border px-3 py-1.5 text-xs font-semibold disabled:opacity-50 ${
                  canReplace && kind === "cape" ? "bg-fg text-bg" : ""
                }`}>
                Save as new
              </button>
            )}
            <button type="button" disabled={saving || status === "loading"} onClick={() => void save(canReplace)}
              className={`rounded-lg px-3 py-1.5 text-xs font-semibold disabled:opacity-50 ${
                canReplace && kind === "cape" ? "border border-border" : "bg-fg text-bg"
              }`}>
              {saving ? "Saving…" : canReplace ? `Replace ${sourceName}` : `Save ${size.noun}`}
            </button>
          </footer>
        )}
      </div>
    </dialog>
  );
};
