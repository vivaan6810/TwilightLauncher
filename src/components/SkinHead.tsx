import { useEffect, useState } from "react";

const faces = [
  { name: "front", x: 8, y: 8, rotation: "" },
  { name: "back", x: 24, y: 8, rotation: "rotateY(180deg)" },
  { name: "right", x: 16, y: 8, rotation: "rotateY(90deg)" },
  { name: "left", x: 0, y: 8, rotation: "rotateY(-90deg)" },
  { name: "top", x: 8, y: 0, rotation: "rotateX(90deg)" },
  { name: "bottom", x: 16, y: 0, rotation: "rotateX(-90deg)" },
];

const normalizedSkinCache = new Map<string, string>();
const pendingSkinTextures = new Map<string, Promise<string>>();
const MAX_NORMALIZED_CACHE = 128;

async function normalizeSkinHeadTexture(src: string): Promise<string> {
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.src = src;
  await img.decode();

  // The faces below read a 64px skin at 4x. Anything else — an HD 128px or 256px
  // export, or a legacy 32px texture — has to keep that layout, or the face shows
  // the pixels beside the head instead of the head.
  const scale = Math.max(1, img.naturalWidth / 64);
  const width = Math.max(1, Math.round(img.naturalWidth / scale));
  const height = Math.max(1, Math.round(img.naturalHeight / scale));
  const canvas = document.createElement("canvas");
  canvas.width = 64;
  canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return src;

  ctx.imageSmoothingEnabled = false;
  ctx.clearRect(0, 0, 64, 64);
  ctx.drawImage(img, 0, 0, width, height);

  const skinPixels = ctx.getImageData(0, 0, 64, 64).data;
  let hasTransparency = false;
  for (let i = 3; i < skinPixels.length; i += 4) {
    if (skinPixels[i] < 255) {
      hasTransparency = true;
      break;
    }
  }
  if (!hasTransparency) {
    // A 64x32 texture has no hat layer: clear the area it would occupy.
    ctx.clearRect(32, 0, 32, 16);
  }

  const normalized = canvas.toDataURL("image/png");
  if (normalizedSkinCache.size >= MAX_NORMALIZED_CACHE) {
    const oldest = normalizedSkinCache.keys().next().value;
    if (oldest !== undefined) normalizedSkinCache.delete(oldest);
  }
  normalizedSkinCache.set(src, normalized);
  return normalized;
}

export function SkinHead({ skinUrl, plate = false }: { skinUrl: string; plate?: boolean }) {
  const [resolvedUrl, setResolvedUrl] = useState<string>(
    () => normalizedSkinCache.get(skinUrl) ?? skinUrl
  );

  useEffect(() => {
    const cached = normalizedSkinCache.get(skinUrl);
    if (cached) {
      setResolvedUrl(cached);
      return;
    }
    setResolvedUrl(skinUrl);
    let active = true;
    // Heads mounted together share one decode and canvas export. Allow failed loads to retry.
    let texture = pendingSkinTextures.get(skinUrl);
    if (!texture) {
      texture = normalizeSkinHeadTexture(skinUrl).finally(() => pendingSkinTextures.delete(skinUrl));
      pendingSkinTextures.set(skinUrl, texture);
    }
    void texture
      .then((url) => {
        if (active) setResolvedUrl(url);
      })
      .catch(() => {
        if (active) setResolvedUrl(skinUrl);
      });
    return () => {
      active = false;
    };
  }, [skinUrl]);

  const safeCssUrl = resolvedUrl.replace(/["\\\r\n]/g, "");

  return (
    <div aria-hidden="true" className={`grid size-14 shrink-0 place-items-center [perspective:140px] ${
      plate ? "rounded-xl bg-elevated/70 ring-1 ring-border/60" : ""
    }`}>
      <div
        data-skin-head
        className="relative size-8 [transform-style:preserve-3d] [transform:rotateX(var(--head-pitch,-12deg))_rotateY(var(--head-yaw,-20deg))] transition-transform duration-150 ease-out motion-reduce:transition-none motion-reduce:[transform:rotateX(-12deg)_rotateY(-20deg)]"
      >
        {faces.map(({ name, x, y, rotation }) => (
          <div
            key={name}
            className="absolute inset-0 [backface-visibility:hidden] [image-rendering:pixelated] bg-transparent bg-no-repeat"
            style={{
              // Overlap the faces by 3%: they are separate 3D layers, and
              // antialiased edges leave a hairline of the plate showing between
              // them. Overlapping fills that seam with skin instead.
              transform: `${rotation} translateZ(16px) scale(1.06)`,
              backgroundImage: `url("${safeCssUrl}")`,
              backgroundSize: "256px 256px",
              backgroundPosition: `${-x * 4}px ${-y * 4}px`,
            }}
          />
        ))}
      </div>
    </div>
  );
}
