# Museum acceptance matrix

Every row the World Museum draws, on every fixture it has to draw it for. The
matrix is the contract: a row that gains a value, loses one, or gains a wrong one
changes one cell here and one expectation in
`crates/twilight-core/src/world_museum/acceptance.rs`.

Two of the rows come from the list the museum was opened from rather than from
the world (`Edition` + `Last modified` for an instance world, `Kind` + `Backed up`
for a backup). Those are asserted in `tests/museum_smoke.py`, because they are the
only rows the browser preview can produce without an NBT reader.

## Fixtures

| # | Fixture | What it is |
|---|---|---|
| F1 | `legacy_world` | `region/` overworld, `level.dat` with name, version, game type, hardcore, spawn and icon, one stats file with both breakdowns, one advancements file |
| F2 | F1, matching edition | The same world opened from an instance that already says `1.21.4` |
| F3 | modern layout | Overworld under `dimensions/minecraft/overworld`, nether under `dimensions/minecraft/the_nether`, a custom `dimensions/twilight/hollow` |
| F4 | nether only | One region in `DIM-1/region`, a spawn, no overworld at all |
| F5 | recovered | `level.dat` is not gzip; `level.dat_old` is the readable copy |
| F6 | bare | `level.dat` with no fields inside, and nothing beside it |
| F7 | two players | Two `stats/<player>.json` and two `advancements/<player>.json` |
| F8 | wide window | Regions `r.0.0` and `r.20.20`, so the sampled window spans 641 chunks (chunk 0 to chunk 640) |
| F9 | backup | A ZIP snapshot of F1, opened as a backup |
| F10 | hardcore only | `hardcore: 1` and no game type at all |

## The matrix

`—` means the row is not drawn at all. `world` and `backup` mark the entry rows
the list the museum was opened from supplies. Everything else is what the row says
after the label.

The museum draws four panels, and the mirror follows them: the facts panel
(`rows`), the statistics groups (`groups`), the advancement grid
(`advancements`), and the map (`body`).

| Panel | Row | F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| facts | `Edition` + `Last modified` (entry) | world | world | world | world | world | world | world | world | — | world |
| facts | `Kind` + `Backed up` (entry) | — | — | — | — | — | — | — | — | backup | — |
| facts | `Minecraft version` | 1.21.4 | — | — | — | — | — | — | — | 1.21.4 | — |
| facts | `Read from` | `level.dat, stats/069a.json, advancements/069a.json` | same | `level.dat` | `level.dat` | `level.dat_old (older copy)` | `level.dat` | `level.dat` | `level.dat` | same as F1 | `level.dat` |
| facts | `Level name` | Harbour Bay | Harbour Bay | — | — | Older Harbour | — | — | — | Harbour Bay | — |
| facts | `Game mode` | Survival · Hardcore | same | Spectator | — | — | — | — | — | same as F1 | — |
| facts | `Hardcore` | — | — | — | — | — | — | — | — | — | On |
| facts | `Spawn point` | 12, 70, -34 | same | — | 12, 70, -34 | — | — | — | — | same as F1 | — |
| statistics | `Activity` | Play time 1h, Deaths 4, Jumps 42 | same | — | — | — | — | — | — | same as F1 | — |
| statistics | `Travel` | Distance walked 15 m | same | — | — | — | — | — | — | same as F1 | — |
| statistics | `Mining` | Blocks mined 100, then `Most mined blocks`: stone 64, dirt 36 | same | — | — | — | — | — | — | same as F1 | — |
| statistics | `Combat` | Mobs killed 7, then `Most killed mobs`: zombie 7 | same | — | — | — | — | — | — | same as F1 | — |
| advancements | heading + counts | 2 of 3 recorded | same | — | — | — | — | — | — | same as F1 | — |
| advancements | tiles | Story · Root, Story · Mine Stone | same | — | — | — | — | — | — | same as F1 | — |
| advancements | source | `advancements/069a.json` | same | — | — | — | — | — | — | same as F1 | — |
| map | tabs | Overworld | same | Overworld, Nether, hollow | Nether | — | — | — | Overworld | same as F1 | — |
| map | drawn line | 3 of 3 chunks coloured in 1 region. | same | 3 of 3 chunks coloured in 1 region. | 1 chunk in 1 region. No block colours could be read for this dimension. | — | — | — | 2 of 2 chunks coloured in 2 regions. | same as F1 | — |
| map | recorded points | Spawn 12, -34 | same | — | — | — | — | — | — | same as F1 | — |
| map | `Your markers` | — (until one is placed) | same | — | — | — | — | — | — | same as F1 | — |
| map | `No chunk map was recorded for this world.` | — | — | — | — | yes | yes | yes | — | — | yes |
| left | `No chunks recorded.` | — | — | — | — | — | yes | — | — | — | yes |
| both | warnings | — | — | — | — | one, `level.dat could not be read …` | — | one per ambiguous file | — | — | — |

## Rules the matrix holds

- **A backup and the world it came from draw the same museum.** F9 asserts the
  rows, the groups, the grid, the map and the icon are equal to F1's, because a
  ZIP stores the same files. This is the reason the backup path may never grow
  its own formatting.
- **Nothing is classified.** A chunk that records a structure changes nothing on
  the map: the only points drawn are the spawn and last player position from
  `level.dat`, plus the markers the user placed. F1 and F3 carry a recorded
  village and show none of it.
- **Colours belong to the folder that was sampled.** A world can hold regions in
  both `region/` and `dimensions/minecraft/overworld/region/`; the sampler colours
  one of them and `surface_source` says which, so the other tab reports no
  colours instead of borrowing them.
- **Every sample is spread over both axes.** A region is up to 32 × 32 chunks and
  the sample steps in `x` and in `z`, 64 samples per region. Taking every *n*th
  index of a region instead walks one column, which is how a full region used to
  draw as a single vertical strip.
- **A map larger than the viewport is drawn, not refused.** There is no width or
  height cap: the cells shrink to one pixel and the component zooms and pans. F8
  spans 641 chunks and is the fixture that proves it.
- **Nothing is guessed about players.** F7 shows no player's totals or tiles,
  because picking one would be a choice the save did not make; the two warnings
  are the whole answer. When only one of the two files is ambiguous, the museum
  shows the unambiguous one and names both files instead of implying they are the
  same player.
- **Markers belong to the user, not the world.** They are kept in the launcher's
  cache folder, are drawn only on the dimension they were placed on, and are the
  only control on the map besides zoom, pan and centre.
- **Absence is one short line.** No chunks and no map each have a single
  sentence, and neither is an error.
- **A warning replaces `No chunks recorded.`** It never sits beside it: when a
  world has no chunks *because* something could not be read, the reason is the
  more useful sentence (F5, F7).
- **The edition is said once.** F2 has no `Minecraft version` row, because the
  entry already says `Minecraft Java 1.21.4`. A backup has no edition of its own,
  so there the row is the only place it appears.
- **The map caption states `sampled` of `available`.** A partly sampled world
  never claims to be a whole one, and the caption says whose palette the colours
  are.
- **Counts are singular when they are one.** `1 chunk in 1 region`, not `1 chunks
  in 1 regions`, in the caption and in the grid.

## Adding or changing a row

1. Change the component in `src/components/world-museum/WorldMuseum.tsx`.
2. Change the mirror in `crates/twilight-core/src/world_museum/acceptance.rs`
   (`rows` for the facts panel, `groups` for the statistics, `advancements` for
   the grid, `body` for the map and warnings).
3. Change the expectation of every fixture the row affects, and this table with
   it.
4. `cargo test -p twilight-core` is the check; `tests/museum_smoke.py` covers the
   two entry rows in the built frontend.
