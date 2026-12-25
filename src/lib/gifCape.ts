/**
 * Animated cape support.
 *
 * Minecraft draws a cape from one still texture, so the frame the game shows is
 * the first one; the animation itself lives in the launcher, where the wardrobe
 * and the editor play it. The original file is kept alongside the frames so
 * "Save the GIF" hands back exactly what was imported.
 */

export interface CapeAnimation {
  /** Delay between frames, in milliseconds, from the file's own timing. */
  frame_ms: number;
  /** Frame data URLs, already composed at the cape's texture size. */
  frames: string[];
  /** The original animated file, so it can be saved out unchanged. */
  source: string;
}

interface DecoderFrame {
  image: { close?: () => void };
}

interface Decoder {
  tracks: {
    ready: Promise<void>;
    selectedTrack: { frameCount: number; repetitionCount?: number };
  };
  decode: (options: { frameIndex: number }) => Promise<DecoderFrame>;
  close: () => void;
}

type DecoderCtor = new (init: { data: ArrayBuffer | Uint8Array; type: string }) => Decoder;

function imageDecoderCtor(): DecoderCtor | null {
  const ctor = (globalThis as unknown as { ImageDecoder?: DecoderCtor }).ImageDecoder;
  return typeof ctor === "function" ? ctor : null;
}

export function isGifDataUrl(dataUrl: string): boolean {
  return /^data:image\/gif;/i.test(dataUrl);
}

/** How many frames a file has, without decoding the pixels. */
export async function gifFrameCount(dataUrl: string): Promise<number> {
  const ctor = imageDecoderCtor();
  if (!ctor) return 1;
  try {
    const decoder = new ctor({ data: await dataUrlToBytes(dataUrl), type: "image/gif" });
    await decoder.tracks.ready;
    const count = decoder.tracks.selectedTrack.frameCount;
    decoder.close();
    return Math.max(1, count);
  } catch {
    return 1;
  }
}

async function dataUrlToBytes(dataUrl: string): Promise<Uint8Array> {
  const response = await fetch(dataUrl);
  return new Uint8Array(await response.arrayBuffer());
}

/**
 * Decode every frame and bake it into the cape's texture size. Capped at 48
 * frames and 6 MB of PNGs: a long GIF must not turn into a wardrobe that takes
 * a second to paint.
 */
export async function gifToCapeFrames(
  dataUrl: string,
  width: number,
  height: number
): Promise<CapeAnimation | null> {
  const ctor = imageDecoderCtor();
  if (!ctor) return null;
  let decoder: Decoder;
  try {
    decoder = new ctor({ data: await dataUrlToBytes(dataUrl), type: "image/gif" });
    await decoder.tracks.ready;
  } catch {
    return null;
  }
  const total = Math.max(1, decoder.tracks.selectedTrack.frameCount);
  const step = Math.max(1, Math.ceil(total / 48));
  const frames: string[] = [];
  let bytes = 0;
  let delayTotal = 0;
  let delayCount = 0;

  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    decoder.close();
    return null;
  }
  ctx.imageSmoothingEnabled = false;

  try {
    for (let index = 0; index < total; index += 1) {
      const frame = await decoder.decode({ frameIndex: index });
      const duration = (frame as unknown as { image: { duration?: number } }).image.duration ?? 0;
      if (index % step !== 0) {
        frame.image.close?.();
        if (duration) {
          delayTotal += duration / 1000;
          delayCount += 1;
        }
        continue;
      }
      ctx.clearRect(0, 0, width, height);
      ctx.drawImage(frame.image as unknown as CanvasImageSource, 0, 0, width, height);
      frame.image.close?.();
      const png = canvas.toDataURL("image/png");
      bytes += png.length;
      frames.push(png);
      if (duration) {
        delayTotal += duration / 1000;
        delayCount += 1;
      }
      if (bytes > 6_000_000 || frames.length >= 48) break;
    }
  } catch {
    // A partly decoded GIF is still worth keeping: the frames read so far.
  } finally {
    decoder.close();
  }

  if (frames.length < 2) return null;
  const frameMs = Math.max(20, Math.round(delayCount ? delayTotal / delayCount : 100));
  return { frame_ms: frameMs, frames, source: dataUrl };
}

/** Total animated bytes an item carries, used to refuse oversized imports early. */
export function animationBytes(animation: CapeAnimation | null | undefined): number {
  if (!animation) return 0;
  return animation.frames.reduce((sum, frame) => sum + frame.length, 0) + animation.source.length;
}
