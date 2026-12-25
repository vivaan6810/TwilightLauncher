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

export async function readProfileImage(file: File, maxSide = 1920): Promise<string> {
  // Decoding is what allocates: a 20 000 x 20 000 PNG is 1.6 GB of RGBA before
  // any resize happens, so refuse large files before touching the bitmap.
  if (file.size > 24 << 20) throw new Error("Choose a smaller image.");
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
