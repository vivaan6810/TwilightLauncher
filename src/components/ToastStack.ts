import { runAction, type Action, type Tone } from "../lib/notifications";

/** What a toast can carry beyond its message. */
export interface ToastOptions {
  /** Bold first line. The message becomes the muted line under it. */
  title?: string;
  detail?: string;
  /** 0–100 puts a bar across the bottom of the card. */
  progress?: number;
  /** Keeps the toast until it is dismissed. */
  sticky?: boolean;
}

export type ToastPatch = Partial<ToastOptions & { text: string }>;

const ICONS: Record<Tone, string> = {
  info: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>',
  success: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="m8.5 12.5 2.5 2.5 4.5-5"/></svg>',
  warning: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.3 3.9 2.4 17a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4M12 17h.01"/></svg>',
  error: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="m9 9 6 6M15 9l-6 6"/></svg>',
};

/**
 * The stack itself: one column of cards, each one animating on its own so that
 * dismissing a card glides the ones below it into place.
 */
export class ToastStack extends HTMLElement {
  private readonly motionPreference = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly cleanups = new Map<HTMLElement, () => void>();
  private readonly cards = new Map<HTMLElement, { body: HTMLElement; fill: HTMLElement | null; detail: HTMLElement; title: HTMLElement }>();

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
    // Any handle the registry holds now points at a card that no longer exists.
    window.dispatchEvent(new Event("twilight-toasts-gone"));
    for (const cleanup of this.cleanups.values()) cleanup();
    this.cleanups.clear();
    this.cards.clear();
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

  /** Patch a card that is already on screen, e.g. as a download advances. */
  patch(row: HTMLElement, patch: ToastPatch) {
    const parts = this.cards.get(row);
    if (!parts) return;
    if (patch.title) parts.title.textContent = patch.title;
    if (patch.text) parts.title.textContent = patch.text;
    if (patch.detail !== undefined) {
      parts.detail.textContent = patch.detail;
      parts.detail.hidden = !patch.detail;
    }
    if (patch.progress !== undefined) {
      if (!parts.fill) {
        // The bar can arrive late: a download that only just reported progress.
        const track = document.createElement("div");
        track.className = "toast-track";
        parts.fill = document.createElement("i");
        parts.fill.className = "toast-fill";
        track.append(parts.fill);
        parts.body.append(track);
      }
      parts.fill.style.width = `${Math.max(0, Math.min(100, patch.progress))}%`;
    }
  }

  push(
    message: string,
    action?: Action,
    tone: Tone = "info",
    options: ToastOptions = {}
  ): ((patch: ToastPatch) => boolean) | undefined {
    const previous = this.positions();
    const row = document.createElement("div");
    row.className = "toast-row";
    const card = document.createElement("div");
    card.className = "launcher-toast";
    card.dataset.tone = tone;

    const icon = document.createElement("span");
    icon.className = "toast-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.innerHTML = ICONS[tone];

    const body = document.createElement("div");
    body.className = "toast-body";
    const title = document.createElement("strong");
    title.className = "toast-title";
    title.setAttribute("role", tone === "error" ? "alert" : "status");
    title.textContent = options.title ?? message;
    const detail = document.createElement("span");
    detail.className = "toast-detail";
    detail.textContent = options.detail ?? (options.title ? message : "");
    if (!detail.textContent) detail.hidden = true;
    body.append(title, detail);

    let fill: HTMLElement | null = null;
    if (options.progress !== undefined) {
      const track = document.createElement("div");
      track.className = "toast-track";
      fill = document.createElement("i");
      fill.className = "toast-fill";
      fill.style.width = `${Math.max(0, Math.min(100, options.progress))}%`;
      track.append(fill);
      body.append(track);
    }

    const actions = document.createElement("div");
    actions.className = "toast-actions";
    if (action) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "toast-action";
      button.textContent = action.label;
      button.onclick = () => { dismiss(); void runAction(action); };
      actions.append(button);
    }
    const close = document.createElement("button");
    close.type = "button";
    close.className = "toast-close";
    close.setAttribute("aria-label", "Dismiss notification");
    close.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6 6 18"/></svg>';
    actions.append(close);

    card.append(icon, body, actions);
    row.append(card);
    // Newest on top. The column is height-limited and scrolls, so a card appended
    // at the end could sit below the fold while its timer ran down unseen.
    this.prepend(row);
    this.cards.set(row, { body, fill, detail, title });

    const lifetime = options.sticky ? 0 : tone === "error" || action ? 8000 : 4500;
    let remaining = lifetime;
    let started = 0;
    let timer: number | undefined;
    let closed = false;

    const dismiss = () => {
      if (closed || !this.cleanups.has(row)) return;
      closed = true;
      const positions = this.positions();
      // Anchor the closing card to the stack's top edge, which is the edge that
      // does not move when the row leaves the flow.
      // An absolutely positioned child scrolls with the content, so the offset has
      // to be measured against the content, not the visible box.
      const drop = row.getBoundingClientRect().top - this.getBoundingClientRect().top + this.scrollTop;
      const current = getComputedStyle(card);
      const from = { opacity: current.opacity, transform: current.transform };
      cleanup();
      this.cleanups.delete(row);
      this.cards.delete(row);
      for (const animation of row.getAnimations({ subtree: true })) animation.cancel();
      row.style.cssText = `position:absolute;top:${drop}px;left:0;right:0;pointer-events:none`;
      row.inert = true;
      this.glide(positions);
      if (this.motionPreference.matches) row.remove();
      else {
        const exit = card.animate([from, { opacity: 0, transform: "translateY(-8px) scale(.98)" }],
          { duration: 150, easing: "ease-in", fill: "forwards" });
        exit.finished.then(() => row.remove(), () => row.remove());
      }
    };

    const resume = () => {
      if (timer !== undefined || closed || !remaining) return;
      if (card.matches(":hover") || card.contains(document.activeElement)) return;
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
    // The new card is at the top of the column, so showing it means showing the
    // top. A column scrolled down would otherwise hide it — the card's clock starts
    // either way, and a message nobody can see must not be able to expire.
    if (this.scrollTop > 0) {
      this.scrollTo({ top: 0, behavior: this.motionPreference.matches ? "auto" : "smooth" });
    }
    // A card taller than the column still needs its own top edge in sight.
    row.scrollIntoView({ block: "nearest", behavior: this.motionPreference.matches ? "auto" : "smooth" });
    if (!this.motionPreference.matches) {
      card.animate([{ opacity: 0, transform: "translateY(-10px) scale(.98)" }, { opacity: 1, transform: "none" }],
        { duration: 260, easing: "cubic-bezier(.2,.75,.25,1)" });
    }
    resume();

    return (patch: ToastPatch) => {
      if (!this.cards.has(row)) return false;
      this.patch(row, patch);
      if (patch.sticky === true) {
        // Pinning a live card stops its clock where it stands.
        pause();
        remaining = 0;
      } else if (patch.sticky === false && !remaining) {
        remaining = lifetime || 4500;
        resume();
      }
      return true;
    };
  }
}

if (!customElements.get("twilight-toasts")) customElements.define("twilight-toasts", ToastStack);
