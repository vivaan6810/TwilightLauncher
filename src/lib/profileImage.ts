function render(image: HTMLImageElement, maxSide: number, quality = 0.82): string {
  const scale = Math.min(1, maxSide / Math.max(image.naturalWidth, image.naturalHeight));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Image processing is unavailable.");
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/webp", quality);
}

function assertSmall(result: string): string {
  if (!/^data:image\/(webp|png);base64,/.test(result) || result.length > 2_000_000) {
    throw new Error("Choose a smaller image.");
  }
  return result;
}

/** Largest bitmap we will let the webview allocate: 24 MP is ~96 MB of RGBA. */
const MAX_PIXELS = 24_000_000;

/**
 * Reads the pixel size out of the file header, so an oversized image is refused
 * before `decode()` allocates its bitmap. Covers the formats the pickers accept.
 */
export async function headerSize(file: File): Promise<{ width: number; height: number } | null> {
  return sizeOfBytes(new Uint8Array(await file.slice(0, 65_536).arrayBuffer()));
}

/** The same header parse, for callers that already hold bytes. */
export function sizeOfBytes(bytes: Uint8Array): { width: number; height: number } | null {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const isPng = bytes.length > 24 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47
    && bytes[4] === 0x0d && bytes[5] === 0x0a && bytes[6] === 0x1a && bytes[7] === 0x0a
    && bytes[12] === 0x49 && bytes[13] === 0x48 && bytes[14] === 0x44 && bytes[15] === 0x52; // "IHDR"
  if (isPng) return { width: view.getUint32(16), height: view.getUint32(20) };
  if (bytes.length > 4 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    for (let at = 2; at + 9 < bytes.length;) {
      if (bytes[at] !== 0xff) { at += 1; continue; }
      const marker = bytes[at + 1];
      const length = view.getUint16(at + 2);
      const sof = marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker);
      if (sof) return { height: view.getUint16(at + 5), width: view.getUint16(at + 7) };
      at += 2 + length;
    }
    return null;
  }
  const isWebp = bytes.length > 30 && bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[8] === 0x57;
  if (isWebp) {
    const chunk = String.fromCharCode(bytes[12], bytes[13], bytes[14], bytes[15]);
    if (chunk === "VP8 ") {
      return { width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff };
    }
    if (chunk === "VP8L") {
      const bits = view.getUint32(21, true);
      return { width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
    }
    if (chunk === "VP8X") {
      return {
        width: 1 + (bytes[24] | (bytes[25] << 8) | (bytes[26] << 16)),
        height: 1 + (bytes[27] | (bytes[28] << 8) | (bytes[29] << 16)),
      };
    }
  }
  return null;
}

/** Refuses an image whose dimensions would not fit, before any decode happens. */
export async function assertDecodable(file: File): Promise<void> {
  const size = await headerSize(file).catch(() => null);
  if (size && size.width * size.height > MAX_PIXELS) {
    throw new Error("That picture is too large. Choose one under 24 megapixels.");
  }
}

export async function readProfileImage(file: File, maxSide = 1920): Promise<string> {
  // Decoding is what allocates: a 20 000 x 20 000 PNG is 1.6 GB of RGBA before
  // any resize happens, so refuse large files before touching the bitmap.
  if (file.size > 24 << 20) throw new Error("Choose a smaller image.");
  await assertDecodable(file);
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    return assertSmall(render(image, maxSide));
  } finally {
    URL.revokeObjectURL(url);
  }
}

/// Banners are stored inside `state.json`, which is rewritten on every save, so a
/// screenshot data URL (up to ~11 MB) must be shrunk before it is kept there.
export async function shrinkImageDataUrl(dataUrl: string, maxSide = 1600): Promise<string> {
  // Data URLs skip the File path, so they need the same pre-decode size check.
  const head = dataUrl.slice(0, 88_000);
  const encoded = head.slice(head.indexOf(",") + 1);
  const usable = encoded.slice(0, Math.floor(encoded.length / 4) * 4);
  try {
    const bytes = Uint8Array.from(atob(usable), (char) => char.charCodeAt(0));
    const size = sizeOfBytes(bytes);
    if (size && size.width * size.height > MAX_PIXELS) {
      throw new Error("That picture is too large. Choose one under 24 megapixels.");
    }
  } catch (cause) {
    if (cause instanceof Error && cause.message.startsWith("That picture")) throw cause;
  }
  const image = new Image();
  image.src = dataUrl;
  await image.decode();
  let last = "";
  for (const side of [maxSide, 1280, 960]) {
    last = render(image, side);
    if (/^data:image\/(webp|png);base64,/.test(last) && last.length <= 2_000_000) return last;
  }
  return assertSmall(last);
}
