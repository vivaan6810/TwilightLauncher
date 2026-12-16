/** Facts a world records about itself in `level.dat`. */
export interface MuseumSpawnPoint {
  x: number;
  y: number;
  z: number;
}

/** One entry of a breakdown, identified exactly as the file records it. */
export interface MuseumStatEntry {
  id: string;
  count: number;
}

/** Progress from `advancements/<player>.json`. */
export interface MuseumAdvancements {
  /** Advancements the file records as done. */
  completed: number;
  /** Every advancement the file has progress for, done or not. */
  recorded: number;
  /** The completed advancement ids, in the order the file lists them. */
  completed_ids: string[];
  read_from: string;
}

/** A point the user placed on a map. Stored by Twilight, not in the world. */
export interface MuseumManualMarker {
  id: string;
  name: string;
  /** The dimension source the point belongs to: `region`, `DIM-1`, `DIM1`, … */
  dimension: string;
  x: number;
  z: number;
}

/** One drawn square of the chunk map: a region and its written chunks. */
export interface MuseumRegionCell {
  /** Region coordinates, not chunk coordinates. */
  x: number;
  z: number;
  chunks: number;
}

/** Where one dimension of a world has generated chunks. */
export interface MuseumDimensionMap {
  /** The folder the regions came from: `region`, `DIM-1/region`, … */
  source: string;
  regions: MuseumRegionCell[];
  chunks: number;
  min_chunk_x: number;
  max_chunk_x: number;
  min_chunk_z: number;
  max_chunk_z: number;
}

/** A point the world itself records: the spawn, the player, or a structure. */
export interface MuseumSurfaceMarker {
  /** `spawn`, `player` or `structure`. */
  kind: string;
  /** The world's own name for it, never one Twilight invented. */
  name: string;
  /** Block coordinates. */
  x: number;
  z: number;
}

/** One sampled chunk and the colour of its surface. */
export interface MuseumSurfaceCell {
  x: number;
  z: number;
  /** `#rrggbb` from the topmost block of every column. */
  color: string;
}

/** A bounded window of chunks coloured from the world's own blocks. */
export interface MuseumSurfaceWindow {
  cells: MuseumSurfaceCell[];
  sampled: number;
  available: number;
  regions: number;
  min_chunk_x: number;
  max_chunk_x: number;
  min_chunk_z: number;
  max_chunk_z: number;
}

/** Every dimension a world has generated chunks in. */
export interface MuseumChunkMap {
  dimensions: MuseumDimensionMap[];
  chunks: number;
  regions: number;
  /** Absent when no chunk blocks could be read. */
  surface: MuseumSurfaceWindow | null;
  /**
   * The dimension folder `surface` was sampled from. A world can hold regions in
   * both the legacy and the modern overworld folder, and only one is coloured.
   */
  surface_source: string | null;
}

/** Totals from `stats/<player>.json`; every total is null when not recorded. */
export interface MuseumWorldStats {
  /** Ticks played, 20 to the second. */
  play_ticks: number | null;
  deaths: number | null;
  walk_centimetres: number | null;
  blocks_mined: number | null;
  mobs_killed: number | null;
  jumps: number | null;
  /** The busiest recorded blocks, longest first. */
  mined_top: MuseumStatEntry[];
  /** The most killed recorded mobs, longest first. */
  killed_top: MuseumStatEntry[];
  /** `stats/<player>.json` these totals came from. */
  read_from: string;
}

export interface MuseumWorldFacts {
  level_name: string | null;
  version_name: string | null;
  game_mode: string | null;
  hardcore: boolean | null;
  spawn: MuseumSpawnPoint | null;
  /** Absent when the world records no single player's statistics. */
  stats: MuseumWorldStats | null;
  /** Absent when the world records no single player's advancements. */
  advancements: MuseumAdvancements | null;
  /** Absent when the world has no region files to read. */
  chunks: MuseumChunkMap | null;
  icon: string | null;
  /** `level.dat` or `level.dat_old`. */
  read_from: string;
  /** True when the newer file was unreadable and the older copy was used. */
  recovered: boolean;
  warnings: string[];  /** Points the world records: spawn and player, even without a chunk map. */
  markers: MuseumSurfaceMarker[];
  /** Markers the user placed, from Twilight's own app-data. */
  manual_markers: MuseumManualMarker[];
  /** The key `manual_markers` are stored under, for adding and removing them. */
  markers_key: string;
}
