import React, { useEffect, useRef, useState } from "react";

interface Props {
  colour: string;
  onChange: (hex: string) => void;
  /** Colours already on the texture, offered beside the wheel. */
  swatches: string[];
  label?: string;
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = /^#[0-9a-f]{6}$/i.test(hex) ? hex.slice(1) : "000000";
  return [0, 2, 4].map((at) => parseInt(clean.slice(at, at + 2), 16)) as [number, number, number];
}

function rgbToHex(r: number, g: number, b: number): string {
  const part = (n: number) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");
  return `#${part(r)}${part(g)}${part(b)}`;
}

function hexToHsv(hex: string): { h: number; s: number; v: number } {
  const [r, g, b] = hexToRgb(hex).map((value) => value / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  let h = 0;
  if (delta) {
    if (max === r) h = ((g - b) / delta) % 6;
    else if (max === g) h = (b - r) / delta + 2;
    else h = (r - g) / delta + 4;
  }
  return { h: Math.round(((h * 60) + 360) % 360), s: max ? Math.round((delta / max) * 100) : 0, v: Math.round(max * 100) };
}

function hsvToHex(h: number, s: number, v: number): string {
  const sat = s / 100;
  const val = v / 100;
  const c = val * sat;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = val - c;
  const [r, g, b] =
    h < 60 ? [c, x, 0] :
    h < 120 ? [x, c, 0] :
    h < 180 ? [0, c, x] :
    h < 240 ? [0, x, c] :
    h < 300 ? [x, 0, c] : [c, 0, x];
  return rgbToHex((r + m) * 255, (g + m) * 255, (b + m) * 255);
}

/**
 * A colour picker with a wheel, offered beside the swatch grid rather than
 * instead of it: the wheel is for finding a colour, the grid is for reusing one
 * that is already on the skin.
 */
export const ColourPicker: React.FC<Props> = ({ colour, onChange, swatches, label = "main" }) => {
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<"wheel" | "swatches">("wheel");
  // Hue survives a trip through grey, where it cannot be recovered from the hex.
  const [hsv, setHsv] = useState(() => hexToHsv(colour));
  const [hexDraft, setHexDraft] = useState(colour);
  const root = useRef<HTMLDivElement | null>(null);
  const ring = useRef<HTMLDivElement | null>(null);
  const square = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setHsv((current) => {
      const next = hexToHsv(colour);
      // Grey and black carry no hue of their own, so keep the one being dragged
      // instead of snapping the ring back to red.
      return next.s === 0 || next.v === 0 ? { ...next, h: current.h } : next;
    });
    setHexDraft(colour);
  }, [colour]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside, true);
    return () => document.removeEventListener("pointerdown", outside, true);
  }, [open]);

  const commit = (next: { h: number; s: number; v: number }) => {
    setHsv(next);
    const hex = hsvToHex(next.h, next.s, next.v);
    setHexDraft(hex);
    onChange(hex);
  };

  const dragRing = (event: React.PointerEvent<HTMLDivElement>) => {
    const node = ring.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    const dx = event.clientX - (rect.left + rect.width / 2);
    const dy = event.clientY - (rect.top + rect.height / 2);
    const angle = (Math.atan2(dy, dx) * 180) / Math.PI + 90;
    commit({ ...hsv, h: Math.round((angle + 360) % 360) });
  };

  const dragSquare = (event: React.PointerEvent<HTMLDivElement>) => {
    const node = square.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    const s = Math.max(0, Math.min(100, ((event.clientX - rect.left) / rect.width) * 100));
    const v = Math.max(0, Math.min(100, 100 - ((event.clientY - rect.top) / rect.height) * 100));
    commit({ ...hsv, s: Math.round(s), v: Math.round(v) });
  };

  const pickup = (event: React.PointerEvent<HTMLDivElement>, handler: (e: React.PointerEvent<HTMLDivElement>) => void) => {
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    handler(event);
  };

  const ringAngle = (hsv.h - 90) * (Math.PI / 180);

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        onClick={() => setOpen((current) => !current)}
        className="flex items-center gap-1.5 rounded-lg border border-border px-1.5 py-1"
        title="Colour picker"
      >
        <span className="h-5 w-5 rounded-md border border-black/30" style={{ backgroundColor: colour }} />
        <span className="font-mono text-[10px] text-muted">{colour}</span>
        <span className="text-[10px] text-muted">{label}</span>
      </button>

      {open && (
        <div className="absolute right-0 top-full z-50 mt-1 max-h-[70vh] w-[min(224px,calc(100vw-2rem))] overflow-auto rounded-xl border border-border bg-bg p-2 shadow-2xl">
          <div className="mb-2 flex gap-1">
            {(["wheel", "swatches"] as const).map((id) => (
              <button key={id} type="button" onClick={() => setMode(id)}
                className={`flex-1 rounded-md border border-border px-1 py-1 text-[10px] ${mode === id ? "bg-fg text-bg" : ""}`}>
                {id === "wheel" ? "Wheel" : "Swatches"}
              </button>
            ))}
          </div>

          {mode === "wheel" ? (
            <div className="select-none">
              <div
                ref={ring}
                onPointerDown={(event) => pickup(event, dragRing)}
                onPointerMove={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) dragRing(event); }}
                className="relative mx-auto h-[136px] w-[136px] touch-none rounded-full"
                style={{
                  background: "conic-gradient(from 0deg, #ff0000, #ffff00, #00ff00, #00ffff, #0000ff, #ff00ff, #ff0000)",
                  mask: "radial-gradient(circle, transparent 52%, #000 53%)",
                  WebkitMask: "radial-gradient(circle, transparent 52%, #000 53%)",
                }}
                aria-label="Hue"
              >
                <span
                  className="pointer-events-none absolute h-3 w-3 rounded-full border-2 border-white shadow"
                  style={{
                    left: `calc(50% + ${Math.cos(ringAngle) * 58}px - 6px)`,
                    top: `calc(50% + ${Math.sin(ringAngle) * 58}px - 6px)`,
                    backgroundColor: hsvToHex(hsv.h, 100, 100),
                  }}
                />
              </div>
              <div
                ref={square}
                onPointerDown={(event) => pickup(event, dragSquare)}
                onPointerMove={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) dragSquare(event); }}
                className="relative mx-auto -mt-[106px] h-[76px] w-[76px] touch-none rounded-md border border-black/30"
                style={{
                  backgroundColor: hsvToHex(hsv.h, 100, 100),
                  backgroundImage:
                    "linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, transparent)",
                }}
                aria-label="Saturation and brightness"
              >
                <span
                  className="pointer-events-none absolute h-2.5 w-2.5 rounded-full border-2 border-white shadow"
                  style={{ left: `calc(${hsv.s}% - 5px)`, top: `calc(${100 - hsv.v}% - 5px)` }}
                />
              </div>
              <div className="mt-[34px] h-0" />
            </div>
          ) : (
            <div className="grid grid-cols-8 gap-1">
              {swatches.map((hex, index) => (
                <button key={`${hex}-${index}`} type="button" title={hex}
                  onClick={() => onChange(hex)}
                  className="h-5 w-5 rounded-sm border border-black/20" style={{ backgroundColor: hex }} />
              ))}
            </div>
          )}

          <div className="mt-2 flex items-center gap-1">
            <input
              value={hexDraft}
              onChange={(event) => {
                const value = event.target.value;
                setHexDraft(value);
                if (/^#?[0-9a-f]{6}$/i.test(value)) onChange(value.startsWith("#") ? value : `#${value}`);
              }}
              spellCheck={false}
              className="min-w-0 flex-1 rounded-md border border-border bg-bg px-2 py-1 font-mono text-[11px]"
              aria-label="Hex colour"
            />
            <span className="h-6 w-6 rounded-md border border-border" style={{ backgroundColor: colour }} />
          </div>
        </div>
      )}
    </div>
  );
};
