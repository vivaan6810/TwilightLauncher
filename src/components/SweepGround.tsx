import { useEffect, useRef, type CSSProperties, type RefObject } from "react";
import type { WeatherKind } from "./Weather";

type Sprite = { img: HTMLImageElement; size: number };
type Piece = {
  sprite: Sprite;
  size: number;
  r: number;
  origin: number;
  born: number;
  angle: number;
  spin: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  ox: number;
  oy: number;
  noise: number;
  live: boolean;
  kicked: boolean;
  next: number;
};
type Props = { kind: WeatherKind; bot: RefObject<HTMLDivElement>; pieces: CSSProperties[] };
const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(v, b));

// Only the bottom strip needs repainting. The CSS sweep is the single clock,
// including the launcher's negative phase offset and pauses during repairs.
export function SweepGround({ kind, bot, pieces }: Props) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!ref.current || !bot.current) return;
    const canvas = ref.current;
    const robot = bot.current;
    const context = canvas.getContext("2d");
    if (!context) return;
    const ctx = context;
    let width = 0,
      columns = 0,
      grid = new Int32Array(0),
      seed = 0,
      items: Piece[] = [];
    let last = -1,
      settleUntil = 0,
      prevBlade = 0,
      frame = 0,
      timer = 0;
    const random = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 4294967296;
    let dirty = false;
    const atlas = pieces.map((style) => {
      const props = style as Record<string, string>;
      const img = new Image();
      img.onload = () => {
        dirty = true;
      };
      img.src = props["--art"].slice(5, -2);
      return { img, size: parseFloat(props["--size"]) };
    });
    function rebuild(t: number, x: number) {
      seed = kind === "petals" ? 114 : 975;
      items = [];
      const soft = kind === "petals",
        n = Math.min(410, Math.round(width / (soft ? 3.5 : 5.4)));
      for (let i = 0; i < n; i++) {
        const sprite = atlas[i % atlas.length],
          size = sprite.size,
          r = size * (soft ? 0.253 : 0.268);
        const origin = random() * width,
          born = 203 * random(),
          angle = (random() - 0.5) * 1.5;
        items.push({
          sprite,
          size,
          r,
          origin,
          born,
          angle,
          spin: 0,
          x: origin,
          y: r,
          vx: 0,
          vy: 0,
          live: false,
          kicked: false,
          next: -1,
          ox: 0,
          oy: 0,
          noise: random(),
        });
      }
      const active = items.filter((a) => a.born < t);
      let area = 0;
      for (const a of active) {
        a.live = true;
        if (a.origin < x + a.r) {
          area += Math.PI * a.r * a.r;
          const span = Math.sqrt(area * 3.5);
          a.x = x + a.r + random() * span;
          a.y = a.r + random() * Math.max(1, span - (a.x - x)) * 0.66;
        } else a.y += random() * a.r * 1.8;
      }
      for (let s = 0; s < 36; s++) step(x, 1 / 80, 0);
    }
    function step(edge: number, dt: number, speed: number) {
      const soft = kind === "petals",
        gravity = soft ? 365 : 710;
      for (const a of items) {
        if (!a.live) continue;
        a.ox = a.x;
        a.oy = a.y;
        a.vy -= gravity * dt;
        a.x += a.vx * dt;
        a.y += a.vy * dt;
      }
      // Resolve overlapping neighbours in 16px cells, larger than the widest collision diameter.
      for (let pass = 0; pass < 4; pass++) {
        grid.fill(-1);
        for (let index = 0; index < items.length; index++) {
          const a = items[index];
          if (!a.live) continue;
          a.x = Math.max(edge + a.r, a.x);
          a.y = Math.max(a.r, a.y);
          const u = Math.floor(a.x / 16) + 1,
            v = Math.floor(a.y / 16) + 1;
          if (u >= columns - 1 || v >= 39) continue;
          for (let j = v - 1; j <= v + 1; j++)
            for (let i = u - 1; i <= u + 1; i++) {
              for (let id = grid[j * columns + i]; id >= 0; id = items[id].next) {
                const b = items[id];
                const dx = a.x - b.x,
                  dy = a.y - b.y,
                  rr = a.r + b.r,
                  dd = dx * dx + dy * dy;
                if (dd >= rr * rr || dd === 0) continue;
                const f = 0.49 * (rr / Math.sqrt(dd) - 1);
                a.x += dx * f;
                a.y += dy * f;
                b.x -= dx * f;
                b.y -= dy * f;
              }
            }
          const key = v * columns + u;
          a.next = grid[key];
          grid[key] = index;
        }
      }
      for (const a of items) {
        if (!a.live) continue;
        a.x = Math.max(edge + a.r, a.x);
        a.y = Math.max(a.r, a.y);
        const slide = a.x - a.ox,
          rise = a.y - a.oy;
        a.vx = clamp((slide / dt) * (a.y < a.r + 0.35 ? 0.61 : 0.92), -125, 160);
        a.vy = clamp((rise / dt) * 0.94, -230, 145);
        if (
          a.x - edge < a.r + 1 &&
          speed > 0 &&
          a.ox - edge > a.r - 0.8 &&
          a.y < a.r * 2 &&
          a.noise > 0.66 &&
          !a.kicked
        ) {
          a.vy = (soft ? 66 : 92) + a.noise * 58;
          a.vx = speed + 20;
          a.kicked = true;
          a.spin = (a.noise - 0.5) * 12;
        }
        a.angle += a.spin * dt - slide * 0.045 + rise * 0.017;
        a.spin *= 0.93;
        if (a.y <= a.r + 0.1 && Math.abs(a.vx) < 2) a.angle += Math.sin(-2 * a.angle) * 0.04;
      }
    }
    function foliage(t: number, edge: number, jump: boolean) {
      if (jump) {
        rebuild(t, edge);
        settleUntil = t + 0.48;
      } else if (t > last) {
        // A late sprite can repaint a paused frame without advancing physics.
        for (const a of items)
          if (!a.live && a.born <= t) {
            a.live = true;
            a.y += a.r * 2;
            settleUntil = t + 0.48;
          }
        const n = Math.min(12, Math.max(1, Math.ceil((t - last) * 65)));
        for (let i = 1; i <= n; i++)
          step(
            prevBlade + ((edge - prevBlade) * i) / n,
            Math.min(1 / 48, (t - last) / n),
            (edge - prevBlade) / (t - last),
          );
      }
      const soft = kind === "petals",
        q = Math.sqrt(clamp(edge / width, 0, 1));
      const span = Math.min(width * 0.41, soft ? 310 : 385) * q;
      for (const a of items) {
        if (!a.live || a.x - a.size > width || !a.sprite.img.naturalWidth) continue;
        // Spread the compressed layers forward, keeping the first row on the brush.
        const d = Math.max(0, a.x - edge - a.r);
        const base = soft ? 2.4 : 2.6;
        const spread = span * 0.43 * (1 - Math.exp(-d / (soft ? 48 : 73)));
        const f = clamp((d + spread) / Math.max(1, span), 0, 1);
        const cap = base + 11 * q * (1 - f) ** 2;
        const x = a.x + spread * clamp((a.y - a.r) / 10, 0, 1);
        const y = 2 + cap * Math.tanh(Math.max(0, a.y * 0.67 - 2) / cap);
        ctx.save();
        ctx.translate(x, y);
        ctx.rotate(Math.sin(a.angle) * 0.69);
        ctx.drawImage(a.sprite.img, -a.size * 0.5, -a.size * 0.35, a.size, a.size * 0.7);
        ctx.restore();
      }
    }
    let depths = new Float32Array(0);
    function rain(t: number, x: number) {
      const fill = 6.5 * Math.min(t / 202.8, 1),
        p = clamp(x / width, 0, 1),
        wave = Math.sqrt(p);
      const run = 50 + wave * Math.min(330, width * 0.36),
        // A quadratic wave has area h * run / 3. Excess spills off the edge.
        h = Math.min(13, 3 * fill * Math.max(0, x) / run);
      if (x >= width || !fill) return;
      function height(d: number) {
        const f = clamp(d / run, 0, 1);
        return (
          fill +
          h * (1 - f) ** 2 * (1 + 0.035 * Math.sin(d * 0.11 - t * 4)) +
          0.33 * Math.sin((d + x) * 0.045 + t * 2) +
          0.2 * Math.sin(d * 0.11 - t * 4)
        );
      }
      const start = Math.max(x, 0);
      const samples = Math.ceil((width - start) / 2) + 1;
      if (depths.length < samples) depths = new Float32Array(samples);
      for (let i = 0; i < samples; i++) depths[i] = height(start + i * 2 - x);
      function surface() {
        for (let i = 0; i < samples; i++) ctx.lineTo(start + i * 2, depths[i]);
      }
      ctx.beginPath();
      ctx.moveTo(start, 0);
      if (x > 0) ctx.bezierCurveTo(start + 2, 4, start - 2, height(0) - 3, start, height(0));
      surface();
      ctx.lineTo(width, 0);
      ctx.closePath();
      const grad = ctx.createLinearGradient(0, 0, 0, fill + h);
      grad.addColorStop(0, "#4686ae88");
      grad.addColorStop(0.67, "#88d2e099");
      grad.addColorStop(1, "#e5fcfff0");
      ctx.fillStyle = grad;
      ctx.fill();
      ctx.beginPath();
      surface();
      ctx.strokeStyle = "rgba(197,240,255,.72)";
      ctx.lineWidth = 1.2;
      ctx.stroke();
      if (x <= 0) return;
      for (let i = 0; i < 14; i++) {
        const f = (t * (1.4 + (i % 5) * 0.13) + i * 0.618) % 1;
        const d = (0.08 + (i % 6) * 0.02) * run + f * (18 + (i % 8) * 4);
        const y = height(d) + 4 * f * (1 - f) * wave * (1.3 + (i % 8) * 0.8);
        ctx.fillStyle = "rgba(210,250,255," + 0.8 * (1 - f) + ")";
        ctx.beginPath();
        ctx.ellipse(x + d, y, 0.7 + (i % 3) * 0.4, 1 + (i % 3) * 0.52, -0.55, 0, Math.PI * 2);
        ctx.fill();
      }
      for (let i = 0; i < 6; i++) {
        const d = ((t * 0.9 + i * 0.39) % 1) * run * 0.8;
        ctx.strokeStyle = "rgba(219,250,255,.48)";
        ctx.beginPath();
        ctx.moveTo(x + d, height(d) - 2 - (i % 3));
        ctx.lineTo(x + d + 7, height(d + 7) - 2 - (i % 3));
        ctx.stroke();
      }
    }
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    function stop() {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    }
    function start() {
      stop();
      if (
        document.hidden ||
        reduced.matches ||
        document.documentElement.matches("[data-game-mode],[data-window-hidden]")
      )
        return;
      width = canvas.clientWidth;
      if (!width) return;
      const scale = Math.min(devicePixelRatio, 2);
      canvas.width = width * scale;
      canvas.height = 64 * scale;
      ctx.setTransform(scale, 0, 0, -scale, 0, canvas.height);
      columns = Math.ceil(width / 16) + 36;
      grid = new Int32Array(columns * 40);
      last = -1;
      frame = requestAnimationFrame(draw);
    }
    function draw() {
      const sweep = robot
        .getAnimations()
        .find((a) => a instanceof CSSAnimation && a.animationName === "sweep");
      const progress = sweep?.effect?.getComputedTiming().progress;
      if (progress == null) {
        timer = window.setTimeout(draw, 250);
        return;
      }
      // Match @keyframes sweep (81% to 96%, from -10vw to 110vw).
      const t = progress * 260;
      const edge = width * (1.2 * clamp((progress - 0.81) / 0.15, 0, 1) - 0.1) - 2;
      const sweeping = edge >= -40 && edge <= width;
      if (dirty || t !== last) {
        const jump = last < 0 || t < last || t - last > 2.5;
        // Keep the settled strip until a new piece lands or the brush approaches.
        const settled =
          kind !== "rain" &&
          !jump &&
          !dirty &&
          edge < -40 &&
          t > settleUntil &&
          !items.some((a) => !a.live && a.born <= t);
        const offscreen = edge > width + 64;
        if (!settled && (!offscreen || prevBlade <= width + 64)) {
          ctx.clearRect(0, 0, width, 64);
          if (!offscreen) {
            if (kind === "rain") rain(t, edge);
            else if (atlas.length) foliage(t, edge, jump);
          }
        }
        dirty = false;
        prevBlade = edge;
        last = t;
      }
      // Slow accumulation does not need a full refresh-rate simulation.
      if (sweeping && sweep?.playState === "running") frame = requestAnimationFrame(draw);
      else timer = window.setTimeout(draw, 120);
    }
    const observer = new MutationObserver(start);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-game-mode", "data-window-hidden"],
    });
    reduced.addEventListener("change", start);
    window.addEventListener("resize", start);
    document.addEventListener("visibilitychange", start);
    start();
    return () => {
      stop();
      observer.disconnect();
      reduced.removeEventListener("change", start);
      window.removeEventListener("resize", start);
      document.removeEventListener("visibilitychange", start);
    };
  }, [kind, bot, pieces]);
  return <canvas ref={ref} className="weather-sweep-ground absolute inset-x-0 bottom-0 h-16 w-full" />;
}
