import { useEffect, useRef, useState } from "react";
import type { Profile } from "../../types/launcher";
import type { ProfileWorld, WorldSave } from "../../lib/bridge";
import { LauncherBridge } from "../../lib/bridge";
import type {
  MuseumChunkMap,
  MuseumDimensionMap,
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

const button = "inline-flex min-h-11 items-center gap-2 rounded-xl bg-elevated px-3 py-2 text-xs sm:min-h-9";

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className="break-words text-sm">{value}</dd>
    </div>
  );
}

const MAP_CELL = 9;
/** Beyond this many regions on one edge the grid stops being a map. */
const MAP_LIMIT = 64;
/** How many dimensions get a drawn grid before only their totals are listed. */
const MAP_DIMENSIONS = 4;

/** The folder name in the world as the dimension players know it. */
export function formatDimension(source: string): string {
  if (source === "region") return "Overworld";
  if (source === "DIM-1/region") return "Nether";
  if (source === "DIM1/region") return "The End";
  return source;
}

function DimensionGrid({ dimension }: { dimension: MuseumDimensionMap }) {
  const xs = dimension.regions.map(cell => cell.x);
  const zs = dimension.regions.map(cell => cell.z);
  const minX = Math.min(...xs);
  const maxX = Math.max(...xs);
  const minZ = Math.min(...zs);
  const maxZ = Math.max(...zs);
  const wide = maxX - minX + 1;
  const high = maxZ - minZ + 1;
  const drawn = wide <= MAP_LIMIT && high <= MAP_LIMIT;
  const chunksAt = new Map(dimension.regions.map(cell => [`${cell.x},${cell.z}`, cell.chunks]));
  return (
    <section className="min-w-0 space-y-1">
      <h3 className="text-xs text-muted">{formatDimension(dimension.source)}</h3>
      {drawn
        ? <div className="overflow-x-auto">
          <div
            role="img"
            aria-label={`${formatDimension(dimension.source)} chunk map: ${formatCount(dimension.regions.length)} regions, ${formatCount(dimension.chunks)} generated chunks`}
            className="grid gap-px"
            style={{ gridTemplateColumns: `repeat(${wide}, ${MAP_CELL}px)` }}>
            {Array.from({ length: wide * high }, (_, index) => {
              const x = minX + (index % wide);
              const z = minZ + Math.floor(index / wide);
              const chunks = chunksAt.get(`${x},${z}`) ?? 0;
              return <span key={index}
                className={chunks > 0 ? "rounded-[1px] bg-accent" : "rounded-[1px] bg-elevated"}
                style={chunks > 0 ? { height: MAP_CELL, opacity: 0.2 + 0.8 * (chunks / 1024) } : { height: MAP_CELL }} />;
            })}
          </div>
        </div>
        : <p className="text-xs text-muted">Covers {formatCount(wide)} × {formatCount(high)} regions, too wide to draw here.</p>}
      <p className="text-xs text-muted">
        {formatCount(dimension.chunks)} chunks in {formatCount(dimension.regions.length)} regions.
      </p>
    </section>
  );
}

/** Chunks per edge beyond which the coloured window is not drawn. */
const SURFACE_LIMIT = 160;

/** Markers beyond this many are counted rather than listed. */
const MARKER_LIMIT = 8;

function SurfaceWindowView(
  { window, markers }: { window: MuseumSurfaceWindow; markers: MuseumSurfaceMarker[] },
) {
  const wide = window.max_chunk_x - window.min_chunk_x + 1;
  const high = window.max_chunk_z - window.min_chunk_z + 1;
  const drawn = wide <= SURFACE_LIMIT && high <= SURFACE_LIMIT;
  const cell = Math.max(2, Math.min(6, Math.floor(384 / Math.max(wide, high, 1))));
  const colours = new Map(window.cells.map(item => [`${item.x},${item.z}`, item.color]));
  // A marker sits in the chunk that holds it, and is only drawn when that chunk
  // is inside the window: a point outside it belongs in the list, not on the map.
  const inside = markers.map(marker => ({
    marker,
    column: Math.floor(marker.x / 16) - window.min_chunk_x + 1,
    row: Math.floor(marker.z / 16) - window.min_chunk_z + 1,
  })).filter(spot => spot.column >= 1 && spot.column <= wide && spot.row >= 1 && spot.row <= high);
  return (
    <section className="min-w-0 space-y-1">
      <h3 className="text-xs text-muted">Surface colours</h3>
      {drawn
        ? <div className="overflow-x-auto">
          {/* Markers sit in an overlay, not in the grid: a grid item placed by
              row and column would reserve that cell and shift every square. */}
          <div className="relative inline-block">
            <div
              role="img"
              aria-label={`Surface map of ${formatCount(window.sampled)} chunks`}
              className="grid gap-px"
              style={{ gridTemplateColumns: `repeat(${wide}, ${cell}px)` }}>
              {Array.from({ length: wide * high }, (_, index) => {
                const x = window.min_chunk_x + (index % wide);
                const z = window.min_chunk_z + Math.floor(index / wide);
                const colour = colours.get(`${x},${z}`);
                return <span key={index} className="rounded-[1px] bg-elevated"
                  style={{ height: cell, backgroundColor: colour }} />;
              })}
            </div>
            {inside.map(spot => <span
              key={`${spot.marker.kind}:${spot.marker.name}:${spot.marker.x}:${spot.marker.z}`}
              aria-hidden="true"
              title={`${spot.marker.name} ${Math.round(spot.marker.x)}, ${Math.round(spot.marker.z)}`}
              className="pointer-events-none absolute rounded-[1px] bg-background ring-1 ring-foreground"
              style={{
                left: (spot.column - 1) * (cell + 1),
                top: (spot.row - 1) * (cell + 1),
                height: cell,
                width: cell,
              }} />)}
          </div>
        </div>
        : <p className="text-xs text-muted">Covers {formatCount(wide)} × {formatCount(high)} chunks, too wide to draw here.</p>}
      <p className="text-xs text-muted">
        Coloured from the top block of {formatCount(window.sampled)} of {formatCount(window.available)} chunks
        in the {formatCount(window.regions)} regions nearest the world's origin. The palette is Twilight's;
        the blocks are the world's own.
      </p>
      {markers.length > 0 && <p className="text-xs text-muted">
        Markers: {markers.slice(0, MARKER_LIMIT).map(marker =>
          `${marker.name} ${formatCount(Math.round(marker.x))}, ${formatCount(Math.round(marker.z))}`,
        ).join(" · ")}
        {markers.length > MARKER_LIMIT
          ? ` · and ${formatCount(markers.length - MARKER_LIMIT)} more`
          : ""}
      </p>}
    </section>
  );
}

function ChunkMapView({ map, markers }: { map: MuseumChunkMap; markers: MuseumSurfaceMarker[] }) {
  return (
    <section className="min-w-0 space-y-3">
      <h2 className="text-xs text-muted">Chunk map</h2>
      {map.surface
        ? <SurfaceWindowView
          window={map.surface}
          markers={[...markers, ...map.surface.markers]} />
        : <p className="text-xs text-muted">
          No chunk near the world's origin could be coloured, so this map shows regions only.
        </p>}
      {!map.surface && markers.length > 0 && <p className="text-xs text-muted">
        Recorded points: {markers.map(marker =>
          `${marker.name} ${formatCount(Math.round(marker.x))}, ${formatCount(Math.round(marker.z))}`,
        ).join(" · ")}
      </p>}
      {map.dimensions.slice(0, MAP_DIMENSIONS).map(dimension =>
        <DimensionGrid key={dimension.source} dimension={dimension} />)}
      <p className="text-xs text-muted">
        {formatCount(map.chunks)} generated chunks in {formatCount(map.regions)} regions across
        {" "}{formatCount(map.dimensions.length)} {map.dimensions.length === 1 ? "dimension" : "dimensions"}.
        Each square is a region of 32 × 32 chunks, darker where more of them were written. The grid comes
        from the region headers; only the coloured window above it reads the blocks inside.
      </p>
    </section>
  );
}

function Breakdown({ title, entries }: { title: string; entries: MuseumStatEntry[] }) {
  return (
    <section className="min-w-0">
      <h2 className="text-xs text-muted">{title}</h2>
      <ul className="mt-1 space-y-1 text-sm">
        {entries.map(entry => (
          <li key={entry.id} className="flex justify-between gap-3">
            <span className="break-all">{formatStatId(entry.id)}</span>
            <span className="shrink-0 text-muted">{formatCount(entry.count)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function WorldMuseum({ entry, onBack }: { entry: MuseumEntry; onBack: () => void }) {
  const back = useRef<HTMLButtonElement>(null);
  const [facts, setFacts] = useState<MuseumWorldFacts | null>(null);
  const [factsLoading, setFactsLoading] = useState(true);
  const [factsError, setFactsError] = useState("");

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

  const title = entry.kind === "world" ? entry.world.name : entry.save.world;
  const source = entry.kind === "world"
    ? `Instance world · ${entry.profile.name}`
    : `Backup · ${entry.save.profile}`;
  const container = entry.kind === "world" ? "this world's folder" : "this backup";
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
    if (facts.version_name) factsList.push({ label: "Minecraft version", value: facts.version_name });
    if (facts.level_name && facts.level_name !== title) factsList.push({ label: "Level name", value: facts.level_name });
    if (facts.game_mode) {
      factsList.push({ label: "Game mode", value: facts.hardcore ? `${facts.game_mode} · Hardcore` : facts.game_mode });
    } else if (facts.hardcore) {
      // The game type may be missing or unknown; the recorded Hardcore flag is not.
      factsList.push({ label: "Hardcore", value: "On" });
    }
    if (facts.spawn) factsList.push({ label: "Spawn point", value: `${facts.spawn.x}, ${facts.spawn.y}, ${facts.spawn.z}` });
    if (facts.advancements) {
      factsList.push({
        label: "Advancements",
        value: `${formatCount(facts.advancements.completed)} of ${formatCount(facts.advancements.recorded)} recorded`,
      });
    }
    const stats = facts.stats;
    if (stats) {
      // Only what the file records: a missing total is left out, not shown as zero.
      if (stats.play_ticks !== null) factsList.push({ label: "Play time", value: formatPlayTime(stats.play_ticks) });
      if (stats.deaths !== null) factsList.push({ label: "Deaths", value: formatCount(stats.deaths) });
      if (stats.walk_centimetres !== null) factsList.push({ label: "Distance walked", value: formatDistance(stats.walk_centimetres) });
      if (stats.blocks_mined !== null) factsList.push({ label: "Blocks mined", value: formatCount(stats.blocks_mined) });
      if (stats.mobs_killed !== null) factsList.push({ label: "Mobs killed", value: formatCount(stats.mobs_killed) });
      if (stats.jumps !== null) factsList.push({ label: "Jumps", value: formatCount(stats.jumps) });
    }
  }
  const readFrom = facts
    ? facts.recovered
      ? `Read from the older ${facts.read_from} copy in ${container}.`
      : `Read from ${facts.read_from} in ${container}.`
    : "";
  const statsFrom = facts?.stats
    ? `Statistics read from ${facts.stats.read_from} in ${container}.`
    : "";
  const advancementsFrom = facts?.advancements
    ? `Advancements read from ${facts.advancements.read_from} in ${container}.`
    : "";
  const icon = (entry.kind === "world" ? entry.world.icon : null) ?? facts?.icon ?? null;

  return <section aria-label="World Museum" className="max-w-3xl space-y-4">
    <header className="flex flex-wrap items-center gap-3">
      <button ref={back} type="button" className={button} onClick={onBack}>
        <span aria-hidden="true">←</span>Back
      </button>
      <p className="ml-auto rounded-full bg-elevated px-3 py-1 text-xs text-muted">Read-only</p>
    </header>
    <div className="space-y-4 rounded-2xl border border-border bg-surface p-5">
      <div className="flex items-center gap-4">
        {icon
          ? <img className="size-16 shrink-0 rounded-xl object-cover" src={icon} alt="" />
          : <span className="grid size-16 shrink-0 place-items-center rounded-xl bg-elevated text-muted"><RepoIcon name="world" className="size-8" /></span>}
        <div className="min-w-0">
          <h1 className="launcher-heading break-words text-2xl">{title}</h1>
          <p className="mt-1 break-words text-sm text-muted">{source}</p>
        </div>
      </div>
      <dl className="grid gap-3 sm:grid-cols-2">
        {factsList.map(fact => <Fact key={fact.label} label={fact.label} value={fact.value} />)}
      </dl>
      {facts?.stats && (facts.stats.mined_top.length > 0 || facts.stats.killed_top.length > 0) &&
        <div className="grid gap-4 sm:grid-cols-2">
          {facts.stats.mined_top.length > 0 && <Breakdown title="Most mined" entries={facts.stats.mined_top} />}
          {facts.stats.killed_top.length > 0 && <Breakdown title="Most killed" entries={facts.stats.killed_top} />}
        </div>}
      {factsLoading && <p className="text-xs text-muted">Reading the level data…</p>}
      {factsError && <p role="alert" className="break-words text-xs text-red-400">{factsError}</p>}
      {readFrom && <p className="text-xs text-muted">{readFrom}</p>}
      {statsFrom && <p className="text-xs text-muted">{statsFrom}</p>}
      {advancementsFrom && <p className="text-xs text-muted">{advancementsFrom}</p>}
      {facts?.chunks && <ChunkMapView map={facts.chunks} markers={facts.markers} />}
      {facts && !facts.chunks && facts.markers.length > 0 && <p className="text-xs text-muted">
        Recorded points: {facts.markers.map(marker =>
          `${marker.name} ${formatCount(Math.round(marker.x))}, ${formatCount(Math.round(marker.z))}`,
        ).join(" · ")}
      </p>}
      {facts && !facts.chunks && facts.warnings.length === 0 &&
        <p className="text-xs text-muted">
          No chunks are recorded in {container}, so there is no chunk map.
        </p>}
      {facts?.warnings.map(warning => <p key={warning} role="status" className="break-words text-xs text-amber-400">{warning}</p>)}
      <p className="text-xs text-muted">
        Twilight reads this world without changing it. The save files stay exactly where Minecraft keeps them.
      </p>
    </div>
  </section>;
}
