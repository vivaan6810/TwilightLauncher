import { useEffect, useRef, useState } from "react";
import { mediaStore, type BackgroundOptions } from "../lib/background";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

export function BackgroundMedia({ source, options, suspended, preview, onReady, onError }: {
  source: string | Blob; options: BackgroundOptions; suspended?: boolean; preview?: boolean;
  onReady?: () => void; onError?: () => void;
}) {
  const [media, setMedia] = useState<{url: string; video: boolean}>();
  const [hidden, setHidden] = useState(document.hidden);
  const [reduced, setReduced] = useState(() => window.matchMedia(REDUCED_MOTION).matches);
  const video = useRef<HTMLVideoElement>(null);
  const failed = useRef(onError);
  failed.current = onError;
  useEffect(() => {
    const update = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
  // A looping video is motion: with the preference on, the still frame stays.
  useEffect(() => {
    const query = window.matchMedia(REDUCED_MOTION);
    const update = () => setReduced(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  useEffect(() => {
    let active = true;
    let url: string | undefined;
    setMedia(undefined);
    async function load() {
      if (typeof source === "string" && source.startsWith("data:image/")) {
        setMedia({url: source, video: false});
        return;
      }
      const blob = typeof source === "string" ? await mediaStore(source) : source;
      if (!active) return;
      if (!blob) { failed.current?.(); return; }
      url = URL.createObjectURL(blob);
      setMedia({url, video: blob.type.startsWith("video/")});
    }
    void load().catch(() => { if (active) failed.current?.(); });
    return () => { active = false; if (url) URL.revokeObjectURL(url); };
  }, [source]);
  const paused = hidden || suspended || reduced || options.background_paused || options.background_economy;
  useEffect(() => {
    const el = video.current;
    if (!el) return;
    if (paused) el.pause();
    else void el.play().catch(error => { if (error.name !== "AbortError") failed.current?.(); });
  }, [paused, media]);
  if (!media) return null;
  const blur = options.background_economy ? 0 : Math.min(32, options.background_blur ?? 0);
  const style = {
    objectFit: options.background_fit ?? "cover",
    filter: `brightness(${options.background_brightness ?? 45}%) blur(${blur}px)`,
    transform: blur ? "scale(1.12)" : undefined,
  };
  const props = {src: media.url, className: "h-full w-full", style, onError};
  return media.video ? <video {...props} aria-label="Video preview" ref={video} muted loop playsInline preload="auto" onLoadedData={onReady} />
    : <img {...props} alt={preview ? "Background preview" : ""} onLoad={onReady} />;
}
