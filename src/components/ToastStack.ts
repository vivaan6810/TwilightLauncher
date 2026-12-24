import { runAction, type Action, type Tone } from "../lib/notifications";
// The container handles layout. Its children animate independently of the toast surfaces.
export class ToastStack extends HTMLElement {
  private readonly motionPreference = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly cleanups = new Map<HTMLElement, () => void>();

  private finishMotion = () => {
    if (this.motionPreference.matches) {
      for (const animation of this.getAnimations({ subtree: true })) animation.finish();
    }
  };

  connectedCallback() {
    this.motionPreference.addEventListener("change", this.finishMotion);
  }

  disconnectedCallback() {
    this.motionPreference.removeEventListener("change", this.finishMotion);
    for (const cleanup of this.cleanups.values()) cleanup();
    this.cleanups.clear();
    this.replaceChildren();
  }

  private positions() {
    return new Map([...this.cleanups.keys()].map(row => [row, row.getBoundingClientRect().top]));
  }

  private glide(previous: Map<HTMLElement, number>) {
    for (const [row, top] of previous) {
      if (!this.cleanups.has(row)) continue;
      for (const animation of row.getAnimations()) animation.cancel();
      const delta = top - row.getBoundingClientRect().top;
      if (delta && !this.motionPreference.matches) {
        row.animate([{ transform: `translateY(${delta}px)` }, { transform: "translateY(0)" }],
          { duration: 220, easing: "ease-out" });
      }
    }
  }

  push(message: string, action?: Action, tone: Tone = "info") {
    const previous = this.positions();
    const row = document.createElement("div");
    const card = document.createElement("div");
    card.className = "launcher-toast";
    card.dataset.tone = tone;
    const badge = document.createElement("strong");
    badge.textContent = { info: "Twilight", success: "Done", warning: "Attention", error: "Error" }[tone];
    const label = document.createElement("span");
    label.setAttribute("role", tone === "error" ? "alert" : "status");
    label.textContent = message;
    const close = document.createElement("button");
    close.type = "button";
    close.setAttribute("aria-label", "Dismiss notification");
    close.textContent = "×";
    label.prepend(badge);
    card.append(label, close);
    row.append(card);
    this.append(row);

    let remaining = tone === "error" || action ? 8000 : 4500;
    let started = 0;
    let timer: number | undefined;
    const dismiss = () => {
      if (!this.cleanups.has(row)) return;
      const positions = this.positions();
      const top = row.getBoundingClientRect().bottom - this.getBoundingClientRect().bottom;
      const current = getComputedStyle(card);
      const from = { opacity: current.opacity, transform: current.transform };
      cleanup();
      this.cleanups.delete(row);
      for (const animation of row.getAnimations({ subtree: true })) animation.cancel();
      row.style.cssText = `position:absolute;bottom:${-top}px;left:0;right:0;pointer-events:none`;
      row.inert = true;
      this.glide(positions);
      if (this.motionPreference.matches) row.remove();
      else {
        const exit = card.animate([from, { opacity: 0, transform: "translateY(8px)" }],
          { duration: 150, easing: "ease-in", fill: "forwards" });
        exit.finished.then(() => row.remove(), () => row.remove());
      }
    };
    if (action) {
      const button = document.createElement("button");
      button.className = "toast-action";
      button.textContent = action.label;
      button.onclick = () => { dismiss(); void runAction(action); };
      card.insertBefore(button, close);
    }
    const resume = () => {
      if (timer !== undefined || card.matches(":hover") || card.contains(document.activeElement)) return;
      started = performance.now();
      timer = window.setTimeout(dismiss, remaining);
    };
    const pause = () => {
      if (timer === undefined) return;
      clearTimeout(timer);
      timer = undefined;
      remaining = Math.max(0, remaining - (performance.now() - started));
    };
    function cleanup() {
      clearTimeout(timer);
      card.removeEventListener("pointerenter", pause);
      card.removeEventListener("pointerleave", resume);
      card.removeEventListener("focusin", pause);
      card.removeEventListener("focusout", resume);
    }
    this.cleanups.set(row, cleanup);
    close.onclick = dismiss;
    card.addEventListener("pointerenter", pause);
    card.addEventListener("pointerleave", resume);
    card.addEventListener("focusin", pause);
    card.addEventListener("focusout", resume);
    this.glide(previous);
    if (!this.motionPreference.matches) {
      card.animate([{ opacity: 0, transform: "translateY(20px)" }, { opacity: 1, transform: "translateY(0)" }],
        { duration: 280, easing: "cubic-bezier(.2,.75,.25,1)" });
    }
    resume();
  }
}

if (!customElements.get("twilight-toasts")) customElements.define("twilight-toasts", ToastStack);
