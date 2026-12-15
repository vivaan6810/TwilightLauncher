# Roadmap

Version ladder, newest first. Each version ships as one PR, merged and released before the next.

## Shipped

- **1.5.7 tiles and cache** — one capture for the grid and the window, surface colours from backup ZIPs, and a cache under the launcher's own root.
- **1.5.8 markers** — spawn, player position and recorded structures on the surface window, named only by the world itself.
- **1.5.9 modern overworld layout** — surface colours for worlds whose overworld lives under `dimensions/minecraft/overworld`, and a quieter museum.

## Queued

- **1.5.10 full world map** — every region rendered in the background to cached tiles, drawn on a canvas with pan and zoom, instead of the sampled window.
- **1.5.11 history** — how a world grew over time, from what the save already records.
- **1.6.0 acceptance matrix** — every museum row, on every fixture, asserted end to end.
- **1.6.1 Linux launch toggles audit** — the five toggles under Settings → LINUX are stored and partly applied, but none of them can currently be trusted:

  1. **Native Wayland GLFW** is applied as one JVM argument, `-Dorg.lwjgl.glfw.libname=libglfw.so`. Stock LWJGL 3.3.x still opens GLFW on XWayland, so flipping the toggle has no visible effect on most setups. It needs a version-aware recipe per Minecraft version, and a plain statement for versions that cannot do it at all.
  2. **MangoHud** and **GameMode** are applied by prefixing `mangohud` / `gamemoderun` from `PATH`. When either binary is missing the launch silently proceeds and only a log line mentions it; the toggle still looks on. The UI should say whether the tool is present before the game is started.
  3. **MangoHud** can also be enabled with `MANGOHUD=1` without the wrapper, which is the more reliable of the two routes and is not used today.
  4. **Discrete GPU (DRI_PRIME=1)** and **NVIDIA Prime Offload** set environment variables correctly, but nothing tells the user which one actually took effect, and enabling both at once is not explained anywhere.
