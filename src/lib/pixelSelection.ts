// The clipboard stays inside the editor. Only painted pixels travel so holes
// in a selection never erase artwork underneath a paste.
export interface PixelPatch {
  pixels: ImageData;
  x: number;
  y: number;
}

export function selectionOrigin(mask: Uint8Array, width: number) {
  let x = width, y = Infinity;
  for (let i = 0; i < mask.length; i++) {
    if (!mask[i]) continue;
    x = Math.min(x, i % width);
    y = Math.min(y, Math.floor(i / width));
  }
  return x === width ? null : { x, y };
}

export function liftPixels(ctx: CanvasRenderingContext2D, mask: Uint8Array | null,
  allowed: (index: number) => boolean): PixelPatch | null {
  const { width, height } = ctx.canvas;
  const pixels = ctx.getImageData(0, 0, width, height);
  const rgba = new Uint32Array(pixels.data.buffer);
  let painted = false;
  for (let i = 0; i < rgba.length; i++) {
    if ((mask && !mask[i]) || !allowed(i)) rgba[i] = 0;
    else if (pixels.data[i * 4 + 3]) painted = true;
  }
  if (!painted) return null;
  const origin = mask && selectionOrigin(mask, width);
  return { pixels, x: origin?.x ?? 0, y: origin?.y ?? 0 };
}

// Work on a detached image. A rejected move must leave every source pixel
// intact, even when the source and destination overlap.
export function placePixels(ctx: CanvasRenderingContext2D, patch: PixelPatch,
  dx: number, dy: number, allowed: (index: number) => boolean, moving: boolean) {
  const { width, height } = ctx.canvas;
  const result = ctx.getImageData(0, 0, width, height);
  const dest = new Uint32Array(result.data.buffer);
  const src = new Uint32Array(patch.pixels.data.buffer);
  const mask = new Uint8Array(dest.length);
  if (moving) {
    for (let i = 0; i < src.length; i++) if (patch.pixels.data[i * 4 + 3]) dest[i] = 0;
  }
  for (let i = 0; i < src.length; i++) {
    if (!patch.pixels.data[i * 4 + 3]) continue;
    const x = i % patch.pixels.width + dx;
    const y = Math.floor(i / patch.pixels.width) + dy;
    const index = y * width + x;
    if (x < 0 || y < 0 || x >= width || y >= height || !allowed(index)) return null;
    dest[index] = src[i];
    mask[index] = 1;
  }
  ctx.putImageData(result, 0, 0);
  return mask;
}
