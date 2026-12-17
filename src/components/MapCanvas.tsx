import { useEffect, useRef, useState } from "react";
import { Minus, Plus } from "lucide-react";
import { LauncherBridge as api, type MapColumn, type MapOptions } from "../lib/bridge";
import {
  latestOnly,
  plan,
  bitmapSide,
  restore,
  scales,
  screenFromWorld,
  TILE,
  tileKeyAt,
  worldFromScreen,
  zoomAt,
  type Camera,
  type Point,
} from "../lib/mapTiles";

export interface Controls {
  go: (x: number, z: number, reset?: boolean) => void;
  exportPNG: () => Promise<string>;
}
interface Props {
  requestId: string;
  name: string;
  storageKey: string;
  spawn: [number, number];
  options: MapOptions;
  controls: React.MutableRefObject<Controls | null>;
  unknown: (names: string[]) => void;
}
const pane = "rounded-xl bg-[#17191b]/95 text-xs text-white shadow-lg";
const clamp = (n: number) => Math.max(-30e6, Math.min(30e6, n));
const label = (s?: string | null) => s?.replace(/^minecraft:/, "").replaceAll("_", " ");
export function MapCanvas({ requestId, name, storageKey, spawn, options, controls, unknown }: Props) {
  const generation = useRef(0);
  const canvas = useRef<HTMLCanvasElement>(null);
  const actions = useRef<{ zoom: (step: number) => void; cancel: () => void; retry: () => void } | null>(null);
  const [scale, setScale] = useState(1);
  const [readout, setReadout] = useState("");
  const [announcement, setAnnouncement] = useState("");
  const [status, setStatus] = useState("");
  const [paused, setPaused] = useState(false);
  const [failures, setFailures] = useState(0);
  const [sparse, setSparse] = useState(false);
  useEffect(() => {
    const el = canvas.current!,
      ctx = el.getContext("2d")!;
    const origin = { x: spawn[0], z: spawn[1], scale: 1 };
    let camera = restore(storageKey, origin);
    let bitmapSize = TILE;
    setReadout("");
    setAnnouncement("");
    setSparse(false);
    let pointer: Point | null = null,
      drag: number | null = null,
      previous: Point | null = null;
    let stopped = false,
      cancelled = false,
      first = true,
      epoch = ++generation.current,
      frame = 0,
      hoverTimer = 0,
      speakTimer = 0,
      progressTimer = 0,
      hoverKey = "";
    let w = 0,
      h = 0,
      dpr = 1;
    const images = new Map<string, ImageBitmap>();
    const failed = new Set<string>(),
      active = new Set<string>();
    const columns = new Map<string, MapColumn | null>();
    let tiles: ReturnType<typeof plan> = [];
    let wanted = new Set<string>();
    let showProgress = false;
    const paint = () => {
      if (!frame && !stopped) frame = requestAnimationFrame(draw);
    };
    function invalidate() {
      const through = epoch;
      epoch = ++generation.current;
      active.clear();
      void api.mapCancel(requestId, through).catch(() => {});
    }
    const scheduleColumn = latestOnly();
    function hover() {
      const p = pointer && worldFromScreen(camera, pointer);
      const x = Math.floor(p?.x ?? 0),
        z = Math.floor(p?.z ?? 0);
      const tile = tileKeyAt(x, z);
      const ready = images.has(tile);
      const key = p ? x + "," + z + ":" + ready : "";
      if (key === hoverKey) return;
      hoverKey = key;
      clearTimeout(hoverTimer);
      clearTimeout(speakTimer);
      if (!p) {
        setReadout("");
        setAnnouncement("");
        return;
      }
      const base = "X " + x + " · Z " + z + (ready ? "" : " · not rendered");
      setReadout(base);
      let text = base;
      speakTimer = window.setTimeout(() => setAnnouncement(text), 400);
      if (!ready) return;
      hoverTimer = window.setTimeout(() => void scheduleColumn(async () => {
        if (stopped || hoverKey !== key) return;
        try {
          const info = columns.has(key) ? columns.get(key) : await api.mapColumn(requestId, x, z);
          if (stopped || hoverKey !== key) return;
          if (columns.size >= 256) columns.delete(columns.keys().next().value!);
          columns.set(key, info ?? null);
          text = [
            base,
            label(info?.biome),
            label(info?.block),
            info?.y != null ? "Y " + info.y : null,
            info?.water_depth ? "water " + info.water_depth + " deep" : null,
          ]
            .filter(Boolean)
            .join(" · ");
          setReadout(text);
        } catch {
          /* Coordinates still work for unreadable chunks. */
        }
      }), 80);
    }
    function draw() {
      frame = 0;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      ctx.imageSmoothingEnabled = camera.scale < 1;
      const size = TILE * camera.scale;
      for (const t of tiles) {
        if (!t.visible) continue;
        const pos = screenFromWorld(camera, { x: t.x * TILE, z: t.z * TILE });
        const x = Math.round(w / 2 + pos.x),
          y = Math.round(h / 2 + pos.z);
        const img = images.get(t.key);
        if (img) {
          ctx.fillStyle = "#171b20";
          for (let n = 0; n < size; n += 64) {
            ctx.fillRect(x + n, y, 1, size);
            ctx.fillRect(x, y + n, size, 1);
          }
          ctx.drawImage(img, x, y, size, size);
        } else {
          ctx.save();
          ctx.beginPath();
          ctx.rect(x, y, size, size);
          ctx.clip();
          ctx.strokeStyle = failed.has(t.key) ? "#563737" : "#171b20";
          ctx.beginPath();
          for (let n = 0; n < 2 * size; n += 18) {
            ctx.moveTo(x + n, y);
            ctx.lineTo(x + n - size, y + size);
          }
          ctx.stroke();
          ctx.restore();
        }
      }
      if (pointer && camera.scale >= 2) {
        const p = worldFromScreen(camera, pointer);
        const q = screenFromWorld(camera, { x: Math.floor(p.x), z: Math.floor(p.z) });
        ctx.strokeStyle = "#fff";
        ctx.strokeRect(Math.floor(w / 2 + q.x) + 0.5, Math.floor(h / 2 + q.z) + 0.5, camera.scale, camera.scale);
      }
      hover();
    }
    async function load(t: ReturnType<typeof plan>[number], run: number) {
      active.add(t.key);
      const stale = () => stopped || run !== epoch || !wanted.has(t.key);
      try {
        const bytes = await api.mapTile(requestId, run, t.x, t.z, options, (names) => {
          if (!stale()) unknown(names);
        });
        if (stale()) return;
        const pixels = new Uint8ClampedArray(bytes);
        const size = bitmapSize;
        const img = await createImageBitmap(
          new ImageData(pixels, TILE, TILE),
          size === TILE ? {} : { resizeWidth: size, resizeHeight: size, resizeQuality: "medium" },
        );
        if (stale()) {
          img.close();
          return;
        }
        if (first && t.key === tileKeyAt(camera.x, camera.z)) {
          first = false;
          let count = 0;
          for (let i = 3; i < pixels.length; i += 4) if (pixels[i]) count++;
          if (count < TILE * TILE * 0.05) setSparse(true);
        }
        images.set(t.key, img);
        paint();
      } catch {
        if (!stale()) {
          failed.add(t.key);
          paint();
        }
      } finally {
        if (run === epoch) active.delete(t.key);
        if (!stopped) pump();
      }
    }
    function pump() {
      if (stopped) return;
      const missing = tiles.filter((t) => !images.has(t.key) && !failed.has(t.key));
      setFailures(failed.size);
      if (cancelled || !missing.length) {
        clearTimeout(progressTimer);
        progressTimer = 0;
        showProgress = false;
        setStatus("");
        return;
      }
      if (!progressTimer)
        progressTimer = window.setTimeout(() => {
          showProgress = true;
          pump();
        }, 300);
      if (showProgress)
        setStatus("Rendering " + (tiles.length - missing.length) + " of " + tiles.length + " tiles…");
      for (const t of missing) {
        if (active.size >= 2) break;
        if (!active.has(t.key)) void load(t, epoch);
      }
    }
    function refresh(c: Camera) {
      camera = { x: clamp(c.x), z: clamp(c.z), scale: c.scale };
      setScale(c.scale);
      cancelled = false;
      setPaused(false);
      const all = plan(camera, w, h);
      // Wide views keep smaller bitmaps within the same 64 MiB pixel budget.
      const visible = all.filter((t) => t.visible).length;
      const nextSize = bitmapSide(visible);
      if (nextSize < bitmapSize || (nextSize > bitmapSize && camera.scale * TILE > bitmapSize)) {
        invalidate();
        bitmapSize = nextSize;
        for (const img of images.values()) img.close();
        images.clear();
      }
      const capacity = Math.floor(64 * (TILE / bitmapSize) ** 2);
      tiles = all.slice(0, capacity);
      wanted = new Set(tiles.map((t) => t.key));
      for (const key of failed) if (!wanted.has(key)) failed.delete(key);
      for (const t of tiles) {
        const img = images.get(t.key);
        if (img) {
          images.delete(t.key);
          images.set(t.key, img);
        }
      }
      const missing = tiles.filter((t) => !images.has(t.key)).length;
      for (const [key, img] of images) {
        if (images.size + missing <= capacity) break;
        if (!wanted.has(key)) {
          img.close();
          images.delete(key);
        }
      }
      paint();
      pump();
    }
    function zoom(step: number, anchor: Point = { x: 0, z: 0 }) {
      const next = scales[scales.indexOf(camera.scale) + step];
      if (next) refresh(zoomAt(camera, anchor, next));
    }
    function locate(e: MouseEvent) {
      const r = el.getBoundingClientRect();
      return { x: e.clientX - r.left - w / 2, z: e.clientY - r.top - h / 2 };
    }
    function wheel(e: WheelEvent) {
      e.preventDefault();
      pointer = locate(e);
      zoom(e.deltaY < 0 ? 1 : -1, pointer);
    }
    function down(e: PointerEvent) {
      if (e.button > 1) return;
      el.focus();
      el.setPointerCapture(e.pointerId);
      drag = e.pointerId;
      pointer = previous = locate(e);
      el.style.cursor = "grabbing";
    }
    function move(e: PointerEvent) {
      pointer = locate(e);
      if (drag === e.pointerId && previous) {
        const dx = pointer.x - previous.x,
          dz = pointer.z - previous.z;
        previous = pointer;
        refresh({ ...camera, x: camera.x - dx / camera.scale, z: camera.z - dz / camera.scale });
      } else paint();
    }
    function up() {
      drag = null;
      previous = null;
      el.style.cursor = "grab";
    }
    function leave() {
      if (drag === null) {
        pointer = null;
        paint();
      }
    }
    function dbl(e: MouseEvent) {
      zoom(1, locate(e));
    }
    function key(e: KeyboardEvent) {
      const amount = (e.shiftKey ? 512 : 64) / camera.scale;
      switch (e.key) {
        case "ArrowLeft":
          refresh({ ...camera, x: camera.x - amount });
          break;
        case "ArrowRight":
          refresh({ ...camera, x: camera.x + amount });
          break;
        case "ArrowUp":
          refresh({ ...camera, z: camera.z - amount });
          break;
        case "ArrowDown":
          refresh({ ...camera, z: camera.z + amount });
          break;
        case "+":
        case "=":
          zoom(1);
          break;
        case "-":
          zoom(-1);
          break;
        case "0":
          if (!e.ctrlKey && !e.metaKey) return;
          refresh({ ...camera, scale: 1 });
          break;
        case "Home":
          refresh(origin);
          break;
        case " ":
          break;
        default:
          return;
      }
      e.preventDefault();
    }
    function resize() {
      w = el.clientWidth;
      h = el.clientHeight;
      dpr = window.devicePixelRatio || 1;
      el.width = Math.round(w * dpr);
      el.height = Math.round(h * dpr);
      refresh(camera);
    }
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    const events = {
      wheel,
      pointerdown: down,
      pointermove: move,
      lostpointercapture: up,
      pointerleave: leave,
      dblclick: dbl,
      keydown: key,
    };
    for (const [event, fn] of Object.entries(events))
      el.addEventListener(event, fn as EventListener, { passive: false });
    function remember() {
      try {
        localStorage.setItem(storageKey, JSON.stringify(camera));
      } catch {
        /* best effort */
      }
    }
    window.addEventListener("pagehide", remember);
    actions.current = {
      zoom,
      cancel() {
        cancelled = true;
        invalidate();
        setPaused(true);
        pump();
      },
      retry() {
        failed.clear();
        refresh(camera);
      },
    };
    controls.current = {
      go(x, z, reset) {
        refresh({ x, z, scale: reset ? 1 : camera.scale });
        el.focus();
      },
      async exportPNG() {
        if (!tiles.length || tiles.some((t) => t.visible && !images.has(t.key)))
          throw Error("Wait for the visible tiles to finish or retry failed tiles.");
        const temp = document.createElement("canvas");
        temp.width = el.width;
        temp.height = el.height;
        const out = temp.getContext("2d")!;
        out.fillStyle = "#0b0d10";
        out.fillRect(0, 0, temp.width, temp.height);
        const last = pointer;
        cancelAnimationFrame(frame);
        pointer = null;
        draw();
        out.drawImage(el, 0, 0);
        pointer = last;
        paint();
        const blob = await new Promise<Blob>((resolve, reject) =>
          temp.toBlob((b) => (b ? resolve(b) : reject(Error("PNG export failed."))), "image/png"),
        );
        return api.mapExport(new Uint8Array(await blob.arrayBuffer()));
      },
    };
    if (!el.closest("section")?.contains(document.activeElement)) el.focus();
    return () => {
      remember();
      stopped = true;
      invalidate();
      observer.disconnect();
      cancelAnimationFrame(frame);
      clearTimeout(progressTimer);
      clearTimeout(hoverTimer);
      clearTimeout(speakTimer);
      window.removeEventListener("pagehide", remember);
      for (const [event, fn] of Object.entries(events)) el.removeEventListener(event, fn as EventListener);
      for (const image of images.values()) image.close();
      controls.current = null;
      actions.current = null;
    };
  }, [requestId, storageKey, options, spawn, controls, unknown]);
  return (
    <div className="relative flex-1 min-h-0 overflow-hidden bg-[#0b0d10] text-white">
      <canvas
        ref={canvas}
        role="img"
        tabIndex={0}
        aria-label={"Map of " + name + ". Arrow keys to pan, plus and minus to zoom, Home to recenter."}
        aria-describedby="map-summary"
        className="absolute inset-0 h-full w-full cursor-grab touch-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent"
      />
      <span id="map-summary" className="sr-only">
        Map of {name}, zoom {scale * 100}%
      </span>
      <span className="sr-only" aria-live="polite">
        {announcement}
      </span>
      <div className="absolute bottom-4 right-4 flex flex-col items-end gap-2">
        <div className={pane + " flex items-center"}>
          <button
            className="p-3 disabled:opacity-40"
            aria-label="Zoom out"
            disabled={scale === 0.25}
            onClick={() => actions.current?.zoom(-1)}
          >
            <Minus size={16} />
          </button>
          <span className="w-12 text-center tabular-nums">{scale * 100}%</span>
          <button
            className="p-3 disabled:opacity-40"
            aria-label="Zoom in"
            disabled={scale === 8}
            onClick={() => actions.current?.zoom(1)}
          >
            <Plus size={16} />
          </button>
        </div>
        {readout && (
          <div className={pane + " pointer-events-none max-w-[45vw] px-3 py-2 tabular-nums"}>{readout}</div>
        )}
      </div>
      <div role="status" className="absolute bottom-4 left-4 max-w-[36%] space-y-2">
        {sparse && (
          <button className={pane + " px-3 py-2 text-left"} onClick={() => setSparse(false)}>
            Most of this area has no terrain — try Recenter or pan to a built area. ×
          </button>
        )}
        {paused ? (
          <p className={pane + " p-3"}>Rendering cancelled. Pan or Recenter to load more.</p>
        ) : (
          status && (
            <p className={pane + " p-3"}>
              {status}{" "}
              <button className="underline" onClick={() => actions.current?.cancel()}>
                Cancel
              </button>
            </p>
          )
        )}
        {failures > 0 && (
          <p className={pane + " p-3"}>
            Could not render {failures} tiles ·{" "}
            <button className="underline" onClick={() => actions.current?.retry()}>
              Retry
            </button>
          </p>
        )}
      </div>
    </div>
  );
}
