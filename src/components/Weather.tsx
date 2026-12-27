import type { LauncherSettings } from "../types/launcher";
import { landscape, texture } from "./SeasonalArt";
import { WeatherGround } from "./WeatherGround";
import { useEffect, useRef, useMemo, useState, type CSSProperties } from "react";

export const kinds = ["snow", "petals", "rain", "leaves"] as const;
export type WeatherKind = (typeof kinds)[number];
export type Hemisphere = "north" | "south";

/** Seasonal effect per month, January first, as seen from the northern hemisphere. */
const NORTHERN_MONTHS: readonly WeatherKind[] = [
  "snow", "snow", "petals", "petals", "petals", "rain",
  "rain", "rain", "leaves", "leaves", "leaves", "snow",
];

const SOUTHERN_PREFIXES = ["Australia/", "Antarctica/", "America/Argentina/"];

/**
 * Time zones that sit in the southern hemisphere. A zone is not a latitude, so
 * this is an approximation: zones that straddle the equator (Nairobi,
 * Singapore, Quito) are deliberately omitted and fall back to northern seasons.
 */
const SOUTHERN_ZONES = new Set([
  "Africa/Blantyre", "Africa/Brazzaville", "Africa/Bujumbura", "Africa/Dar_es_Salaam", "Africa/Gaborone",
  "Africa/Harare", "Africa/Johannesburg", "Africa/Kigali", "Africa/Kinshasa",
  "Africa/Lilongwe", "Africa/Luanda", "Africa/Lubumbashi", "Africa/Lusaka",
  "Africa/Maputo", "Africa/Maseru", "Africa/Mbabane", "Africa/Windhoek",
  "America/Araguaina", "America/Asuncion", "America/Bahia", "America/Belem",
  "America/Campo_Grande", "America/Cuiaba", "America/Eirunepe", "America/Fortaleza",
  "America/Guayaquil", "America/La_Paz", "America/Lima", "America/Maceio",
  "America/Manaus", "America/Montevideo", "America/Noronha", "America/Porto_Velho",
  "America/Punta_Arenas", "America/Recife", "America/Rio_Branco", "America/Santarem",
  "America/Santiago", "America/Sao_Paulo",
  "Asia/Dili", "Asia/Jakarta", "Asia/Jayapura", "Asia/Makassar", "Asia/Pontianak",
  "Atlantic/South_Georgia", "Atlantic/St_Helena", "Atlantic/Stanley",
  "Indian/Antananarivo", "Indian/Chagos", "Indian/Comoro", "Indian/Christmas", "Indian/Cocos",
  "Indian/Kerguelen", "Indian/Mahe", "Indian/Mayotte", "Indian/Mauritius", "Indian/Reunion",
  "Pacific/Apia", "Pacific/Auckland", "Pacific/Bougainville", "Pacific/Chatham",
  "Pacific/Easter", "Pacific/Efate", "Pacific/Enderbury", "Pacific/Fakaofo", "Pacific/Fiji",
  "Pacific/Funafuti", "Pacific/Galapagos", "Pacific/Gambier", "Pacific/Guadalcanal",
  "Pacific/Kanton", "Pacific/Marquesas", "Pacific/Nauru", "Pacific/Niue", "Pacific/Norfolk",
  "Pacific/Noumea", "Pacific/Pago_Pago", "Pacific/Pitcairn", "Pacific/Port_Moresby",
  "Pacific/Rarotonga", "Pacific/Tahiti", "Pacific/Tongatapu", "Pacific/Wallis",
]);

function resolvedTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "";
  } catch {
    return "";
  }
}

/** Which half of the globe the launcher is running in, guessed from the time zone. */
export function hemisphereOf(timeZone: string = resolvedTimeZone()): Hemisphere {
  if (!timeZone) return "north";
  if (SOUTHERN_PREFIXES.some(prefix => timeZone.startsWith(prefix))) return "south";
  return SOUTHERN_ZONES.has(timeZone) ? "south" : "north";
}

/**
 * Seasons run six months apart in the two hemispheres, so the southern
 * calendar is the northern one shifted by half a year. Callers pass the local
 * Date, so the month is the user's month, not UTC's.
 */
export function seasonFor(date: Date, hemisphere: Hemisphere = hemisphereOf()): WeatherKind {
  const month = (date.getMonth() + (hemisphere === "south" ? 6 : 0)) % 12;
  return NORTHERN_MONTHS[month];
}

/** `?weather=rain` pins one effect for previewing; unknown values are ignored. */
export function weatherKind(date: Date, search = typeof window === "undefined" ? "" : window.location.search): WeatherKind {
  const requested = new URLSearchParams(search).get("weather");
  if (kinds.includes(requested as WeatherKind)) return requested as WeatherKind;
  return seasonFor(date);
}

type RainDrop = {
  id: number;
  kind: "rain";
  left: number;
  delay: number;
  duration: number;
  row: "front" | "back";
};

type Snowflake = {
  id: number;
  kind: "snow";
  left: number;
  size: number;
  speed: number;
  delay: number;
  driftIn: number;
  driftOut: number;
  opacity: number;
};

type Particle = RainDrop | Snowflake;

/** Two decimals is plenty for a decorative offset, and keeps the DOM small. */
const round = (value: number) => Math.round(value * 100) / 100;

// Deterministic per day, so the layout stays stable across renders but varies
// from one day to the next.
function seeded(day: number) {
  return () => {
    day = (day + 0x6d2b79f5) | 0;
    let t = Math.imul(day ^ (day >>> 15), 1 | day);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// A few broad drifts, smaller ridges and a dusting of fine texture.
// Compute the outline once per day. CSS grows it with the existing pile clock.
function snowRidge(random: () => number) {
  function noise(count: number) {
    const heights = Array.from({ length: count + 1 }, random);
    return (x: number) => {
      const i = Math.min(count - 1, Math.floor(x * count));
      const t = x * count - i;
      return heights[i] + (heights[i + 1] - heights[i]) * t * t * (3 - 2 * t);
    };
  }
  const drift = noise(14), ripple = noise(43), dust = noise(160);
  // Settle steep slopes by transferring loose snow into the adjacent trough.
  const depths = Float32Array.from({ length: 321 }, (_, i) => {
    const x = i / 320;
    return 22 + drift(x) * 56 + ripple(x) * 17 + dust(x) * 5;
  });
  for (let i = 1; i < depths.length; i++) {
    const slope = depths[i] - depths[i - 1];
    const spill = Math.sign(slope) * Math.max(0, Math.abs(slope) - 4) / 2;
    depths[i] -= spill;
    depths[i - 1] += spill;
  }
  const edge = Array.from(depths, (depth, i) => {
    const x = i / 320;
    return `${round(x * 100)}% ${round(100 - depth)}%`;
  });
  return `polygon(0 100%, ${edge.join(",")}, 100% 100%)`;
}

/**
 * Port of Aaron Rickard's make-it-rain generator: walk across the screen in
 * random 2–5% steps, giving every drop its own lateral position and a
 * sub-second loop (0.5xx s) so the rain reads as fast streaks.
 */
function drops(random: () => number, limit: number, row: RainDrop["row"]): RainDrop[] {
  const out: RainDrop[] = [];
  let increment = 0;
  while (increment < 100 && out.length < limit) {
    const hundo = Math.floor(random() * 98) + 1; // 1–98
    const fiver = Math.floor(random() * 4) + 2; // 2–5
    increment += fiver;
    out.push({
      id: out.length,
      kind: "rain",
      left: increment,
      delay: hundo / 100,
      duration: 0.5 + hundo / 1000,
      row,
    });
  }
  return out;
}

const lowMemory = ((navigator as Navigator & { deviceMemory?: number }).deviceMemory ?? 8) <= 4;

function particles(kind: WeatherKind, day: number): Particle[] {
  const random = seeded(day);
  const between = (min: number, max: number) => min + random() * (max - min);

  if (kind === "rain") {
    // Same two-layer structure as the original: a full front row and a dimmer,
    // slightly higher back row for depth.
    const fronts = drops(random, lowMemory ? 15 : 26, "front");
    const backs = drops(random, lowMemory ? 10 : 22, "back");
    return [...fronts, ...backs.map(drop => ({ ...drop, id: drop.id + fronts.length }))];
  }

  if (kind !== "snow") return [];

  return Array.from({ length: lowMemory ? 20 : 34 }, (_, id) => ({
    id,
    kind: "snow" as const,
    left: between(0, 100),
    size: between(2.5, 6.5) * between(0.7, 1.6),
    speed: between(9, 20),
    delay: -between(0, 20),
    driftIn: between(-6, 6),
    driftOut: between(-10, 10),
    opacity: between(0.25, 0.7),
  }));
}

const LAYER = "weather pointer-events-none absolute inset-0 -z-10 overflow-hidden select-none";

/**
 * Purely decorative seasonal weather behind the launcher UI. The season comes
 * from the user's own clock and time zone, motion is disabled for users who
 * ask for reduced motion, and the layer never receives pointer events or
 * keyboard focus.
 */
/** Milliseconds until the next local midnight, so the season can roll over. */
function untilMidnight(now: Date): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 1);
  return Math.max(1_000, next.getTime() - now.getTime());
}

// Airborne and settled pieces share one silhouette and palette.
function foliage(spring: boolean, day: number) {
  const random = seeded(day);
  const range = (a: number, b: number) => round(a + random() * (b - a));
  const colors = spring ? ["#ffcedb", "#ffacc0", "#ee8fae", "#ffdce7"] : ["#ce6027", "#e89b32", "#bd4921", "#efb750"];
  const art = colors.map(fill => texture(20, 14, spring
    ? `<path fill="${fill}" d="M1 8Q8 -3 19 2L16 6L19 9Q11 18 1 8"/><path fill="#fff6" d="M2 8Q9 1 15 3Z"/>`
    : `<path fill="${fill}" d="M3 8L2 4L6 5L5 1L11 4L13 1L20 6L14 12L11 10L6 14L6 11L2 12Z"/><path stroke="#813817" fill="none" d="M0 9L17 6M8 8L6 4M11 7L14 10"/>`));
  return Array.from({ length: lowMemory ? 14 : spring ? 26 : 21 }, (_, id) => {
    const duration = spring ? range(10, 18) : range(7, 14);
    return {
      "--art": art[id % art.length],
      "--size": range(spring ? 9 : 17, spring ? 15 : 26) + "px",
      "--fall": duration + "s",
      "--delay": -range(0, duration) + "s",
      "--x": range(2, 98) + "%",
      "--drift": range(-12, 12) + "vw",
      "--sway": range(9, spring ? 28 : 45) + "px",
      "--turn": range(1.4, 4) + "s",
      "--tilt": range(-28, 28) + "deg",
    } as CSSProperties;
  });
}

// Only touch the DOM at impact. The empty pile container owns the resting
// copies, so no React render or per-frame layout read is needed.
function land(track: HTMLElement, pile: HTMLDivElement | null) {
  const x = track.style.getPropertyValue("--x");
  track.style.setProperty("--x", round(2 + Math.random() * 96) + "%");
  if (!pile) return;
  const piece = document.createElement("i");
  piece.className = "resting-foliage";
  for (const prop of ["--art", "--size", "--tilt"]) {
    piece.style.setProperty(prop, track.style.getPropertyValue(prop));
  }
  piece.style.left = x;
  // Stack only on nearby pieces. Limit the depth and total retained nodes.
  let depth = 0;
  const position = parseFloat(track.style.getPropertyValue("--x"));
  const size = parseFloat(track.style.getPropertyValue("--size"));
  const radius = 75 * size / innerWidth;
  for (const other of pile.children) {
    if (Math.abs(parseFloat((other as HTMLElement).style.left) - position) < radius) depth++;
  }
  piece.style.bottom = track.style.getPropertyValue("--lift") || "0px";
  track.style.setProperty("--lift", round(size * Math.min(depth * .21, 1.1)) + "px");
  if (pile.childElementCount >= 420) pile.firstElementChild?.remove();
  pile.append(piece);
}

export function Weather({ date, settings }: { date?: Date; settings?: LauncherSettings }) {
  const [today, setToday] = useState(() => date ?? new Date());

  // A launcher can stay open for days: re-render just after local midnight so
  // the month, the season and the daily seed all move on with the calendar.
  useEffect(() => {
    if (date) {
      setToday(date);
      return;
    }
    const timer = setTimeout(() => setToday(new Date()), untilMidnight(today));
    return () => clearTimeout(timer);
  }, [date, today]);

  const kind = weatherKind(today);
  // Local calendar day, so the seed flips at the user's midnight rather than UTC's.
  const day = Math.floor(Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()) / 86_400_000);
  const items = useMemo(() => particles(kind, day), [kind, day]);

  const cycle = `${kind}-${day}`;
  const [mount] = useState(Date.now);
  const seasonal = settings?.theme === "seasonal" &&
    !(settings.custom_background_enabled ?? Boolean(settings.background_image));
  const terrain = useMemo(() => seasonal ? landscape(kind) : undefined, [seasonal, kind]);
  const pile = useRef<HTMLDivElement>(null);
  const pieces = useMemo(() => kind === "leaves" || kind === "petals"
    ? foliage(kind === "petals", day) : [], [kind, day]);
  const snow = useMemo(() => {
    if (kind !== "snow") return null;
    const random = seeded(day ^ 0x51a7);
    return [0, 1, 2].map(layer =>
      <div key={layer} className="snow-drift" style={{ clipPath: snowRidge(random) }} />);
  }, [kind, day]);
  const phase = round(-260 * seeded(day ^ mount)());
  return (
    <div aria-hidden="true" data-kind={kind} className={LAYER}>
      {terrain && <div className="season-land" style={{ "--terrain": terrain } as CSSProperties} />}
      {settings?.weather_particles === false ? null : pieces.length ? (
        pieces.map((style, id) => <span key={cycle + id} className="foliage" style={style}
          onAnimationIteration={event => {
            if (event.target === event.currentTarget) land(event.currentTarget, pile.current);
          }}><i /></span>)
      ) : items.map(item => {
        switch (item.kind) {
          case "rain":
            return (
              <div key={item.id} className="rain-drop" data-row={item.row} style={{
                "--left": round(item.left) + "%",
                "--dur": round(item.duration) + "s",
                "--delay": round(item.delay) + "s",
              } as CSSProperties}>
                <div className="rain-stem" />
                <div className="rain-splat" />
                {item.row === "front" && settings?.weather_ground !== false && <i className="impact-ring" />}
              </div>
            );
          case "snow":
            return (
              <span key={item.id} className="weather-particle" style={{
                "--left": round(item.left) + "vw",
                "--size": round(item.size) + "px",
                "--speed": round(item.speed) + "s",
                "--delay": round(item.delay) + "s",
                "--drift-in": round(item.driftIn) + "vw",
                "--drift-out": round(item.driftOut) + "vw",
                "--opacity": String(round(item.opacity)),
              } as CSSProperties} />
            );
        }
      })}
      <WeatherGround snow={snow} pieces={pieces} key={cycle} kind={kind} phase={phase} pile={pile} settings={settings} />
    </div>
  );
}
