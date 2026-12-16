# Roadmap

Version ladder, newest first. Each version ships as one PR, merged and released before the next.

## Shipped

- **1.5.7 tiles and cache** — one capture for the grid and the window, surface colours from backup ZIPs, and a cache under the launcher's own root.
- **1.5.8 markers** — spawn, player position and recorded structures on the surface window, named only by the world itself.
- **1.5.9 modern overworld layout** — surface colours for worlds whose overworld lives under `dimensions/minecraft/overworld`, and a quieter museum.

## In review

- **1.6.0 the museum line as one release** — same content as 1.5.9, renumbered. There is no 1.5.10: the browser stretch of the ladder is cancelled, so the museum series closes as 1.6.0 instead of continuing through a 1.5.10.

## Queued

- **1.6.1 acceptance matrix** — every museum row, on every fixture, asserted end to end.
- **1.6.2 Linux launch toggles audit** — the five toggles under Settings → LINUX are stored and partly applied, but none of them can currently be trusted:

  1. **Native Wayland GLFW** is applied as one JVM argument, `-Dorg.lwjgl.glfw.libname=libglfw.so`. Stock LWJGL 3.3.x still opens GLFW on XWayland, so flipping the toggle has no visible effect on most setups. It needs a version-aware recipe per Minecraft version, and a plain statement for versions that cannot do it at all.
  2. **MangoHud** and **GameMode** are applied by prefixing `mangohud` / `gamemoderun` from `PATH`. When either binary is missing the launch silently proceeds and only a log line mentions it; the toggle still looks on. The UI should say whether the tool is present before the game is started.
  3. **MangoHud** can also be enabled with `MANGOHUD=1` without the wrapper, which is the more reliable of the two routes and is not used today.
  4. **Discrete GPU (DRI_PRIME=1)** and **NVIDIA Prime Offload** set environment variables correctly, but nothing tells the user which one actually took effect, and enabling both at once is not explained anywhere.

## Not scheduled

- **Full coloured world map** — every region rendered in the background to cached tiles, drawn on a canvas with pan and zoom. The cost is why it is not on the ladder: a per-chunk NBT parse runs 0.5–1.5 ms, so 100–300 regions take 1–5 minutes and 1,000 regions take 8–25 minutes, which means it can only ever be an incremental, resumable job. Until then the sampled window stays as the instant preview, and the grid already covers the whole world from region headers.
