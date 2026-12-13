import { SweepGround } from "./SweepGround";
import { trees, sprite } from "./SeasonalArt";
import type { LauncherSettings } from "../types/launcher";
import { useEffect, useRef, type CSSProperties } from "react";
import type { WeatherKind } from "./Weather";

// Original pixel cottage. Each colour is a single SVG path, including the
// small plank joints, roof shingles and the light behind the window bars.
const cottage = [
  "......................###.......",
  ".....................#sss#......",
  "......................#s#.......",
  ".............####.....#s#.......",
  "...........##rrrr##...#s#.......",
  ".........##rr#ww#rr###ss#.......",
  ".......##rr#wwttww#rr#####......",
  ".....##rr#wtwwggwwtw#rrrrr##....",
  "...##rr#wwwwwwggwwwwww#rr#rr##..",
  ".##rr#wtwwwtwwwwwwtwwwtw#rrrrr#.",
  "#rr#tttttttttttttttttttttt#####.",
  "###t#rrrrrrrrrrrrrrrrrrr#t#rrt#.",
  "..#t#wwwtwwwwwwtwwwwtwww#t#rrt#.",
  "..#t#wwwwww#####wwwwwwww#t#rrt#.",
  "..#t##gg#gg#twt#ww#gg#gg#t#rgt#.",
  "..#t##gg#gg#tgt#wt#gg#gg#t#rgt#.",
  "..#t########ttt#ww#######t#rrt#.",
  "..#t##gg#gg#twt#ww#gg#gg#t#rgt#.",
  "..#t#tttttt#twg#wwtttttt#t#rrt#.",
  "..#t#wwwwww#twt#wwwtwwww#t#rrt#.",
  "..#t#tttttt#ttt#tttttttt#t#rrt#.",
  "..#ss#sss#s#sss#ss#sss#sss#ss##.",
  "..########sssss################.",
];
const oak = sprite(cottage, {
  "#": "#35231c", r: "#84502e", t: "#aa7240", w: "#d6a762", s: "#89796b", g: "#ffdf85",
});
const darkOak = sprite(cottage, {
  "#": "#241c21", r: "#4c322a", t: "#724630", w: "#99623d", s: "#777884", g: "#ffc564",
}, '<path fill="#e2edf3" d="M22 0h3v1h-3zM13 3h4v1h2v1h2v1h5v1h2v1h2v1h1v1h-3V9h-2V8h-5V7h-2V6h-2V5h-4v1h-2v1H9v1H7v1H5v2H3v-1H1V9h2V8h2V7h2V6h2V5h2V4h2zM4 18h6v1H4zM18 18h6v1h-6zM0 22h4v-1h3v1h2v1H0zM24 22h4v-1h4v2h-8z"/>');

const tools: Record<WeatherKind, string> = {
  snow: "M25 9 Q25 16 32 18 L32 20 H25 Q21 16 22 10 Z",
  leaves: "M23 12 L31 14 M24 13 l-1 5 M26.5 13 l-1 5 M29 14 l-1 5 M31.5 14 l-1 5",
  petals: "M26 11 L28 12 L32 18 Q30 20 28 20 L26 16 L27 20 H23 Z",
  rain: "M21 16 H32 V19 H21 Z M22 20 H32",
};

// Watch the blade crossing on the animation timeline without capturing clicks.
function useSweeper(enabled: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!enabled || !ref.current) return;
    const bot = ref.current;
    const cycle = bot.parentElement!;
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let marker: Animation | undefined;
    let pointer: number | undefined;
    let scattered = false;
    function clear() {
      if (marker) { marker.onfinish = null; marker.cancel(); marker = undefined; }
      delete bot.dataset.wave;
    }
    function atBlade() {
      return pointer !== undefined && Math.abs(pointer - bot.getBoundingClientRect().right) <= 5;
    }
    function track() {
      clear();
      if (cycle.dataset.crash) {
        if (scattered && !atBlade()) cycle.dataset.crash = "repair";
        return;
      }
      if (pointer === undefined || reduced.matches) return;
      const sweep = bot.getAnimations().find(a => a instanceof CSSAnimation && a.animationName === "sweep");
      const timing = sweep?.effect?.getComputedTiming();
      if (!sweep || !timing || timing.progress == null || !sweep.playbackRate) return;
      const box = bot.getBoundingClientRect();
      const wave = pointer >= box.left && pointer <= box.right;
      if (wave) bot.dataset.wave = "";
      const crossing = pointer + (wave ? box.width : 0);
      const distance = (.81 + .15 * (crossing / innerWidth + .1) / 1.2 - timing.progress + 1) % 1;
      marker = bot.animate([], { duration: Math.max(10, distance * Number(timing.duration) / sweep.playbackRate) });
      marker.onfinish = () => {
        if (wave || !atBlade()) track();
        else cycle.dataset.crash = "scatter";
      };
    }
    function move(e: PointerEvent) {
      if (e.pointerType !== "mouse") return;
      if (pointer === undefined && e.clientY < innerHeight - 25) return;
      pointer = e.clientY < innerHeight - 25 ? undefined : e.clientX;
      track();
    }
    function leave() { pointer = undefined; track(); }
    function finish(e: AnimationEvent) {
      if (!(e.target instanceof Element) || !e.target.classList.contains("chassis")) return;
      if (e.animationName === "scatter-parts") {
        scattered = true;
        if (!atBlade()) cycle.dataset.crash = "repair";
      } else if (e.animationName === "repair-parts") {
        scattered = false;
        delete cycle.dataset.crash;
        track();
      }
    }
    function reset() { scattered = false; delete cycle.dataset.crash; leave(); }
    window.addEventListener("pointermove", move, { passive: true });
    document.documentElement.addEventListener("pointerleave", leave);
    window.addEventListener("blur", leave);
    window.addEventListener("resize", track);
    reduced.addEventListener("change", reset);
    bot.addEventListener("animationend", finish);
    return () => {
      reset();
      window.removeEventListener("pointermove", move);
      document.documentElement.removeEventListener("pointerleave", leave);
      window.removeEventListener("blur", leave);
      window.removeEventListener("resize", track);
      reduced.removeEventListener("change", reset);
      bot.removeEventListener("animationend", finish);
    };
  }, [enabled]);
  return ref;
}

export function WeatherGround({ kind, phase, pile, settings, pieces }: {
  pieces: CSSProperties[]; kind: WeatherKind; phase: number; pile: React.RefObject<HTMLDivElement>; settings?: LauncherSettings;
}) {
  const robot = settings?.weather_robot ?? true;
  const bot = useSweeper(robot && (settings?.weather_interactions ?? true));
  const sweep = robot && kind !== "snow" && (kind === "rain" || settings?.weather_particles !== false);
  const tree = settings?.weather_tree ?? true;
  const house = settings?.weather_cottage ?? true;
  return <div className="weather-cycle" data-tree={tree || undefined} data-idle={!robot || undefined}
    style={{ "--phase": phase + "s" } as CSSProperties}>
    {tree && <div className="weather-tree" style={{ backgroundImage: trees[kind] }}
      data-bloom={(kind === "petals" && settings?.weather_particles !== false) || undefined} />}
    {house && <div className="weather-cottage" style={{ backgroundImage: kind === "snow" ? darkOak : oak }} />}
    {settings?.weather_ground !== false && sweep && <SweepGround kind={kind} bot={bot} pieces={pieces} />}
    {settings?.weather_ground !== false && !sweep && <div className="weather-pile"
      ref={pile} onAnimationIteration={event => {
        if (event.target === event.currentTarget && (kind === "leaves" || kind === "petals")) {
          event.currentTarget.replaceChildren();
        }
      }} />}
    {robot && <div className="weather-sweeper" ref={bot}>
      {kind === "snow" && settings?.weather_ground !== false && <span className="ploughed-snow" />}
      <svg width="40" height="25" viewBox="0 0 32 20" focusable="false">
        <path className="chassis" d="M5 8H18Q21 8 21 11V12H24L27 15L26 16L23 14H21Q21 16 18 16H5Q2 16 2 13V11Q2 8 5 8Z" fill="var(--tw-accent)" fillOpacity=".85" stroke="currentColor" strokeOpacity=".55" />
        <circle className="wheel back" cx="6" cy="16.5" r="3" />
        <circle className="wheel front" cx="17" cy="16.5" r="3" />
        <path className="hubs" d="M5 16.5h2m9 0h2M5 11h3m-3 2h3" stroke="currentColor" strokeWidth="1.4" />
        <path className="tool" d={tools[kind]} fill={kind === "leaves" ? "none" : "currentColor"} stroke="currentColor" strokeWidth={kind === "leaves" ? 1.4 : .6} />
        <path className="arm rear" d="M4 10 L1 12 L-1 15 M-3 14 L-1 15 L0 17" />
        <path className="arm forward" d="M19 10 L22 12 L24 15 M22 16 L24 15 L25 13" />
      </svg>
    </div>}
  </div>;
}
