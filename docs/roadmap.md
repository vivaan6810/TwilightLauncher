# Roadmap

Version ladder, newest first. Each version ships as one PR, merged and released before the next.

## Shipped

- **1.6.9 every bug the scan could find** — the whole codebase read again rather than the files this ladder already named, and the command palette fixed here instead of in a 1.7.0 of its own.

  1. **The palette** lost focus on close, scrolled the page behind it, let Tab escape onto controls hidden behind the overlay, stopped at the ends of its list, let an IME fire commands, announced nothing to a screen reader, and opened invisibly over a native dialog.
  2. **Archive extraction** wrote through a link that already existed inside the destination — the item review found on 1.6.8 and this release owed.
  3. **The boot screen** was `100vh`, the taller of the two viewport heights, so it scrolled by a few dozen pixels on a phone browser.

  Still open, and honestly not closable by a string check: `resolve_inside_profile` decides containment and *then* the caller acts, so a link swapped in between the two is a check-then-use race. Closing it needs `openat`-style plumbing (per-component handles, `O_NOFOLLOW`) rather than more path maths.

- **1.6.8 the path resolver** — containment decided on real paths, and lookups that stop creating the thing they look at.

  What was wrong, and what it does now:

  1. **A symlink beat the check.** `mods/link -> /etc` made `mods/link/passwd` pass a string comparison, so a caller read, wrote or deleted outside the profile. The deepest existing part of the path is now canonicalized and must sit inside the canonical profile, and `..` is still refused lexically first.
  2. **A broken link is refused, not skipped.** `symlink_metadata` decides what exists, because a write through a broken link creates its target wherever the link points.
  3. **A lookup created eight folders.** `ensure_profile_layout` ran on every resolution, so listing a directory built the tree being listed. Resolution creates nothing now, and `real_profile_dir` is the read-only counterpart.

- **1.6.7 launch lock hygiene** — the playtime session stops dying with the panic that poisoned it.

  What was wrong, and what it does now:

  1. **Three `lock().unwrap()` calls and one silent `let Ok(..) else`** in `launch.rs` meant a poisoned mutex took the session with it: no checkpoints, no final write, no named world, and no exit status returning to the launcher.
  2. **`lock_activity` recovers the guard** and carries on, saying once that a session lost the log lines that panicked. Recovering loses nothing that the panic did not already take.

- **1.6.6 silent failures** — two reads that failed and were answered with "empty" as if nothing had ever been there.

  What was wrong, and what it does now:

  1. **`state.json`.** An unreadable file was backed up, replaced with defaults, and never mentioned: no profiles, no accounts, default settings, no explanation. The backup's name now reaches the window as a persistent notification with its full path, taken once per launch through `take_state_recovery`.
  2. **`InstanceLibrary`.** `catch { return {}; }` on the layout and the undo history meant the next write stored emptiness over the user's data. The unreadable text is copied to `<key>.unreadable.<timestamp>` first, and the view says what happened.
  3. **Cover.** A Rust test names the backup and proves the second load is quiet; the library smoke test corrupts the layout, reloads, and asserts both the message and the kept copy.

- **1.6.5 dead code** — six things nothing called, deleted, and one smoke test taught to notice a button it was blind to.

  What went, and why it was nobody's:

  1. **`prepare_and_spawn_minecraft`** (`launch.rs`) forwarded to `launch_destination` and had no callers, while its doc comment described the launch path people actually read.
  2. **`import_external_file_into_profile`** and **`copy_profile_entry`** (`files.rs`) were unreachable: the frontend uploads bytes, and moving an entry is `rename_or_move_profile_entry`.
  3. **`import_png_path_to_wardrobe`** (`auth.rs`) took a filesystem path the webview cannot supply, so every caller used the byte form.
  4. **`java_access_token`** (`horizon.rs`) was deprecated, returned only the token and threw away `reuse_until`, and nothing called it.
  5. **`IslandActivity`** and **`ISLAND_SPRING`** (`types/launcher.ts`) described a shape and a motion that no component reads.
  6. **`library_smoke.py`** asserted a heading, which survives a button wrapped inside it; both world-name assertions now also require zero buttons of that name.

- **1.6.4 the museum is gone** — the feature is deleted rather than repaired, and with it the four Tauri commands, the five bridge methods, the 5,700-line `world_museum` module, the 811-line view, 140 lines of types, the smoke test, the acceptance matrix and the two hints that told the user to open a world "to see it in the World Museum".

  What that leaves behind:

  1. **World rows are rows.** The name is a heading again, not a button that swaps the whole Worlds tab for a museum, and the row no longer advertises a target it does not have.
  2. **Backup rows are rows.** Saves lists what it can restore and what it can delete; nothing in the list opens a screen.
  3. **No cache to write.** The marker files and sampled tiles under the launcher's app-data are no longer produced; what an older install left behind is inert.
  4. **One less promise.** The Windows and Linux builds no longer run a museum smoke test, and `docs/museum-acceptance.md` is gone with the ten fixture worlds it described.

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

- **1.6.3 the museum becomes a map** (shipped, then removed in 1.6.4) — the sampled window is drawn as an interactive map (dimension tabs, wheel zoom, drag pan, coordinates under the cursor), stats sit in Settings-shaped groups, advancements are an icon grid with hover names, and markers are the user's own. Structure markers are gone: nothing on the map is classified, only the spawn, the last player position and the points the user places.

  What was wrong, and what it does now:

  1. **A full region drew as a line.** The sampler stepped through a region's chunk index list, and an index is `z * 32 + x`, so it walked one column. It now takes a chunk near the centre of each cell of an 8 × 8 grid, in both directions.
  2. **Wide surfaces were refused.** The 160-chunk cap and its "Too wide to draw." sentence are gone; cells shrink to a pixel and the map zooms and pans instead.
  3. **The map was a thumbnail under the statistics.** It is now the right half of the museum, and it is the part you can operate.
  4. **Recorded structures were drawn.** They are not any more, and no rule guesses at a base, a village or a portal.

## In review

- **1.7.0 a Windows update that does not reinstall** — new work, and the first of the things the ladder is owed before the map. Updating an installed Windows build ran the release's setup, which removes the old installation and puts a new one back: no launcher, no shortcut and no uninstall entry while it runs, and it takes the window. The launcher is a single executable, so the update is now that file replaced after it exits — staged, digest-checked, and swapped by a helper that waits for the process to end, the way the AppImage has always worked. The dialog stops pretending the launcher closes: it says the update is ready and you can keep working until you close Twilight. A folder an ordinary account cannot write still falls back to the setup, and an MSI keeps its installer because Windows Installer would repair a swapped file back.

## Queued

- **the world map, on `conic-worldmap`** (ships between 1.7.0 and 1.8.0) — right-clicking a world row in Worlds opens that world in a map: wheel zoom, drag pan, and the block coordinates under the cursor, as the museum's map did. No new folders and no placeholder screens. The renderer is settled: [`conic-apps/conic-worldmap`](https://github.com/conic-apps/conic-worldmap), pure Rust and MIT, one block per pixel with biome tints, water blending and slope/altitude shading, reading a save read-only. The work the launcher owes is a bounded render around the spawn, a resumable background job with progress and cancel because a first render of a large world takes minutes (0.5–1.5 ms per chunk: 100–300 regions is 1–5 minutes), and a canvas that pans and zooms without rendering again.
- **CurseForge as a second content source** — search and install CurseForge Minecraft content next to Modrinth, once the API key is granted. Constraints that come with the key: it is never committed and never shipped in the repository, no API response is cached to disk, no proxy or relay, and every download uses the `downloadUrl` the file record returns — a file that is not open to third-party clients is refused rather than found somewhere else.

## Not scheduled

- **Viewport and hover polish** — `viewport-fit=cover` for notched displays, and hover variants gated behind `@media (hover: hover)` so a tap does not leave a row stuck in its hover state. Both were measured during the 1.6 audit and deliberately left out of it: neither is a bug, and both touch many files.
