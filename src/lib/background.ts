import type { LauncherSettings } from "../types/launcher";

export type BackgroundOptions = Pick<LauncherSettings, "background_blur" | "background_fit" | "background_brightness" | "background_paused" | "background_economy">;

// Only the key goes into state.json. Large media stays in this installation's webview.
export function mediaStore(key: string, value?: Blob | null): Promise<Blob | undefined> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("twilight-backgrounds", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("media");
    request.onerror = () => reject(request.error);
    request.onsuccess = () => {
      const db = request.result;
      const tx = db.transaction("media", value === undefined ? "readonly" : "readwrite");
      const store = tx.objectStore("media");
      const op = value === undefined ? store.get(key) : value ? store.put(value, key) : store.delete(key);
      tx.oncomplete = () => resolve(value === undefined ? op.result : undefined);
      tx.onabort = () => reject(tx.error ?? new Error("Could not store this background."));
      db.close();
    };
  });
}

export async function prepareBackground(file: File) {
  if (file.size > 512 * 1024 * 1024) throw new Error("Choose a background under 512 MiB.");
  const ext = file.name.split(".").pop()?.toLowerCase() || "";
  const types: Record<string, string> = {
    webm: "video/webm", mp4: "video/mp4", m4v: "video/mp4", mov: "video/quicktime", mkv: "video/x-matroska",
    avi: "video/x-msvideo", ogv: "video/ogg", png: "image/png", apng: "image/png", gif: "image/gif",
    jpg: "image/jpeg", jpeg: "image/jpeg", webp: "image/webp", avif: "image/avif", bmp: "image/bmp",
    tiff: "image/tiff", tif: "image/tiff", heic: "image/heic", heif: "image/heif",
  };
  const type = types[ext];
  if (!type) throw new Error("Unsupported background. Choose an image or a video.");
  const blob = file.slice(0, file.size, type);
  if (["heic", "heif", "tif", "tiff"].includes(ext)) {
    const image = await createImageBitmap(blob).catch(() => { throw new Error("This system cannot convert that format. Try PNG or WebP."); });
    try {
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      canvas.getContext("2d")!.drawImage(image, 0, 0);
      return await new Promise<Blob>((resolve, reject) => canvas.toBlob(b => b ? resolve(b) : reject(new Error("Conversion failed."))));
    } finally { image.close(); }
  }
  return blob;
}
