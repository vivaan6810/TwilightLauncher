/**
 * Geometry and pixel operations for the wardrobe editor.
 *
 * Everything here works on the two texture layouts Minecraft understands:
 * a skin, 64×64 (or 128×128 / 256×256 for HD), and a cape, 64×32 (or the
 * matching HD sizes). A legacy 64×32 skin is converted on the way in, because a
 * square texture is not mirrored by the game and would show blank left limbs.
 */

export type EditorKind = "skin" | "cape";

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PartFaces {
  base: Rect;
  overlay: Rect;
}

export type PartId = "head" | "body" | "rightArm" | "leftArm" | "rightLeg" | "leftLeg";

export const PART_ORDER: PartId[] = ["head", "body", "rightArm", "leftArm", "rightLeg", "leftLeg"];

export const PART_LABELS: Record<PartId, string> = {
  head: "Head",
  body: "Body",
  rightArm: "Right arm",
  leftArm: "Left arm",
  rightLeg: "Right leg",
  leftLeg: "Left leg",
};

/** Rectangles are written for a 64×64 skin and scaled for HD textures. */
const PART_TABLE: Record<PartId, { base: [number, number, number, number]; overlay: [number, number, number, number] }> = {
  head: { base: [0, 0, 32, 16], overlay: [32, 0, 32, 16] },
  body: { base: [16, 16, 24, 16], overlay: [16, 32, 24, 16] },
  rightArm: { base: [40, 16, 16, 16], overlay: [40, 32, 16, 16] },
  leftArm: { base: [32, 48, 16, 16], overlay: [48, 48, 16, 16] },
  rightLeg: { base: [0, 16, 16, 16], overlay: [0, 32, 16, 16] },
  leftLeg: { base: [16, 48, 16, 16], overlay: [0, 48, 16, 16] },
};

/** The rectangles of every part, in pixels of a texture `width` across. */
export function partsFor(width: number, height: number): Record<PartId, PartFaces> {
  const scale = width / 64;
  // A legacy 64×32 skin has no second layer: its overlay slots are still drawn
  // from the same table but land on unused pixels, so they are skipped.
  const hasOverlay = height >= 64;
  const out = {} as Record<PartId, PartFaces>;
  for (const id of PART_ORDER) {
    const [bx, by, bw, bh] = PART_TABLE[id].base;
    const [ox, oy, ow, oh] = PART_TABLE[id].overlay;
    out[id] = {
      base: { x: bx * scale, y: by * scale, w: bw * scale, h: bh * scale },
      overlay: hasOverlay
        ? { x: ox * scale, y: oy * scale, w: ow * scale, h: oh * scale }
        : { x: 0, y: 0, w: 0, h: 0 },
    };
  }
  return out;
}

/**
 * The vanilla box unwrap of each part: size (w, h, d) in skin pixels and the
 * texOffs of its two layers. A face is what a pen stroke actually belongs to, so
 * a mirror has to reflect *inside* one face — reflecting across the middle of the
 * whole sheet sends a chest pixel into the neighbouring arm's rectangle, which is
 * the "it copies to the hand" bug.
 */
type ArmVariant = "classic" | "slim";

const PART_BOX: Record<PartId, { size: [number, number, number]; offset: { base: [number, number]; overlay: [number, number] } }> = {
  head: { size: [8, 8, 8], offset: { base: [0, 0], overlay: [32, 0] } },
  body: { size: [8, 12, 4], offset: { base: [16, 16], overlay: [16, 32] } },
  rightArm: { size: [4, 12, 4], offset: { base: [40, 16], overlay: [40, 32] } },
  leftArm: { size: [4, 12, 4], offset: { base: [32, 48], overlay: [48, 48] } },
  rightLeg: { size: [4, 12, 4], offset: { base: [0, 16], overlay: [0, 32] } },
  leftLeg: { size: [4, 12, 4], offset: { base: [16, 48], overlay: [0, 48] } },
};

export type PartFace = "px" | "nx" | "py" | "ny" | "pz" | "nz";
export const FACE_ORDER: PartFace[] = ["px", "nx", "py", "ny", "pz", "nz"];

/**
 * The six faces of a part, in pixels of a texture `width` across. A slim (Alex)
 * arm is three pixels wide, so its faces sit two pixels left of a classic arm's
 * own — mirroring with the classic width would step into the next face.
 */
export function faceRects(
  part: PartId,
  layer: "base" | "overlay",
  width: number,
  variant: ArmVariant = "classic",
): Record<PartFace, Rect> {
  const scale = width / 64;
  const box = PART_BOX[part];
  const { offset } = box;
  const slim = variant === "slim" && (part === "rightArm" || part === "leftArm");
  const [w, h, d] = slim ? [3, box.size[1], box.size[2]] as [number, number, number] : box.size;
  const [u, v] = offset[layer];
  const raw: Record<PartFace, [number, number, number, number]> = {
    nx: [u, v + d, d, h],
    nz: [u + d, v + d, w, h],
    px: [u + d + w, v + d, d, h],
    pz: [u + d + w + d, v + d, w, h],
    py: [u + d, v, w, d],
    ny: [u + d + w, v, w, d],
  };
  const out = {} as Record<PartFace, Rect>;
  for (const face of FACE_ORDER) {
    const [x, y, rw, rh] = raw[face];
    out[face] = { x: x * scale, y: y * scale, w: rw * scale, h: rh * scale };
  }
  return out;
}

/**
 * The face under a pixel: the part at (x, y), then the one of its six faces that
 * holds the point. Falls back to the part's own rectangle for the padding pixels
 * between faces, so a mirror still lands on the same part.
 */
export function faceAt(
  parts: Record<PartId, PartFaces>,
  x: number,
  y: number,
  layer: "base" | "overlay",
  width: number,
  variant: ArmVariant = "classic",
): Rect | null {
  const other = layer === "base" ? "overlay" : "base";
  const partHere = partAt(parts, x, y, layer);
  const part = partHere ?? partAt(parts, x, y, other);
  if (!part) return null;
  // Free draw lets a stroke land on either layer, so the layer that *contains the
  // point* is the one to mirror inside — not the one the panel has selected.
  const usedLayer = partHere ? layer : other;
  const rects = faceRects(part, usedLayer, width, variant);
  for (const face of FACE_ORDER) {
    const rect = rects[face];
    if (rect.w > 0 && rect.h > 0 && x >= rect.x && y >= rect.y && x < rect.x + rect.w && y < rect.y + rect.h) return rect;
  }
  const fallback = parts[part][usedLayer];
  return fallback.w > 0 && fallback.h > 0 ? fallback : null;
}

export function partAt(parts: Record<PartId, PartFaces>, x: number, y: number, layer: "base" | "overlay"): PartId | null {
  for (const id of PART_ORDER) {
    const rect = parts[id][layer];
    if (rect.w > 0 && x >= rect.x && y >= rect.y && x < rect.x + rect.w && y < rect.y + rect.h) return id;
  }
  return null;
}

export function rectContains(rect: Rect, x: number, y: number): boolean {
  return rect.w > 0 && x >= rect.x && y >= rect.y && x < rect.x + rect.w && y < rect.y + rect.h;
}

/** A 0-byte mask per pixel: which layer owns it. */
export function layerMask(width: number, height: number): Uint8Array {
  const mask = new Uint8Array(width * height);
  const parts = partsFor(width, height);
  for (const id of PART_ORDER) {
    for (const [index, layer] of [["base", 1], ["overlay", 2]] as const) {
      const rect = parts[id][index];
      for (let y = rect.y; y < rect.y + rect.h; y += 1) {
        for (let x = rect.x; x < rect.x + rect.w; x += 1) mask[y * width + x] |= layer;
      }
    }
  }
  return mask;
}

/**
 * Copy the right limbs into the left ones, mirroring each face across the seam.
 * A 64×32 skin relies on the game doing this; a square texture does not, so the
 * conversion is baked in before the player paints.
 */
export function modernizeLegacySkin(ctx: CanvasRenderingContext2D) {
  const mirror = (sx: number, sy: number, w: number, h: number, dx: number, dy: number) => {
    const source = ctx.getImageData(sx, sy, w, h);
    const target = ctx.createImageData(w, h);
    for (let y = 0; y < h; y += 1) {
      for (let x = 0; x < w; x += 1) {
        const from = (y * w + (w - 1 - x)) * 4;
        const to = (y * w + x) * 4;
        target.data[to] = source.data[from];
        target.data[to + 1] = source.data[from + 1];
        target.data[to + 2] = source.data[from + 2];
        target.data[to + 3] = source.data[from + 3];
      }
    }
    ctx.putImageData(target, dx, dy);
  };
  mirror(4, 16, 4, 4, 20, 48);
  mirror(8, 16, 4, 4, 24, 48);
  mirror(8, 20, 4, 12, 16, 52);
  mirror(4, 20, 4, 12, 20, 52);
  mirror(0, 20, 4, 12, 24, 52);
  mirror(12, 20, 4, 12, 28, 52);
  mirror(44, 16, 4, 4, 36, 48);
  mirror(48, 16, 4, 4, 40, 48);
  mirror(48, 20, 4, 12, 32, 52);
  mirror(44, 20, 4, 12, 36, 52);
  mirror(40, 20, 4, 12, 40, 52);
  mirror(52, 20, 4, 12, 44, 52);
}

/** Clear one part, or the whole texture, without touching the rest. */
export function clearRegion(ctx: CanvasRenderingContext2D, rect: Rect) {
  if (rect.w <= 0 || rect.h <= 0) return;
  ctx.clearRect(rect.x, rect.y, rect.w, rect.h);
}

export function clearEverything(ctx: CanvasRenderingContext2D, width: number, height: number) {
  ctx.clearRect(0, 0, width, height);
}

/** Flip a region top to bottom, in place. */
export function flipRegionVertical(ctx: CanvasRenderingContext2D, rect: Rect) {
  if (rect.w <= 0 || rect.h <= 0) return;
  const image = ctx.getImageData(rect.x, rect.y, rect.w, rect.h);
  const out = ctx.createImageData(rect.w, rect.h);
  for (let y = 0; y < rect.h; y += 1) {
    const from = (rect.h - 1 - y) * rect.w * 4;
    out.data.set(image.data.subarray(from, from + rect.w * 4), y * rect.w * 4);
  }
  ctx.putImageData(out, rect.x, rect.y);
}

/** Swap the two arms or the two legs, mirroring each face onto its twin. */
export function copyLimb(ctx: CanvasRenderingContext2D, parts: Record<PartId, PartFaces>, from: "arm" | "leg", layer: "base" | "overlay") {
  const [source, target]: [PartId, PartId] =
    from === "arm" ? ["rightArm", "leftArm"] : ["rightLeg", "leftLeg"];
  const src = parts[source][layer];
  const dst = parts[target][layer];
  if (src.w <= 0 || dst.w <= 0) return;
  const image = ctx.getImageData(src.x, src.y, src.w, src.h);
  const out = ctx.createImageData(src.w, src.h);
  // Faces run left, front, right, back, so a mirrored copy reverses the row of
  // faces as well as each face; the plain reverse keeps the seams lined up.
  for (let y = 0; y < src.h; y += 1) {
    for (let x = 0; x < src.w; x += 1) {
      const from = (y * src.w + (src.w - 1 - x)) * 4;
      const to = (y * src.w + x) * 4;
      out.data[to] = image.data[from];
      out.data[to + 1] = image.data[from + 1];
      out.data[to + 2] = image.data[from + 2];
      out.data[to + 3] = image.data[from + 3];
    }
  }
  ctx.putImageData(out, dst.x, dst.y);
}

/**
 * Fill transparent base pixels with the part's own colour, so a skin that was
 * cleared by a stray transparent save comes back looking whole.
 */
export function repairSkin(ctx: CanvasRenderingContext2D, parts: Record<PartId, PartFaces>) {
  for (const id of PART_ORDER) {
    const rect = parts[id].base;
    if (rect.w <= 0) continue;
    const image = ctx.getImageData(rect.x, rect.y, rect.w, rect.h);
    const counts = new Map<string, number>();
    for (let i = 0; i < image.data.length; i += 4) {
      if (image.data[i + 3] === 0) continue;
      const key = `${image.data[i]},${image.data[i + 1]},${image.data[i + 2]}`;
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    if (counts.size === 0) continue;
    let fill = "";
    let best = 0;
    for (const [key, count] of counts) {
      if (count > best) {
        best = count;
        fill = key;
      }
    }
    const [r, g, b] = fill.split(",").map(Number);
    let changed = false;
    for (let i = 0; i < image.data.length; i += 4) {
      if (image.data[i + 3] !== 0) continue;
      image.data[i] = r;
      image.data[i + 1] = g;
      image.data[i + 2] = b;
      image.data[i + 3] = 255;
      changed = true;
    }
    if (changed) ctx.putImageData(image, rect.x, rect.y);
  }
}

// --- colour helpers --------------------------------------------------------

export function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace("#", "");
  const value = clean.length === 3 ? clean.split("").map((c) => c + c).join("") : clean.padEnd(6, "0");
  return [parseInt(value.slice(0, 2), 16) || 0, parseInt(value.slice(2, 4), 16) || 0, parseInt(value.slice(4, 6), 16) || 0];
}

export function rgbToHex(r: number, g: number, b: number): string {
  const part = (n: number) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");
  return `#${part(r)}${part(g)}${part(b)}`;
}

/** Nine steps from near-black to near-white, all in the current hue. */
export function shadesOf(hex: string): string[] {
  const [r, g, b] = hexToRgb(hex);
  return [0.22, 0.38, 0.55, 0.72, 1, 1.16, 1.32, 1.5, 1.72].map((factor) => {
    if (factor <= 1) return rgbToHex(r * factor, g * factor, b * factor);
    const t = factor - 1;
    return rgbToHex(r + (255 - r) * t, g + (255 - g) * t, b + (255 - b) * t);
  });
}

/** Every distinct colour of a texture, most used first. */
export function paletteFromTexture(ctx: CanvasRenderingContext2D, width: number, height: number, limit = 48): string[] {
  const image = ctx.getImageData(0, 0, width, height);
  const counts = new Map<string, number>();
  for (let i = 0; i < image.data.length; i += 4) {
    if (image.data[i + 3] === 0) continue;
    const key = rgbToHex(image.data[i], image.data[i + 1], image.data[i + 2]);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, limit).map(([hex]) => hex);
}

/** Parse Paint.NET `.hex` lists and GIMP `.gpl` palettes. */
export function parsePaletteFile(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    // Comments are `;` in .hex files and `#` in .gpl, but a bare `#RRGGBB` is a colour.
    if (line.startsWith(";")) continue;
    if (line.startsWith("#") && !/^#[0-9a-f]{6}$/i.test(line)) continue;
    if (/^(GIMP|Name:|Columns:)/i.test(line)) continue;
    const hex = /#?([0-9a-f]{6})\b/i.exec(line);
    if (hex) {
      out.push(`#${hex[1].toLowerCase()}`);
      continue;
    }
    const rgb = /^(\d{1,3})\s+(\d{1,3})\s+(\d{1,3})/.exec(line);
    if (rgb) out.push(rgbToHex(Number(rgb[1]), Number(rgb[2]), Number(rgb[3])));
  }
  return [...new Set(out)].slice(0, 256);
}

export function paletteToHexFile(colours: string[]): string {
  return colours.map((hex) => hex.replace("#", "").toUpperCase()).join("\r\n") + "\r\n";
}

export function paletteToGplFile(name: string, colours: string[]): string {
  const rows = colours.map((hex) => {
    const [r, g, b] = hexToRgb(hex);
    return `${r.toString().padStart(3)} ${g.toString().padStart(3)} ${b.toString().padStart(3)}\t${hex.toUpperCase()}`;
  });
  return `GIMP Palette\nName: ${name}\nColumns: 8\n#\n${rows.join("\n")}\n`;
}

/**
 * A plausible random character, so the builder has something to start from:
 * eight colours from a warm/cool split, laid over each part with a two-tone
 * shade for the sides.
 */
export function randomCharacter(ctx: CanvasRenderingContext2D, width: number, height: number, palette: string[]) {
  const parts = partsFor(width, height);
  const pool = palette.length > 1 ? palette : ["#2f4858", "#86bbd8", "#f6ae2d", "#f26419", "#33658a", "#f7b32b"];
  const pick = () => pool[Math.floor(Math.random() * pool.length)];
  const skin = pick();
  const shirt = pick();
  const trousers = pick();
  const hair = pick();
  const paint = (rect: Rect, colour: string) => {
    ctx.fillStyle = colour;
    ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
  };
  for (const id of PART_ORDER) {
    const rect = parts[id].base;
    if (rect.w <= 0) continue;
    const colour = id === "head" ? skin : id === "body" ? shirt : trousers;
    paint(rect, colour);
    ctx.fillStyle = hair;
    if (id === "head") ctx.fillRect(rect.x, rect.y, rect.w, Math.max(1, Math.round(rect.h * 0.3)));
  }
  // Give every face one darker edge so the model reads as a solid.
  ctx.globalCompositeOperation = "source-atop";
  ctx.fillStyle = "rgba(0,0,0,0.18)";
  ctx.fillRect(0, 0, width, height);
  ctx.globalCompositeOperation = "source-over";
}

/** Scale a texture with nearest-neighbour sampling, keeping every pixel crisp. */
export function resample(source: HTMLCanvasElement, width: number, height: number): string {
  const out = document.createElement("canvas");
  out.width = width;
  out.height = height;
  const ctx = out.getContext("2d");
  if (!ctx) return source.toDataURL("image/png");
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(source, 0, 0, width, height);
  return out.toDataURL("image/png");
}
