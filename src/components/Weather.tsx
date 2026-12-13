import type { LauncherSettings } from "../types/launcher";
import { landscape, texture } from "./SeasonalArt";
import { WeatherGround } from "./WeatherGround";
import { useEffect, useMemo, useState, type CSSProperties } from "react";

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

// Petal look adapted from jquery-sakura by Timo Schäfer (MIT, © 2014):
// https://github.com/sonht1109/sakura-petal-falling-css — the fall mechanic
// here is ours. Every adapted effect is credited in CREDITS.md.
const TUMBLE_AXES = [[1, 0.15], [1, 0.45], [0.8, 1], [1, -0.35]] as const;

type RainDrop = {
  id: number;
  kind: "rain";
  left: number;
  delay: number;
  duration: number;
  row: "front" | "back";
};

type Petal = {
  id: number;
  kind: "petal";
  left: number;
  size: number;
  fall: number;
  fallDelay: number;
  drift: number;
  float: number;
  floatTime: number;
  floatDelay: number;
  spinTime: number;
  tilt: number;
  axisX: number;
  axisY: number;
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

/** The leaf styles are driven by nth-of-type, so a count is all a leaf needs. */
type Leaf = { id: number; kind: "leaves" };

type Particle = RainDrop | Petal | Snowflake | Leaf;

const LEAF_COUNT = 15;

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

function particles(kind: WeatherKind, day: number): Particle[] {
  const random = seeded(day);
  const between = (min: number, max: number) => min + random() * (max - min);

  if (kind === "rain") {
    // Same two-layer structure as the original: a full front row and a dimmer,
    // slightly higher back row for depth.
    const fronts = drops(random, 26, "front");
    const backs = drops(random, 22, "back");
    return [...fronts, ...backs.map(drop => ({ ...drop, id: drop.id + fronts.length }))];
  }

  if (kind === "leaves") {
    return Array.from({ length: LEAF_COUNT }, (_, id) => ({ id, kind: "leaves" as const }));
  }

  if (kind === "petals") {
    // Every petal gets its own slow fall, side-to-side flutter and tumble speed,
    // so the field never falls into step the way a shared keyframe set does.
    return Array.from({ length: 22 }, (_, id) => {
      const fall = between(9, 17);
      const [axisX, axisY] = TUMBLE_AXES[Math.floor(random() * TUMBLE_AXES.length)];
      return {
        id,
        kind: "petal" as const,
        left: between(0, 100),
        size: between(8, 15),
        fall,
        fallDelay: -between(0, fall),
        drift: between(-20, 20),
        float: between(4, 14),
        floatTime: between(2.4, 5.2),
        floatDelay: -between(0, 5),
        spinTime: between(4.5, 11),
        tilt: between(-35, 35),
        axisX,
        axisY,
      };
    });
  }

  return Array.from({ length: 34 }, (_, id) => ({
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

// A single repeating tile reveals individual pieces from the ground up.
function settled(kind: WeatherKind, day: number) {
  if (kind !== "petals" && kind !== "leaves") return;
  const random = seeded(day);
  const between = (min: number, max: number) => round(min + random() * (max - min));
  const spring = kind === "petals";
  const colors = spring ? ["#ffcedb", "#ffacc0", "#ee8fae", "#ffdce7"] : ["#a74e23", "#d88a30", "#bb652c", "#dea74b"];
  const height = spring ? 14 : 44;
  const shape = spring ? "M-4 0Q-1-5 4-2L3 0L4 1Q0 4-4 0" : "M-8 0L-5-2L-6-4L0-3L2-5L8 0L3 4L1 3L-4 5L-4 2Z";
  const pieces = Array.from({ length: spring ? 98 : 86 }, (_, i) => {
    const x = between(0, 384);
    const y = round(height * (1 - random() ** 2 * .88));
    const transform = `translate(${x} ${y}) rotate(${between(-60, 60)}) scale(${between(.65, 1.15)})`;
    return `<g transform="${transform}"><path d="${shape}" fill="${colors[i % 4]}"/>${spring ? "" : '<path d="M-9 0H6" stroke="#794422" stroke-width=".8"/>'}</g>`;
  });
  return texture(384, height, pieces.join(""));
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
  const scatter = useMemo(() => settled(kind, day), [kind, day]);
  const phase = round(-260 * seeded(day ^ mount)());
  return (
    <div aria-hidden="true" data-kind={kind} className={LAYER}>
      {terrain && <div className="season-land" style={{ "--terrain": terrain } as CSSProperties} />}
      {settings?.weather_particles === false ? null : kind === "leaves" ? (
        <div className="leaves">{items.map(item => <i key={item.id} />)}</div>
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
              </div>
            );
          case "petal":
            return (
              <span key={item.id} className="petal" style={{
                left: round(item.left) + "vw",
                "--size": round(item.size) + "px",
                "--fall": round(item.fall) + "s",
                "--fall-delay": round(item.fallDelay) + "s",
                "--drift": round(item.drift) + "vw",
              } as CSSProperties}>
                <i style={{
                  "--float": round(item.float) + "px",
                  "--float-time": round(item.floatTime) + "s",
                  "--float-delay": round(item.floatDelay) + "s",
                  "--spin-time": round(item.spinTime) + "s",
                  "--tilt": round(item.tilt) + "deg",
                  "--axis-x": String(item.axisX),
                  "--axis-y": String(item.axisY),
                } as CSSProperties} />
              </span>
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
          default:
            return null; // Leaves were rendered above and carry no per-item styles.
        }
      })}
      <WeatherGround key={cycle} kind={kind} phase={phase} scatter={scatter} settings={settings} />
    </div>
  );
}
