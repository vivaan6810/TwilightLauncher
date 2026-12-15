# Roadmap

Version ladder, newest first. Each version ships as one PR, merged and released before the next.

## In flight — 1.5.7 tiles and cache

- **One capture, two views.** The region headers the chunk map counts are the same ones the surface window samples, so the grid and the window can never disagree about what the world contained.
- **Surface colours from a backup ZIP.** A backup stores the same `region/*.mca` entries, so the coloured window can be read out of the archive instead of only from a world folder.
- **Cache.** The coloured window is a pure function of the region files, so it is cached under the launcher's own root and reused until one of those files changes. Nothing is ever written into the world.

## Queued

- **1.5.8 markers** — player position and named points on the surface window, still read-only, still no generated names.
- **1.5.9 history** — how a world grew over time, from what the save already records.
- **1.6.0 acceptance matrix** — every museum row, on every fixture, asserted end to end.
- **1.6.1 Linux launch toggles audit** — the five toggles under Settings → LINUX are stored and partly applied, but none of them can currently be trusted:

  1. **Native Wayland GLFW** is applied as one JVM argument, `-Dorg.lwjgl.glfw.libname=libglfw.so`. Stock LWJGL 3.3.x still opens GLFW on XWayland, so flipping the toggle has no visible effect on most setups. It needs a version-aware recipe per Minecraft version, and a plain statement for versions that cannot do it at all.
  2. **MangoHud** and **GameMode** are applied by prefixing `mangohud` / `gamemoderun` from `PATH`. When either binary is missing the launch silently proceeds and only a log line mentions it; the toggle still looks on. The UI should say whether the tool is present before the game is started.
  3. **MangoHud** can also be enabled with `MANGOHUD=1` without the wrapper, which is the more reliable of the two routes and is not used today.
  4. **Discrete GPU (DRI_PRIME=1)** and **NVIDIA Prime Offload** set environment variables correctly, but nothing tells the user which one actually took effect, and enabling both at once is not explained anywhere.
  5. Verified against the toggles as rendered in Settings → LINUX (five switches, MangoHud on by default in the captured screen).
