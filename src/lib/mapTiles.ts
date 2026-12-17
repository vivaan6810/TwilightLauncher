export const TILE = 512;
export const scales = [0.25, 0.5, 1, 2, 4, 8];
export interface Camera {
  x: number;
  z: number;
  scale: number;
}
export interface Point {
  x: number;
  z: number;
}
export function tileKeyAt(x: number, z: number) {
  return Math.floor(x / TILE) + "," + Math.floor(z / TILE);
}
// Screen coordinates are CSS pixels relative to the viewport centre.
export function worldFromScreen(c: Camera, p: Point) {
  return { x: c.x + p.x / c.scale, z: c.z + p.z / c.scale };
}
export function screenFromWorld(c: Camera, p: Point) {
  return { x: (p.x - c.x) * c.scale, z: (p.z - c.z) * c.scale };
}
export function zoomAt(c: Camera, anchor: Point, scale: number) {
  const p = worldFromScreen(c, anchor);
  return { x: p.x - anchor.x / scale, z: p.z - anchor.z / scale, scale };
}
export function plan(c: Camera, w: number, h: number) {
  const a = worldFromScreen(c, { x: -w / 2, z: -h / 2 }),
    b = worldFromScreen(c, { x: w / 2, z: h / 2 });
  const left = Math.floor(a.x / TILE),
    right = Math.ceil(b.x / TILE) - 1,
    top = Math.floor(a.z / TILE),
    bottom = Math.ceil(b.z / TILE) - 1;
  const tiles = [];
  for (let x = left - 1; x <= right + 1; x++)
    for (let z = top - 1; z <= bottom + 1; z++) {
      const visible = x >= left && x <= right && z >= top && z <= bottom;
      const distance =
        x === Math.floor(c.x / TILE) && z === Math.floor(c.z / TILE)
          ? 0
          : Math.hypot(x + 0.5 - c.x / TILE, z + 0.5 - c.z / TILE);
      tiles.push({ x, z, key: x + "," + z, visible, distance });
    }
  return tiles.sort((a, b) => Number(b.visible) - Number(a.visible) || a.distance - b.distance);
}
export function restore(key: string, defaults: Camera): Camera {
  try {
    const c = JSON.parse(localStorage.getItem(key) ?? "null");
    if (
      c &&
      Number.isFinite(c.x) &&
      Number.isFinite(c.z) &&
      Math.abs(c.x) <= 30e6 &&
      Math.abs(c.z) <= 30e6 &&
      scales.includes(c.scale)
    )
      return c;
  } catch {
    /* Storage can be disabled. */
  }
  return defaults;
}

// Use powers of two so crossing a single tile boundary rarely changes resolution.
export function bitmapSide(visible: number) {
  let side = TILE;
  while (side > 1 && visible * side ** 2 > 64 * TILE ** 2) side /= 2;
  return side;
}

// Keep one lookup in flight and replace pending work as the pointer moves.
export function latestOnly() {
  let busy = false;
  let pending: (() => Promise<void>) | undefined;
  return async (job: () => Promise<void>) => {
    pending = job;
    if (busy) return;
    busy = true;
    try {
      while (pending) {
        const run = pending;
        pending = undefined;
        await run();
      }
    } finally {
      busy = false;
    }
  };
}
