import { SweeperBot } from "./SweeperBot";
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

const resident = sprite([
  "..hhhhh.", ".hhhhhhh", ".hfffffh", ".hf#ff#f", "..fffff.", "...fff..",
  ".gggggg.", "fggggggf", "fggbbggf", ".gggggg.", "..b..b..", ".bb..bb.",
], { h: "#70432b", f: "#eeb27b", "#": "#28272b", g: "#679575", b: "#473730" });

function Cottage({ snow, interactive }: { snow: boolean; interactive: boolean }) {
  const house = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = house.current;
    if (!node || !interactive) return;
    // Scenery sits behind the main pane. Ignore clicks on launcher controls.
    function visit(event: MouseEvent) {
      if (!node || node.dataset.visit || event.defaultPrevented || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
      if (event.target instanceof Element && event.target.closest("button,a,input,label,textarea,select,[role=button],dialog,canvas")) return;
      const box = node.getBoundingClientRect();
      if (event.clientX >= box.left && event.clientX < box.right && event.clientY >= box.top && event.clientY < box.bottom)
        node.dataset.visit = "active";
    }
    window.addEventListener("click", visit);
    return () => window.removeEventListener("click", visit);
  }, [interactive]);
  return <div ref={house} className="weather-cottage" style={{ backgroundImage: snow ? darkOak : oak }}
    onAnimationEnd={event => { if (event.animationName === "cottage-visit") delete event.currentTarget.dataset.visit; }}>
    <span style={{ backgroundImage: resident }} />
  </div>;
}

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
      delete bot.dataset.lifted;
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
      const lifted = pointer >= box.left && pointer <= box.right;
      if (lifted) bot.dataset.lifted = "";
      const crossing = pointer + (lifted ? box.width : 0);
      const distance = (.81 + .15 * (crossing / innerWidth + .1) / 1.2 - timing.progress + 1) % 1;
      marker = bot.animate([], { duration: Math.max(10, distance * Number(timing.duration) / sweep.playbackRate) });
      marker.onfinish = () => {
        if (lifted || !atBlade()) track();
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

export function WeatherGround({ snow, kind, phase, pile, settings, pieces }: {
  snow: React.ReactNode; pieces: CSSProperties[]; kind: WeatherKind; phase: number; pile: React.RefObject<HTMLDivElement>; settings?: LauncherSettings;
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
    {house && <Cottage snow={kind === "snow"} interactive={settings?.weather_interactions ?? true} />}
    {settings?.weather_ground !== false && sweep && <SweepGround kind={kind} bot={bot} pieces={pieces} />}
    {settings?.weather_ground !== false && !sweep && <div className="weather-pile"
      ref={pile} onAnimationIteration={event => {
        if (event.target === event.currentTarget && (kind === "leaves" || kind === "petals")) {
          event.currentTarget.replaceChildren();
        }
      }}>{snow}</div>}
    {robot && <div className="weather-sweeper" ref={bot}>
      {kind === "snow" && settings?.weather_ground !== false && <span className="ploughed-snow" />}
      <SweeperBot kind={kind} />
    </div>}
  </div>;
}
