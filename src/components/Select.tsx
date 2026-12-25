import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown } from "lucide-react";

export interface SelectItem {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface SelectProps {
  /** Accessible name, also used for the listbox. */
  label: string;
  value: string;
  items: SelectItem[];
  onChange: (value: string) => void;
  /** Trigger classes, so a dropdown keeps the look of the button it replaces. */
  className?: string;
  disabled?: boolean;
  id?: string;
  title?: string;
  placeholder?: string;
  autoFocus?: boolean;
}

const MARGIN = 8;
const MIN_WIDTH = 168;
// Even on a cramped window the menu keeps a couple of rows reachable.
const MIN_HEIGHT = 96;
const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * A dropdown that unfolds from its trigger. The native <select> popup is drawn
 * by the OS: square, detached, and unstyleable, so every control here is a
 * button plus a listbox that stays flush with it and shares its border.
 */
export function Select({
  label,
  value,
  items,
  onChange,
  className = "",
  disabled,
  id,
  title,
  placeholder,
  autoFocus,
}: SelectProps) {
  const [open, setOpen] = useState(false);
  const [side, setSide] = useState<"bottom" | "top">("bottom");
  const [active, setActive] = useState(-1);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const typed = useRef({ text: "", at: 0 });
  const byKeyboard = useRef(false);
  const listId = useId();
  const selected = items.findIndex((item) => item.value === value);
  const current = selected >= 0 ? items[selected] : undefined;

  useEffect(() => {
    if (autoFocus) trigger.current?.focus();
  }, [autoFocus]);

  function openMenu(step: 1 | -1) {
    const enabled = items.map((item, at) => (item.disabled ? -1 : at)).filter((at) => at >= 0);
    const fallback = step > 0 ? enabled[0] : enabled[enabled.length - 1];
    setActive(current && !current.disabled ? selected : (fallback ?? -1));
    typed.current = { text: "", at: 0 };
    setHost(trigger.current?.closest<HTMLElement>("dialog") ?? document.body);
    setOpen(true);
  }

  function close(refocus = true) {
    setOpen(false);
    if (refocus) trigger.current?.focus({ preventScroll: true });
  }

  function choose(item: SelectItem | undefined) {
    if (!item || item.disabled) return;
    // Re-picking the current value is not a change: consumers such as the
    // Horizon filters reload their list on every notification and would blank
    // results the user did not ask to refresh.
    if (item.value !== value) onChange(item.value);
    close();
  }

  /** Scroll the list itself, so the page behind the portal stays put. */
  function revealActive(at: number) {
    const box = menu.current;
    const node = box?.querySelector<HTMLElement>(`[data-at="${at}"]`);
    if (!box || !node) return;
    if (node.offsetTop < box.scrollTop) box.scrollTop = node.offsetTop;
    else if (node.offsetTop + node.offsetHeight > box.scrollTop + box.clientHeight)
      box.scrollTop = node.offsetTop + node.offsetHeight - box.clientHeight;
  }

  /**
   * Measure and place the list against its trigger. Kept callable so a list
   * that grows while it is open can be measured again.
   */
  const place = useCallback(() => {
    const node = menu.current;
    const button = trigger.current;
    if (!node || !button) return;
    const rect = button.getBoundingClientRect();
    const width = Math.min(Math.max(rect.width, MIN_WIDTH), innerWidth - MARGIN * 2);
    node.style.width = width + "px";
    node.style.fontSize = getComputedStyle(button).fontSize;
    // Flipping alone does not keep the menu on screen: a 320px list under a
    // trigger near the bottom still runs off the window. Measure the natural
    // height, then cap it at the room the trigger actually has.
    node.style.maxHeight = "";
    const natural = node.offsetHeight;
    const below = innerHeight - rect.bottom - MARGIN;
    const above = rect.top - MARGIN;
    const flip = natural > below && above > below;
    // Shrink below the designed cap when the side is short, never grow past it.
    const room = Math.max(MIN_HEIGHT, flip ? above : below);
    node.style.maxHeight = Math.round(Math.min(natural, room)) + "px";
    const height = node.offsetHeight;
    setSide(flip ? "top" : "bottom");
    node.style.left =
      Math.round(Math.min(Math.max(MARGIN, rect.left), Math.max(MARGIN, innerWidth - width - MARGIN))) + "px";
    // Flush with the trigger's edge, so the two boxes share one seam.
    node.style.top = Math.round(flip ? rect.top - height : rect.bottom) + "px";
    if (rect.bottom < 0 || rect.top > innerHeight) setOpen(false);
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    const node = menu.current;
    if (!node) return;
    place();
    node.focus({ preventScroll: true });
    // The current option can be far down a long list (80 Minecraft versions),
    // so the first opening scrolls to it even though no key was pressed yet.
    if (active >= 0) revealActive(active);
    addEventListener("resize", place);
    addEventListener("scroll", place, true);
    const outside = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && !menu.current?.contains(target) && !trigger.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside, true);
    return () => {
      removeEventListener("resize", place);
      removeEventListener("scroll", place, true);
      document.removeEventListener("pointerdown", outside, true);
    };
  }, [open, place]);

  // Options can arrive while the menu is open (Horizon worlds after a request),
  // which changes how tall it needs to be: measure again rather than keeping the
  // cap that fitted a one-row list.
  useLayoutEffect(() => {
    if (open) place();
  }, [items.length, open, place]);

  // Only keyboard moves pull the list; scrolling under a resting pointer must not.
  useEffect(() => {
    if (!open || active < 0 || !byKeyboard.current) return;
    revealActive(active);
  }, [active, open]);

  function onKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const { key } = event;
    const enabled = items.map((item, at) => (item.disabled ? -1 : at)).filter((at) => at >= 0);
    if (key === "Tab") {
      const start = trigger.current;
      // A modal <dialog> makes the page behind it inert, so walking out of it
      // would land on a control that cannot take focus and lose the caret.
      const modal = start?.closest("dialog");
      close(false);
      if (!start) return;
      if (!modal) {
        // Outside a modal the browser's own order is right: hand Tab back from
        // the trigger instead of blocking it.
        start.focus({ preventScroll: true });
        return;
      }
      event.preventDefault();
      const nodes = Array.from(modal.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (el) => el.getClientRects().length > 0 && !el.closest("[inert]"),
      );
      if (!nodes.length) return;
      const at = nodes.indexOf(start);
      // Wrap in both directions, so Shift+Tab on the first control lands on the
      // last one rather than on nothing.
      const next = at < 0 ? 0 : (at + (event.shiftKey ? -1 : 1) + nodes.length) % nodes.length;
      nodes[next]?.focus();
      return;
    }
    if (key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
      return;
    }
    if (key === "Enter" || key === " ") {
      event.preventDefault();
      choose(items[active]);
      return;
    }
    if (key === "ArrowDown" || key === "ArrowUp") {
      event.preventDefault();
      byKeyboard.current = true;
      if (!enabled.length) return;
      const at = enabled.indexOf(active);
      const next =
        at < 0
          ? key === "ArrowDown"
            ? 0
            : enabled.length - 1
          : (at + (key === "ArrowDown" ? 1 : -1) + enabled.length) % enabled.length;
      setActive(enabled[next]);
      return;
    }
    if (key === "Home" || key === "End") {
      event.preventDefault();
      byKeyboard.current = true;
      setActive(key === "Home" ? enabled[0] : enabled[enabled.length - 1]);
      return;
    }
    if (key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const now = Date.now();
      byKeyboard.current = true;
      const buffer = (now - typed.current.at < 600 ? typed.current.text : "") + key.toLowerCase();
      typed.current = { text: buffer, at: now };
      const hit = items.findIndex(
        (item, at) => !item.disabled && at > active && item.label.toLowerCase().startsWith(buffer),
      );
      const wrap = hit >= 0 ? hit : items.findIndex((item) => !item.disabled && item.label.toLowerCase().startsWith(buffer));
      if (wrap >= 0) setActive(wrap);
    }
  }

  return (
    <>
      <button
        ref={trigger}
        type="button"
        id={id}
        title={title}
        disabled={disabled}
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        data-open={open ? "" : undefined}
        data-side={open ? side : undefined}
        className={`select-trigger inline-flex items-center gap-2 ${className}`}
        onClick={() => (open ? close() : openMenu(1))}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
          event.preventDefault();
          openMenu(event.key === "ArrowDown" ? 1 : -1);
        }}
      >
        <span className="min-w-0 flex-1 truncate text-start">{current?.label ?? placeholder ?? ""}</span>
        <ChevronDown size={13} aria-hidden className="select-caret shrink-0 opacity-60" />
      </button>
      {open &&
        host &&
        createPortal(
          <div
            ref={menu}
            id={listId}
            role="listbox"
            tabIndex={-1}
            aria-label={label}
            data-side={side}
            aria-activedescendant={active >= 0 ? `${listId}-${active}` : undefined}
            className="select-menu"
            onKeyDown={onKeyDown}
          >
            {items.map((item, at) => (
              <div
                key={`${item.value}:${at}`}
                id={`${listId}-${at}`}
                role="option"
                data-at={at}
                data-value={item.value}
                data-active={at === active ? "true" : undefined}
                aria-selected={item.value === value}
                aria-disabled={item.disabled || undefined}
                className="select-option"
                onPointerMove={() => {
                  if (item.disabled || at === active) return;
                  byKeyboard.current = false;
                  setActive(at);
                }}
                onPointerDown={(event) => event.preventDefault()}
                onClick={() => choose(item)}
              >
                <span className="select-option-label">{item.label}</span>
                {item.value === value && <Check size={13} aria-hidden className="shrink-0" />}
              </div>
            ))}
          </div>,
          host,
        )}
    </>
  );
}
