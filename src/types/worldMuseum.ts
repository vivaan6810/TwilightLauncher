/** Facts a world records about itself in `level.dat`. */
export interface MuseumSpawnPoint {
  x: number;
  y: number;
  z: number;
}

export interface MuseumWorldFacts {
  level_name: string | null;
  version_name: string | null;
  game_mode: string | null;
  hardcore: boolean | null;
  spawn: MuseumSpawnPoint | null;
  icon: string | null;
  /** `level.dat` or `level.dat_old`. */
  read_from: string;
  /** True when the newer file was unreadable and the older copy was used. */
  recovered: boolean;
  warnings: string[];
}
