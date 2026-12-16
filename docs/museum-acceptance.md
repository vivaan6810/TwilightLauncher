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

| Row | F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 |
|---|---|---|---|---|---|---|---|---|---|---|
| `Edition` + `Last modified` (entry) | world | world | world | world | world | world | world | world | — | world |
| `Kind` + `Backed up` (entry) | — | — | — | — | — | — | — | — | backup | — |
| `Minecraft version` | 1.21.4 | — | — | — | — | — | — | — | 1.21.4 | — |
| `Read from` | `level.dat, stats/069a.json, advancements/069a.json` | same | `level.dat` | `level.dat` | `level.dat_old (older copy)` | `level.dat` | `level.dat` | `level.dat` | same as F1 | `level.dat` |
| `Level name` | Harbour Bay | Harbour Bay | — | — | Older Harbour | — | — | — | Harbour Bay | — |
| `Game mode` | Survival · Hardcore | same | Spectator | — | — | — | — | — | same as F1 | — |
| `Hardcore` | — | — | — | — | — | — | — | — | — | On |
| `Spawn point` | 12, 70, -34 | same | — | 12, 70, -34 | — | — | — | — | same as F1 | — |
| `Advancements` | 2 of 3 recorded | same | — | — | — | — | — | — | same as F1 | — |
| `Play time` | 1h | same | — | — | — | — | — | — | same as F1 | — |
| `Deaths` | 4 | same | — | — | — | — | — | — | same as F1 | — |
| `Distance walked` | 15 m | same | — | — | — | — | — | — | same as F1 | — |
| `Blocks mined` | 100 | same | — | — | — | — | — | — | same as F1 | — |
| `Mobs killed` | 7 | same | — | — | — | — | — | — | same as F1 | — |
| `Jumps` | 42 | same | — | — | — | — | — | — | same as F1 | — |
| `Most mined` | stone 64, dirt 36 | same | — | — | — | — | — | — | same as F1 | — |
| `Most killed` | zombie 7 | same | — | — | — | — | — | — | same as F1 | — |
| `Chunk map` | drawn | drawn | drawn | drawn | — | — | — | drawn | drawn | — |
| `Surface colours` | drawn | drawn | drawn | — | — | — | — | drawn | drawn | — |
| caption | 3 of 3 chunks coloured. | same | 3 of 3 chunks coloured. | — | — | — | — | 2 of 2 chunks coloured. | same as F1 | — |
| `Markers` | Spawn 12, -34 · minecraft:village 8, 8 | same | minecraft:village 8, 8 | — | — | — | — | — | same as F1 | — |
| `No surface colours could be read.` | — | — | — | yes | — | — | — | — | — | — |
| `Recorded points` | — | — | — | Spawn 12, -34 | — | — | — | — | — | — |
| `Too wide to draw.` | — | — | — | — | — | — | — | yes | — | — |
| dimension grids | Overworld | Overworld | Overworld, Nether, hollow | Nether | — | — | — | Overworld | Overworld | — |
| totals | 3 chunks · 1 region | same | 5 chunks · 3 regions · 3 dimensions | 1 chunk · 1 region | — | — | — | 2 chunks · 2 regions | same as F1 | — |
| `No chunks recorded.` | — | — | — | — | — | yes | — | — | — | yes |
| warnings | — | — | — | — | one, `level.dat could not be read …` | — | one per ambiguous file | — | — | — |

## Rules the matrix holds

- **A backup and the world it came from draw the same museum.** F9 asserts the
  rows, the body and the icon are equal to F1's, because a ZIP stores the same
  files. This is the reason the backup path may never grow its own formatting.
- **Nothing is guessed.** F7 shows no player's totals, because picking one would
  be a choice the save did not make; the two warnings are the whole answer.
- **Absence is one short line.** No chunks, no surface, and a window too wide to
  draw each have a single sentence, and none of them is an error.
- **A warning replaces `No chunks recorded.`** It never sits beside it: when a
  world has no chunks *because* something could not be read, the reason is the
  more useful sentence (F5, F7).
- **The edition is said once.** F2 has no `Minecraft version` row, because the
  entry already says `Minecraft Java 1.21.4`. A backup has no edition of its own,
  so there the row is the only place it appears.
- **The window is sized by its cells, not its regions.** F8's two regions reach
  chunk 671, but only chunk 0 and chunk 640 were coloured, so the window the
  component draws spans 641 chunks and the totals still say `2 chunks · 2 regions`.
- **Counts are singular when they are one.** `1 chunk · 1 region`, not `1 chunks ·
  1 regions`, in the totals and in the surface caption.

## Adding or changing a row

1. Change the component in `src/components/world-museum/WorldMuseum.tsx`.
2. Change the mirror in `crates/twilight-core/src/world_museum/acceptance.rs`
   (`rows` for the fact grid, `body` for everything below it).
3. Change the expectation of every fixture the row affects, and this table with
   it.
4. `cargo test -p twilight-core` is the check; `tests/museum_smoke.py` covers the
   two entry rows in the built frontend.
