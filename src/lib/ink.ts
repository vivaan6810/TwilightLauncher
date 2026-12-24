import { flushSync } from "react-dom";

let origin: [number, number] | undefined;
document.addEventListener("click", event => {
  origin = event.detail ? [event.clientX, event.clientY] : undefined;
}, true);
document.addEventListener("keydown", () => { origin = undefined; }, true);

export function inkOrigin() {
  const rect = document.activeElement?.getBoundingClientRect();
  return origin ?? (rect?.width && document.activeElement !== document.body
    ? [rect.x + rect.width / 2, rect.y + rect.height / 2] : [innerWidth / 2, innerHeight / 2]);
}

export function revealTheme([x, y]: number[], apply: () => void) {
  if (!document.startViewTransition || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    apply();
    return;
  }
  const radius = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  const steps = 20;
  const frames = Array.from({length: steps}, (_, i) => {
    const t = i / (steps - 1);
    const points = Array.from({length: 96}, (_, j) => {
      const a = 2 * Math.PI * j / 96;
      const wave = .11 * Math.sin(5*a + t*4) + .07 * Math.cos(8*a - t*3) + .035 * Math.sin(13*a + t*6);
      const r = radius * t * (1.04 + (1-t) * wave);
      return `${x + Math.cos(a)*r}px ${y + Math.sin(a)*r}px`;
    });
    return {clipPath: `polygon(${points.join(",")})`};
  });
  const transition = document.startViewTransition(() => flushSync(apply));
  void transition.ready.then(() => document.documentElement.animate(frames, {
    duration: 1150, easing: "cubic-bezier(.3,.55,.2,1)", pseudoElement: "::view-transition-new(root)"
  })).catch(() => { /* A newer transition can skip this reveal. */ });
}
