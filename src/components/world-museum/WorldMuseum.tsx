import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Profile } from "../../types/launcher";
import type { ProfileWorld, WorldSave } from "../../lib/bridge";
import { LauncherBridge } from "../../lib/bridge";
import type {
  MuseumAdvancements,
  MuseumChunkMap,
  MuseumDimensionMap,
  MuseumManualMarker,
  MuseumRegionCell,
  MuseumStatEntry,
  MuseumSurfaceMarker,
  MuseumSurfaceWindow,
  MuseumWorldFacts,
} from "../../types/worldMuseum";
import { RepoIcon } from "../RepoIcon";

/** The two ways into the museum: a profile's Java world, or a Java backup. */
export type MuseumEntry =
  | { kind: "world"; profile: Profile; world: ProfileWorld }
  | { kind: "backup"; save: WorldSave };

/** A timestamp recorded in the save, or an explicit "we do not have one". */
export function formatRecordedDate(value: string | null | undefined): string {
  if (!value) return "Not recorded";
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "Not recorded" : date.toLocaleString();
}

/** Whole number with thousands separators, the same in every locale. */
export function formatCount(value: number): string {
  return String(Math.trunc(value)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

/** A count with the noun it counts, singular when the count is one. */
export function counted(value: number, one: string, many: string): string {
  return `${formatCount(value)} ${value === 1 ? one : many}`;
}

/** Ticks at 20 to the second, as a compact duration. */
export function formatPlayTime(ticks: number): string {
  const minutes = Math.floor(ticks / 1200);
  if (minutes < 1) return "Less than a minute";
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  const rest = minutes % 60;
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`;
  if (hours > 0) return rest > 0 ? `${hours}h ${rest}m` : `${hours}h`;
  return `${rest}m`;
}

/** Centimetres as metres, or kilometres once the walk passes a kilometre. */
export function formatDistance(centimetres: number): string {
  // Shorter than a metre is shown in centimetres rather than rounded to 0 m.
  if (centimetres < 100) return `${formatCount(centimetres)} cm`;
  const metres = Math.floor(centimetres / 100);
  if (metres < 1000) return `${formatCount(metres)} m`;
  // Floor to the tenth rather than toFixed, which would round 1,999 m up to 2 km.
  const tenths = Math.floor(metres / 100);
  return `${(tenths / 10).toFixed(1).replace(/\.0$/, "")} km`;
}

/** The identifier without its namespace: the file's own words, nothing added. */
export function formatStatId(id: string): string {
  // Only the namespace goes; the rest of the identifier is the file's own path.
  return id.replace(/^minecraft[:.]/, "");
}

/** `minecraft:story/mine_stone` as the words a player sees: "Story · Mine Stone". */
export function formatAdvancementName(id: string): string {
  const path = formatStatId(id);
  return path
    .split("/")
    .map(part => part.split("_").map(word => word.replace(/^\w/, letter => letter.toUpperCase())).join(" "))
    .join(" · ");
}

/** The tab an advancement belongs to, taken from the file's own path. */
export function advancementCategory(id: string): string {
  return formatStatId(id).split("/")[0] ?? "";
}

const button = "inline-flex min-h-11 items-center gap-2 rounded-xl bg-elevated px-3 py-2 text-xs sm:min-h-9";
const iconButton = "grid size-9 place-items-center rounded-lg bg-elevated text-sm leading-none hover:bg-elevated/70 disabled:opacity-40";

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className="break-words text-sm">{value}</dd>
    </div>
  );
}

/** The folder name in the world as the dimension players know it. */
export function formatDimension(source: string): string {
  const known: Record<string, string> = {
    "region": "Overworld",
    "DIM-1/region": "Nether",
    "DIM1/region": "The End",
    "dimensions/minecraft/overworld/region": "Overworld",
    "dimensions/minecraft/the_nether/region": "Nether",
    "dimensions/minecraft/the_end/region": "The End",
  };
  if (known[source]) return known[source];
  const custom = /^dimensions\/[^/]+\/(.+)\/region$/.exec(source);
  return custom ? custom[1].replace(/_/g, " ") : source;
}

/** The colour an advancement's tab is drawn in. Presentation only. */
const CATEGORY_COLOURS: Record<string, string> = {
  story: "#5da06a",
  nether: "#b4543f",
  end: "#7b62b8",
  adventure: "#4b86b4",
  husbandry: "#b5923f",
};

/** A small drawn shape standing for the advancement's tab. */
function AdvancementIcon({ id }: { id: string }) {
  const colour = CATEGORY_COLOURS[advancementCategory(id)] ?? "#7c8794";
  const category = advancementCategory(id);
  const filled = category === "story" || category === "nether" || category === "adventure";
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className="size-4" style={{ color: colour }}
      fill={filled ? "currentColor" : "none"} stroke="currentColor" strokeWidth={filled ? 0 : 1.6}
      strokeLinecap="round" strokeLinejoin="round">
      {category === "story" && <polygon points="12,3 14.6,9.2 21,9.7 16.2,14 17.6,20.4 12,17 6.4,20.4 7.8,14 3,9.7 9.4,9.2" />}
      {category === "nether" && <path d="M12 3c3 4.4 5 6.6 5 9.2a5 5 0 0 1-10 0C7 9.6 9 7.4 12 3z" />}
      {category === "end" && <><ellipse cx="12" cy="12" rx="8.5" ry="4.6" /><circle cx="12" cy="12" r="2.6" fill="currentColor" stroke="none" /></>}
      {category === "adventure" && <path d="M12 2.5l7.5 9.5-7.5 9.5-7.5-9.5z" />}
      {category === "husbandry" && <path d="M12 21V7M12 7c0-2.2 1.6-4.2 4.2-4.4M12 11.4c0-2.2 1.6-4.2 4.2-4.4M12 15.8c0-2.2 1.6-4.2 4.2-4.4" />}
      {!CATEGORY_COLOURS[category] && <circle cx="12" cy="12" r="6" />}
    </svg>
  );
}

/** Completed advancements as an icon grid; every tile names itself on hover and on focus. */
function AdvancementGrid({ facts }: { facts: MuseumAdvancements }) {
  const ids = facts.completed_ids;
  return (
    <section className="rounded-2xl bg-surface p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="font-semibold">Advancements</h2>
        <p className="text-xs text-muted">
          {formatCount(facts.completed)} of {formatCount(facts.recorded)} recorded
        </p>
      </div>
      {ids.length === 0
        ? <p className="mt-2 text-xs text-muted">The file records no completed advancements.</p>
        : <ul aria-label="Completed advancements" className="mt-3 grid grid-cols-[repeat(auto-fill,minmax(44px,1fr))] gap-2">
          {ids.map(id => (
            <li key={id}>
              <button
                type="button"
                aria-label={formatAdvancementName(id)}
                title={formatAdvancementName(id)}
                className="group relative grid size-11 w-full place-items-center rounded-xl bg-elevated hover:bg-elevated/70 focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent">
                <AdvancementIcon id={id} />
                <span className="pointer-events-none absolute -top-1 left-1/2 z-10 hidden w-max max-w-40 -translate-x-1/2 -translate-y-full rounded-lg bg-background px-2 py-1 text-[11px] shadow ring-1 ring-border group-hover:block group-focus-visible:block">
                  {formatAdvancementName(id)}
                </span>
              </button>
            </li>
          ))}
        </ul>}
      <p className="mt-3 text-xs text-muted">{facts.read_from}</p>
      {facts.completed > ids.length &&
        <p className="mt-1 text-xs text-muted">
          {counted(facts.completed - ids.length, "further advancement is", "further advancements are")} recorded but not drawn.
        </p>}
    </section>
  );
}

/** One group of totals in the shape Settings uses: a titled container of rows. */
function StatGroup({ title, rows }: { title: string; rows: Array<{ label: string; value: string }> }) {
  if (rows.length === 0) return null;
  return (
    <section className="rounded-2xl bg-surface">
      <h2 className="px-5 pt-4 text-xs text-muted">{title}</h2>
      <dl className="mt-2 divide-y divide-border/40">
        {rows.map(row => (
          <div key={row.label} className="flex items-baseline justify-between gap-3 px-5 py-3 text-sm">
            <dt className="min-w-0 break-words">{row.label}</dt>
            <dd className="shrink-0 text-muted">{row.value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/** A breakdown the file recorded, folded away until it is asked for. */
function StatBreakdown({ title, entries }: { title: string; entries: MuseumStatEntry[] }) {
  if (entries.length === 0) return null;
  return (
    <details className="group px-5 py-3 text-sm">
      <summary className="cursor-pointer list-none text-xs text-muted marker:hidden">
        <span className="inline-block transition-transform group-open:rotate-90" aria-hidden="true">›</span> {title}
      </summary>
      <ul className="mt-2 space-y-1">
        {entries.map(entry => (
          <li key={entry.id} className="flex justify-between gap-3">
            <span className="break-all">{formatStatId(entry.id)}</span>
            <span className="shrink-0 text-muted">{formatCount(entry.count)}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

/** Chunk extent of one drawn layer. */
interface LayerBounds {
  minX: number;
  maxX: number;
  minZ: number;
  maxZ: number;
}

/**
 * The chunk extent a layer is drawn in.
 *
 * A sampled window is exactly what was coloured; a dimension without colours is
 * framed by the chunks the world actually recorded, not by whole regions, so the
 * coordinates under the cursor never name a chunk that was never written.
 */
function layerBounds(dimension: MuseumDimensionMap, surface: MuseumSurfaceWindow | null): LayerBounds | null {
  const growing = dimension.min_chunk_x <= dimension.max_chunk_x && dimension.min_chunk_z <= dimension.max_chunk_z
    ? {
      minX: dimension.min_chunk_x,
      maxX: dimension.max_chunk_x,
      minZ: dimension.min_chunk_z,
      maxZ: dimension.max_chunk_z,
    }
    : null;
  if (surface) {
    const sampled = {
      minX: surface.min_chunk_x,
      maxX: surface.max_chunk_x,
      minZ: surface.min_chunk_z,
      maxZ: surface.max_chunk_z,
    };
    if (!growing) return sampled;
    return {
      minX: Math.min(sampled.minX, growing.minX),
      maxX: Math.max(sampled.maxX, growing.maxX),
      minZ: Math.min(sampled.minZ, growing.minZ),
      maxZ: Math.max(sampled.maxZ, growing.maxZ),
    };
  }
  if (growing) return growing;
  // No bounds recorded: fall back to whole regions, which is all a header says.
  if (dimension.regions.length === 0) return null;
  const xs = dimension.regions.map(region => region.x);
  const zs = dimension.regions.map(region => region.z);
  return {
    minX: Math.min(...xs) * 32,
    maxX: Math.max(...xs) * 32 + 31,
    minZ: Math.min(...zs) * 32,
    maxZ: Math.max(...zs) * 32 + 31,
  };
}

/** One dimension of the map, with its coloured chunks when they could be read. */
interface MapLayer {
  source: string;
  label: string;
  chunks: number;
  regions: MuseumRegionCell[];
  surface: MuseumSurfaceWindow | null;
  bounds: LayerBounds;
}

const MAP_PIXELS = 640;
const ZOOM_MIN = 0.3;
const ZOOM_MAX = 10;

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

/**
 * The world's own surface as an interactive map.
 *
 * Wheel zooms about the pointer, dragging pans, and the arrow keys and buttons
 * do the same from the keyboard. Only the world's blocks, its spawn and player,
 * and the markers the user placed are drawn: nothing is classified for them.
 */
function WorldMap({
  map,
  recorded,
  manual,
  busy,
  onAdd,
  onRemove,
}: {
  map: MuseumChunkMap;
  recorded: MuseumSurfaceMarker[];
  manual: MuseumManualMarker[];
  busy: boolean;
  onAdd: (name: string, dimension: string, x: number, z: number) => void;
  onRemove: (id: string) => void;
}) {
  const layers = useMemo<MapLayer[]>(() => {
    const chunkOf = (block: number) => Math.floor(block / 16);
    const built: MapLayer[] = [];
    for (const dimension of map.dimensions) {
      const label = formatDimension(dimension.source);
      // The sampler colours one source, not every tab that happens to be called
      // Overworld: a world can hold regions in both overworld folders.
      const sampled = map.surface_source
        ? map.surface_source === dimension.source
        : label === "Overworld";
      const surface = sampled ? map.surface : null;
      const loose = layerBounds(dimension, surface);
      if (!loose) continue;
      // The frame has to hold the points that are drawn, or a spawn outside the
      // sampled window would sit past the edge of its own map.
      const extra: Array<{ x: number; z: number }> = [];
      if (label === "Overworld") extra.push(...recorded.map(marker => ({ x: chunkOf(marker.x), z: chunkOf(marker.z) })));
      extra.push(...manual.filter(marker => marker.dimension === dimension.source).map(marker => ({ x: chunkOf(marker.x), z: chunkOf(marker.z) })));
      const bounds = extra.reduce((box, point) => ({
        minX: Math.min(box.minX, point.x),
        maxX: Math.max(box.maxX, point.x),
        minZ: Math.min(box.minZ, point.z),
        maxZ: Math.max(box.maxZ, point.z),
      }), loose);
      built.push({ source: dimension.source, label, chunks: dimension.chunks, regions: dimension.regions, surface, bounds });
    }
    return built;
  }, [map, recorded, manual]);

  const [active, setActive] = useState(0);
  const layer = layers[Math.min(active, layers.length - 1)];
  const viewport = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ scale: 1, x: 0, y: 0 });
  const [cursor, setCursor] = useState<{ chunkX: number; chunkZ: number; blockX: number; blockZ: number } | null>(null);
  const [placing, setPlacing] = useState(false);
  const [name, setName] = useState("");
  const drag = useRef<{ x: number; y: number; left: number; top: number; moved: boolean } | null>(null);

  const wide = layer ? layer.bounds.maxX - layer.bounds.minX + 1 : 1;
  const high = layer ? layer.bounds.maxZ - layer.bounds.minZ + 1 : 1;
  const cell = Math.max(1, Math.min(10, Math.floor(MAP_PIXELS / Math.max(wide, high, 1))));

  /** Scale and offset that put the whole layer inside the viewport, centred. */
  const fit = useCallback(() => {
    const box = viewport.current;
    if (!box) return;
    const contentW = wide * cell;
    const contentH = high * cell;
    const scale = Math.min(1, Math.min(box.clientWidth / contentW, box.clientHeight / contentH));
    setView({
      scale,
      x: (box.clientWidth - contentW * scale) / 2,
      y: (box.clientHeight - contentH * scale) / 2,
    });
  }, [wide, high, cell]);

  // A new dimension starts fitted, so switching tabs never leaves the map off-screen.
  useEffect(() => {
    fit();
    setCursor(null);
  }, [fit, layer?.source]);

  const zoomAt = useCallback((factor: number, atX?: number, atY?: number) => {
    const box = viewport.current;
    if (!box) return;
    const px = atX ?? box.clientWidth / 2;
    const py = atY ?? box.clientHeight / 2;
    setView(current => {
      const scale = clamp(current.scale * factor, ZOOM_MIN, ZOOM_MAX);
      const grow = scale / current.scale;
      return { scale, x: px - (px - current.x) * grow, y: py - (py - current.y) * grow };
    });
  }, []);

  // React attaches wheel handlers passively at the root, where preventDefault is
  // ignored, so the viewport listens for itself and keeps the page still.
  useEffect(() => {
    const box = viewport.current;
    if (!box) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = box.getBoundingClientRect();
      zoomAt(Math.exp(-event.deltaY * 0.0015), event.clientX - rect.left, event.clientY - rect.top);
    };
    box.addEventListener("wheel", onWheel, { passive: false });
    return () => box.removeEventListener("wheel", onWheel);
  }, [zoomAt]);

  const centreOn = useCallback((blockX: number, blockZ: number) => {
    const box = viewport.current;
    if (!box || !layer) return;
    setView(current => ({
      scale: current.scale,
      x: box.clientWidth / 2 - (blockX / 16 - layer.bounds.minX) * cell * current.scale,
      y: box.clientHeight / 2 - (blockZ / 16 - layer.bounds.minZ) * cell * current.scale,
    }));
  }, [layer, cell]);

  const pointAt = useCallback((clientX: number, clientY: number) => {
    const box = viewport.current;
    if (!box || !layer) return null;
    const rect = box.getBoundingClientRect();
    const baseX = (clientX - rect.left - view.x) / view.scale;
    const baseY = (clientY - rect.top - view.y) / view.scale;
    // Blank space beside the map is not part of the map: a click there would
    // otherwise store a coordinate the map cannot draw.
    if (baseX < 0 || baseY < 0 || baseX >= wide * cell || baseY >= high * cell) return null;
    const column = Math.floor(baseX / cell);
    const row = Math.floor(baseY / cell);
    const chunkX = layer.bounds.minX + column;
    const chunkZ = layer.bounds.minZ + row;
    return {
      chunkX,
      chunkZ,
      blockX: chunkX * 16 + clamp(Math.floor((baseX / cell - column) * 16), 0, 15),
      blockZ: chunkZ * 16 + clamp(Math.floor((baseY / cell - row) * 16), 0, 15),
    };
  }, [layer, cell, view, wide, high]);

  if (!layer) {
    return <p className="rounded-2xl bg-surface p-5 text-xs text-muted">No chunk map was recorded for this world.</p>;
  }

  const placed = manual.filter(marker => marker.dimension === layer.source);
  const recordedHere = layer.label === "Overworld" ? recorded : [];
  const markers = [
    ...recordedHere.map(marker => ({ key: `${marker.kind}:${marker.name}`, name: marker.name, x: marker.x, z: marker.z, kind: marker.kind, id: "" })),
    ...placed.map(marker => ({ key: marker.id, name: marker.name, x: marker.x, z: marker.z, kind: "manual", id: marker.id })),
  ];
  const surfaceCells = layer.surface?.cells ?? [];
  const regionChunks = new Map(layer.regions.map(region => [`${region.x},${region.z}`, region.chunks]));

  return (
    <section aria-label="World map" className="space-y-2">
      <div className="flex flex-wrap items-center gap-1">
        {layers.map((item, index) => (
          <button key={item.source} type="button" aria-pressed={index === active}
            onClick={() => setActive(index)}
            className={`min-h-9 rounded-lg px-3 text-xs ${index === active ? "bg-elevated text-fg" : "text-muted hover:text-fg"}`}>
            {item.label}
          </button>
        ))}
        <span className="ml-auto flex items-center gap-1">
          <button type="button" className={iconButton} aria-label="Zoom out" title="Zoom out" onClick={() => zoomAt(1 / 1.4)}>−</button>
          <button type="button" className={iconButton} aria-label="Zoom in" title="Zoom in" onClick={() => zoomAt(1.4)}>+</button>
          <button type="button" className={iconButton} aria-label="Fit the map" title="Fit" onClick={fit}>⤢</button>
        </span>
      </div>

      <div
        ref={viewport}
        role="application"
        aria-label={`${layer.label} map, ${formatCount(layer.chunks)} chunks`}
        tabIndex={0}
        className={`relative h-[min(70vh,540px)] w-full touch-none overflow-hidden rounded-2xl bg-surface ${placing ? "cursor-crosshair" : "cursor-grab"}`}
        onPointerDown={event => {
          if (placing) return;
          const box = event.currentTarget.getBoundingClientRect();
          drag.current = { x: event.clientX - box.left, y: event.clientY - box.top, left: view.x, top: view.y, moved: false };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={event => {
          const box = event.currentTarget.getBoundingClientRect();
          setCursor(pointAt(event.clientX, event.clientY));
          const started = drag.current;
          if (!started) return;
          const dx = event.clientX - box.left - started.x;
          const dy = event.clientY - box.top - started.y;
          if (Math.abs(dx) + Math.abs(dy) > 3) started.moved = true;
          setView(current => ({ ...current, x: started.left + dx, y: started.top + dy }));
        }}
        onPointerUp={event => {
          const wasDrag = drag.current?.moved;
          drag.current = null;
          if (!placing || wasDrag) return;
          const point = pointAt(event.clientX, event.clientY);
          if (!point) return;
          onAdd(name.trim() || `Marker ${placed.length + 1}`, layer.source, point.blockX, point.blockZ);
          setName("");
        }}
        onPointerCancel={() => { drag.current = null; }}
        onPointerLeave={() => { if (!drag.current) setCursor(null); }}
        onKeyDown={event => {
          const step = 48;
          const moves: Record<string, [number, number]> = {
            ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step],
          };
          if (moves[event.key]) {
            event.preventDefault();
            setView(current => ({ ...current, x: current.x + moves[event.key][0], y: current.y + moves[event.key][1] }));
          } else if (event.key === "+" || event.key === "=") {
            event.preventDefault();
            zoomAt(1.4);
          } else if (event.key === "-") {
            event.preventDefault();
            zoomAt(1 / 1.4);
          } else if (event.key === "0") {
            event.preventDefault();
            fit();
          }
        }}>
        {/* Borderless: the surface fills its frame, with the region grid only
            faintly behind it so an empty region reads as empty. */}
        <div
          className="absolute left-0 top-0 origin-top-left"
          style={{
            width: wide * cell,
            height: high * cell,
            transform: `translate3d(${view.x}px, ${view.y}px, 0) scale(${view.scale})`,
          }}>
          {surfaceCells.length === 0 && layer.regions.map(region => {
            const chunks = regionChunks.get(`${region.x},${region.z}`) ?? 0;
            return <span key={`${region.x},${region.z}`} aria-hidden="true"
              className="absolute bg-accent"
              style={{
                left: (region.x * 32 - layer.bounds.minX) * cell,
                top: (region.z * 32 - layer.bounds.minZ) * cell,
                width: 32 * cell,
                height: 32 * cell,
                opacity: 0.15 + 0.7 * (chunks / 1024),
              }} />;
          })}
          {surfaceCells.map(item => (
            <span key={`${item.x},${item.z}`} aria-hidden="true"
              className="absolute"
              style={{
                left: (item.x - layer.bounds.minX) * cell,
                top: (item.z - layer.bounds.minZ) * cell,
                width: cell,
                height: cell,
                backgroundColor: item.color,
              }} />
          ))}
          {markers.map(marker => (
            <span key={marker.key} title={`${marker.name} ${formatCount(Math.round(marker.x))}, ${formatCount(Math.round(marker.z))}`}
              className={`absolute -translate-x-1/2 -translate-y-1/2 ${marker.kind === "manual" ? "rounded-full bg-accent ring-2 ring-background" : "rounded-sm bg-foreground ring-2 ring-background"}`}
              style={{
                left: (marker.x / 16 - layer.bounds.minX) * cell,
                top: (marker.z / 16 - layer.bounds.minZ) * cell,
                width: Math.max(6, cell * 0.6),
                height: Math.max(6, cell * 0.6),
              }} />
          ))}
        </div>
        {placing && <p className="pointer-events-none absolute left-3 top-3 rounded-lg bg-background/80 px-2 py-1 text-[11px]">
          Click the map to place the marker
        </p>}
      </div>

      <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
        <span className="font-mono">
          {cursor
            ? `Chunk ${formatCount(cursor.chunkX)}, ${formatCount(cursor.chunkZ)} · Block ${formatCount(cursor.blockX)}, ${formatCount(cursor.blockZ)}`
            : "Move over the map for coordinates"}
        </span>
        <span className="ml-auto flex flex-wrap items-center gap-1">
          {recordedHere.some(marker => marker.kind === "spawn") &&
            <button type="button" className={iconButton} aria-label="Centre on spawn" title="Spawn"
              onClick={() => { const spawn = recordedHere.find(marker => marker.kind === "spawn"); if (spawn) centreOn(spawn.x, spawn.z); }}>⌂</button>}
          {recordedHere.some(marker => marker.kind === "player") &&
            <button type="button" className={iconButton} aria-label="Centre on player" title="Player"
              onClick={() => { const player = recordedHere.find(marker => marker.kind === "player"); if (player) centreOn(player.x, player.z); }}>☺</button>}
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <input value={name} onChange={event => setName(event.target.value)} maxLength={48}
          placeholder="Marker name" aria-label="Marker name"
          className="min-h-9 min-w-0 flex-1 rounded-xl bg-elevated px-3 text-xs" />
        <button type="button" aria-pressed={placing} disabled={busy}
          onClick={() => setPlacing(value => !value)}
          className={`${button} ${placing ? "text-accent" : ""}`}>
          {placing ? "Placing…" : "Add marker"}
        </button>
      </div>

      {placed.length > 0 && <ul aria-label="Your markers" className="flex flex-wrap gap-1">
        {placed.map(marker => (
          <li key={marker.id} className="flex items-center gap-1 rounded-full bg-elevated pl-3 text-xs">
            <span className="max-w-40 truncate">{marker.name}</span>
            <span className="text-muted">
              {formatCount(Math.round(marker.x))}, {formatCount(Math.round(marker.z))}
            </span>
            <button type="button" disabled={busy} aria-label={`Remove ${marker.name}`}
              className="grid size-8 place-items-center rounded-full text-muted hover:text-fg disabled:opacity-40"
              onClick={() => onRemove(marker.id)}>×</button>
          </li>
        ))}
      </ul>}

      <p className="text-xs text-muted">
        {layer.surface
          ? `${formatCount(layer.surface.sampled)} of ${counted(layer.surface.available, "chunk", "chunks")} coloured in ${counted(layer.surface.regions, "region", "regions")}. Colours are Twilight's own palette, read from this world's blocks.`
          : `${counted(layer.chunks, "chunk", "chunks")} in ${counted(layer.regions.length, "region", "regions")}. No block colours could be read for this dimension.`}
      </p>
    </section>
  );
}

export function WorldMuseum({ entry, onBack }: { entry: MuseumEntry; onBack: () => void }) {
  const back = useRef<HTMLButtonElement>(null);
  const [facts, setFacts] = useState<MuseumWorldFacts | null>(null);
  const [factsLoading, setFactsLoading] = useState(true);
  const [factsError, setFactsError] = useState("");
  const [manual, setManual] = useState<MuseumManualMarker[]>([]);
  const [markerError, setMarkerError] = useState("");
  const [markerBusy, setMarkerBusy] = useState(false);

  useEffect(() => { back.current?.focus(); }, []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onBack();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onBack]);

  const entryKey = entry.kind === "world"
    ? `world:${entry.profile.id}:${entry.world.name}`
    : `backup:${entry.save.id}`;
  useEffect(() => {
    let active = true;
    setFacts(null);
    setFactsError("");
    setFactsLoading(true);
    const request = entry.kind === "world"
      ? LauncherBridge.worldMuseumWorld(entry.profile.id, entry.world.name)
      : LauncherBridge.worldMuseumBackup(entry.save.id);
    request
      .then(next => { if (active) setFacts(next); })
      .catch(cause => { if (active) setFactsError(String(cause)); })
      .finally(() => { if (active) setFactsLoading(false); });
    return () => { active = false; };
    // The key identifies the entry; the record itself is a fresh object each render.
  }, [entryKey]);

  // The stored markers come with the facts; later changes come back from the store.
  useEffect(() => { setManual(facts?.manual_markers ?? []); }, [facts]);

  // A marker request outlives the entry it was made for, so its result is only
  // applied while that same entry is still the one on screen.
  const shown = useRef(entryKey);
  useEffect(() => { shown.current = entryKey; }, [entryKey]);

  const addMarker = useCallback((name: string, dimension: string, x: number, z: number) => {
    if (!facts) return;
    const request = entryKey;
    setMarkerBusy(true);
    setMarkerError("");
    LauncherBridge.worldMuseumMarkerAdd(facts.markers_key, name, dimension, x, z)
      .then(next => { if (shown.current === request) setManual(next); })
      .catch(error => { if (shown.current === request) setMarkerError(String(error)); })
      .finally(() => { if (shown.current === request) setMarkerBusy(false); });
  }, [facts, entryKey]);

  const removeMarker = useCallback((id: string) => {
    if (!facts) return;
    const request = entryKey;
    setMarkerBusy(true);
    setMarkerError("");
    LauncherBridge.worldMuseumMarkerRemove(facts.markers_key, id)
      .then(next => { if (shown.current === request) setManual(next); })
      .catch(error => { if (shown.current === request) setMarkerError(String(error)); })
      .finally(() => { if (shown.current === request) setMarkerBusy(false); });
  }, [facts, entryKey]);

  const title = entry.kind === "world" ? entry.world.name : entry.save.world;
  const source = entry.kind === "world"
    ? `Instance world · ${entry.profile.name}`
    : `Backup · ${entry.save.profile}`;
  // A backup's ZIP metadata records the profile it came from but not the edition
  // that produced it, so a backup says what it is instead of claiming an edition.
  const factsList = entry.kind === "world"
    ? [
      { label: "Edition", value: `Minecraft Java ${entry.profile.mc_version}` },
      { label: "Last modified", value: formatRecordedDate(entry.world.modified_at) },
    ]
    : [
      { label: "Kind", value: "World backup" },
      { label: "Backed up", value: formatRecordedDate(entry.save.created_at) },
    ];
  if (facts) {
    // A world's edition already names the version; a backup's does not.
    if (facts.version_name && facts.version_name !== (entry.kind === "world" ? entry.profile.mc_version : "")) {
      factsList.push({ label: "Minecraft version", value: facts.version_name });
    }
    // Statistics and advancements live in their own files, so they are named
    // alongside the level data rather than hidden behind it.
    const sources = [
      ...new Set(
        [facts.read_from, facts.stats?.read_from, facts.advancements?.read_from]
          .filter((value): value is string => Boolean(value)),
      ),
    ];
    factsList.push({
      label: "Read from",
      value: facts.recovered
        ? [`${sources[0]} (older copy)`, ...sources.slice(1)].join(", ")
        : sources.join(", "),
    });
    if (facts.level_name && facts.level_name !== title) factsList.push({ label: "Level name", value: facts.level_name });
    if (facts.game_mode) {
      factsList.push({ label: "Game mode", value: facts.hardcore ? `${facts.game_mode} · Hardcore` : facts.game_mode });
    } else if (facts.hardcore) {
      // The game type may be missing or unknown; the recorded Hardcore flag is not.
      factsList.push({ label: "Hardcore", value: "On" });
    }
    if (facts.spawn) factsList.push({ label: "Spawn point", value: `${facts.spawn.x}, ${facts.spawn.y}, ${facts.spawn.z}` });
  }

  const stats = facts?.stats ?? null;
  const activity = stats ? [
    ...(stats.play_ticks !== null ? [{ label: "Play time", value: formatPlayTime(stats.play_ticks) }] : []),
    ...(stats.deaths !== null ? [{ label: "Deaths", value: formatCount(stats.deaths) }] : []),
    ...(stats.jumps !== null ? [{ label: "Jumps", value: formatCount(stats.jumps) }] : []),
  ] : [];
  const travel = stats && stats.walk_centimetres !== null
    ? [{ label: "Distance walked", value: formatDistance(stats.walk_centimetres) }]
    : [];
  const mining = stats && stats.blocks_mined !== null
    ? [{ label: "Blocks mined", value: formatCount(stats.blocks_mined) }]
    : [];
  const combat = stats && stats.mobs_killed !== null
    ? [{ label: "Mobs killed", value: formatCount(stats.mobs_killed) }]
    : [];

  const icon = (entry.kind === "world" ? entry.world.icon : null) ?? facts?.icon ?? null;

  return <section aria-label="World Museum" className="max-w-5xl space-y-4">
    <header className="flex flex-wrap items-center gap-3">
      <button ref={back} type="button" className={button} onClick={onBack}>
        <span aria-hidden="true">←</span>Back
      </button>
      <p className="ml-auto rounded-full bg-elevated px-3 py-1 text-xs text-muted">Read-only</p>
    </header>
    <div className="flex items-center gap-4">
      {icon
        ? <img className="size-16 shrink-0 rounded-xl object-cover" src={icon} alt="" />
        : <span className="grid size-16 shrink-0 place-items-center rounded-xl bg-elevated text-muted"><RepoIcon name="world" className="size-8" /></span>}
      <div className="min-w-0">
        <h1 className="launcher-heading break-words text-2xl">{title}</h1>
        <p className="mt-1 break-words text-sm text-muted">{source}</p>
      </div>
    </div>

    {/* The map is the right half of the museum, not a thumbnail under a list. */}
    <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.1fr)]">
      <div className="space-y-4">
        <dl className="grid gap-3 rounded-2xl bg-surface p-5 sm:grid-cols-2">
          {factsList.map(fact => <Fact key={fact.label} label={fact.label} value={fact.value} />)}
        </dl>
        <StatGroup title="Activity" rows={activity} />
        <StatGroup title="Travel" rows={travel} />
        {stats && (mining.length > 0 || stats.mined_top.length > 0) &&
          <section className="rounded-2xl bg-surface pb-1">
            <h2 className="px-5 pt-4 text-xs text-muted">Mining</h2>
            <dl className="mt-2">
              {mining.map(row => (
                <div key={row.label} className="flex items-baseline justify-between gap-3 border-b border-border/40 px-5 py-3 text-sm">
                  <dt>{row.label}</dt><dd className="shrink-0 text-muted">{row.value}</dd>
                </div>
              ))}
            </dl>
            <StatBreakdown title="Most mined blocks" entries={stats.mined_top} />
          </section>}
        {stats && (combat.length > 0 || stats.killed_top.length > 0) &&
          <section className="rounded-2xl bg-surface pb-1">
            <h2 className="px-5 pt-4 text-xs text-muted">Combat</h2>
            <dl className="mt-2">
              {combat.map(row => (
                <div key={row.label} className="flex items-baseline justify-between gap-3 border-b border-border/40 px-5 py-3 text-sm">
                  <dt>{row.label}</dt><dd className="shrink-0 text-muted">{row.value}</dd>
                </div>
              ))}
            </dl>
            <StatBreakdown title="Most killed mobs" entries={stats.killed_top} />
          </section>}
        {facts?.advancements && <AdvancementGrid facts={facts.advancements} />}
        {facts && !facts.chunks && facts.markers.length > 0 &&
          <p className="text-xs text-muted">
            Recorded points: {facts.markers.map(marker =>
              `${marker.name} ${formatCount(Math.round(marker.x))}, ${formatCount(Math.round(marker.z))}`,
            ).join(" · ")}
          </p>}
        {facts && !facts.chunks && facts.warnings.length === 0 &&
          <p className="text-xs text-muted">No chunks recorded.</p>}
        {factsLoading && <p className="text-xs text-muted">Reading the level data…</p>}
        {factsError && <p role="alert" className="break-words text-xs text-red-400">{factsError}</p>}
        {facts?.warnings.map(warning => <p key={warning} role="status" className="break-words text-xs text-amber-400">{warning}</p>)}
        {markerError && <p role="alert" className="break-words text-xs text-red-400">{markerError}</p>}
      </div>

      <div className="space-y-2 lg:sticky lg:top-4">
        {facts?.chunks
          ? <WorldMap map={facts.chunks} recorded={facts.markers} manual={manual} busy={markerBusy}
            onAdd={addMarker} onRemove={removeMarker} />
          : facts
            ? <p className="rounded-2xl bg-surface p-5 text-xs text-muted">No chunk map was recorded for this world.</p>
            : null}
        {!facts && factsLoading && <div className="h-[min(70vh,540px)] w-full animate-pulse rounded-2xl bg-surface" aria-hidden="true" />}
      </div>
    </div>
  </section>;
}
