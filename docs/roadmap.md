# Roadmap

Version ladder, newest first. Each version ships as one PR, merged and released before the next.

## Shipped

- **1.5.7 tiles and cache** — one capture for the grid and the window, surface colours from backup ZIPs, and a cache under the launcher's own root.
- **1.5.8 markers** — spawn, player position and recorded structures on the surface window, named only by the world itself. The structure points were removed in 1.6.3: the museum classifies nothing.
- **1.5.9 modern overworld layout** — surface colours for worlds whose overworld lives under `dimensions/minecraft/overworld`, and a quieter museum.
- **1.6.0 the museum line as one release** — the same content as 1.5.9, renumbered; there is no 1.5.10.
- **1.6.1 acceptance matrix** — every museum row asserted on ten fixture worlds, and the singular counts it exposed.
- **1.6.2 Linux toggles and the stop control** — the five toggles under Settings → LINUX now say what they can actually reach, and a running instance can be force-stopped from the launcher with a red circle-and-square control.

  What was wrong, and what it does now:

  1. **Native Wayland GLFW** was one JVM argument naming a bare `libglfw.so`, which resolves to the X11 build LWJGL ships. It now requires a Wayland session, LWJGL 3 (1.13+) and a Wayland-capable `libglfw` found on disk; each missing condition is named.
  2. **MangoHud** and **GameMode** were skipped silently when their binary was missing. Settings says whether `mangohud` and `gamemoderun` are on `PATH`, and a launch that cannot apply one says so in the log.
  3. **`MANGOHUD=1` was not a substitute.** It enables the Vulkan implicit layer only, and Minecraft is OpenGL, so the wrapper was already the only route; the roadmap's earlier note saying otherwise was wrong.
  4. **Discrete GPU and NVIDIA Prime Offload** could both be on with no word about which took effect. The loaded NVIDIA driver now decides, and the launcher says which variables it set.

## In review

- **1.6.3 the museum becomes a map** — the sampled window is drawn as an interactive map (dimension tabs, wheel zoom, drag pan, coordinates under the cursor), stats sit in Settings-shaped groups, advancements are an icon grid with hover names, and markers are the user's own. Structure markers are gone: nothing on the map is classified, only the spawn, the last player position and the points the user places.

  What was wrong, and what it does now:

  1. **A full region drew as a line.** The sampler stepped through a region's chunk index list, and an index is `z * 32 + x`, so it walked one column. It now takes a chunk near the centre of each cell of an 8 × 8 grid, in both directions.
  2. **Wide surfaces were refused.** The 160-chunk cap and its "Too wide to draw." sentence are gone; cells shrink to a pixel and the map zooms and pans instead.
  3. **The map was a thumbnail under the statistics.** It is now the right half of the museum, and it is the part you can operate.
  4. **Recorded structures were drawn.** They are not any more, and no rule guesses at a base, a village or a portal.

## Queued

- **1.7.0 CurseForge as a second content source** — search and install CurseForge Minecraft content next to Modrinth, once the API key is granted. Constraints that come with the key: it is never committed and never shipped in the repository, no API response is cached to disk, no proxy or relay, and every download uses the `downloadUrl` the file record returns — a file that is not open to third-party clients is refused rather than found somewhere else.

## Not scheduled

- **Delete the World Museum** — remove the whole feature rather than keep polishing it: the `world_museum` module (11 files, ~5,700 lines), its Tauri commands and bridge methods, the Saves and instance Worlds entry points, `docs/museum-acceptance.md`, the smoke test and the cache folder under app-data. Reason: two releases went into it and the surface map still reads as coloured squares, because a chunk is averaged to one RGB over 256 columns and only a fraction of a chunk is sampled. A map worth keeping needs per-block pixels, and the renderer for that is now settled: [`conic-worldmap`](https://github.com/conic-apps/conic-worldmap), a pure-Rust MIT library (3,300 lines, deps on serde, flate2, lz4_flex only) that reads a save read-only and returns 1 block = 1 pixel RGBA with biome tints, water blending and slope/altitude shading. So the museum is deleted rather than repaired, and the map comes back as a thin wrapper over that crate. The bucket list keeps the deletion out of the 1.6.x line, which is now for bug fixes.
- **Full coloured world map** — every region rendered in the background to cached tiles, drawn on a canvas with pan and zoom. The cost is why it is not on the ladder: a per-chunk NBT parse runs 0.5–1.5 ms, so 100–300 regions take 1–5 minutes and 1,000 regions take 8–25 minutes, which means it can only ever be an incremental, resumable job. Until then the sampled window stays as the instant preview, and the grid already covers the whole world from region headers. The renderer is `conic-worldmap` (pinned as a git dependency, since 0.3.0 is the whole of what exists); the launcher owes only the bounded-render call, the job/progress plumbing and a canvas with pan and zoom.
