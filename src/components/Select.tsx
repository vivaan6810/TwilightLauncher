import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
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
    onChange(item.value);
    close();
  }

  useLayoutEffect(() => {
    if (!open) return;
    const node = menu.current;
    const button = trigger.current;
    if (!node || !button) return;
    const place = () => {
      const rect = button.getBoundingClientRect();
      const width = Math.min(Math.max(rect.width, MIN_WIDTH), innerWidth - MARGIN * 2);
      node.style.width = width + "px";
      node.style.fontSize = getComputedStyle(button).fontSize;
      const height = node.offsetHeight;
      const below = innerHeight - rect.bottom - MARGIN;
      const above = rect.top - MARGIN;
      const flip = height > below && above > below;
      setSide(flip ? "top" : "bottom");
      node.style.left =
        Math.round(Math.min(Math.max(MARGIN, rect.left), Math.max(MARGIN, innerWidth - width - MARGIN))) + "px";
      // Flush with the trigger's edge, so the two boxes share one seam.
      node.style.top = Math.round(flip ? rect.top - height : rect.bottom) + "px";
      if (rect.bottom < 0 || rect.top > innerHeight) setOpen(false);
    };
    place();
    node.focus({ preventScroll: true });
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
  }, [open]);

  // Only keyboard moves pull the list; scrolling under a resting pointer must not.
  useEffect(() => {
    if (!open || active < 0 || !byKeyboard.current) return;
    menu.current?.querySelector(`[data-at="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  function onKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const { key } = event;
    const enabled = items.map((item, at) => (item.disabled ? -1 : at)).filter((at) => at >= 0);
    if (key === "Tab") {
      event.preventDefault();
      const start = trigger.current;
      close(false);
      if (!start) return;
      const nodes = Array.from(document.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (el) => el.getClientRects().length > 0 && !el.closest("[inert]"),
      );
      nodes[nodes.indexOf(start) + (event.shiftKey ? -1 : 1)]?.focus();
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
