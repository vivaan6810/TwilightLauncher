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
  icon: string | null;
  /** `level.dat` or `level.dat_old`. */
  read_from: string;
  /** True when the newer file was unreadable and the older copy was used. */
  recovered: boolean;
  warnings: string[];
}
