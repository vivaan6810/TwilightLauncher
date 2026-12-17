import { useLayoutEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { Map, FolderOpen, Archive, Trash2 } from "lucide-react";

interface Item {
  label: string;
  disabled?: boolean;
  action: () => void;
}
export function MapContextMenu({
  x,
  y,
  items,
  close,
  preview,
  keyboard,
}: {
  x: number;
  y: number;
  items: Item[];
  close: () => void;
  preview: boolean;
  keyboard: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const menu = ref.current!;
    function position() {
      const { offsetWidth: w, offsetHeight: h } = menu;
      menu.style.transformOrigin =
        (x + w > innerWidth - 6 ? "right" : "left") + (y + h > innerHeight - 6 ? " bottom" : " top");
      menu.style.left = Math.max(6, x + w > innerWidth - 6 ? x - w : x) + "px";
      menu.style.top = Math.max(6, y + h > innerHeight - 6 ? y - h : y) + "px";
    }
    position();
    menu.querySelector("button")?.focus();
    const outside = (e: PointerEvent) => {
      if (!menu.contains(e.target as Node)) close();
    };
    window.addEventListener("resize", position);
    document.addEventListener("pointerdown", outside, true);
    return () => {
      window.removeEventListener("resize", position);
      document.removeEventListener("pointerdown", outside, true);
    };
  }, [x, y]);
  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label="World actions"
      data-keyboard={keyboard}
      className="map-popover fixed z-[150] w-56 rounded-2xl border border-border bg-surface p-1.5 shadow-2xl"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          close();
          return;
        }
        const buttons = Array.from(e.currentTarget.querySelectorAll("button"));
        const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const n = buttons.length;
        const next: Record<string, number> = {
          ArrowDown: i + 1,
          ArrowUp: i - 1,
          Home: 0,
          End: n - 1,
          Tab: i + (e.shiftKey ? -1 : 1),
        };
        if (Object.hasOwnProperty.call(next, e.key)) {
          e.preventDefault();
          buttons[(next[e.key] + n) % n].focus();
        }
      }}
    >
      {items.map(({ label, disabled, action }, i) => {
        const Icon = [Map, FolderOpen, Archive, Trash2][i];
        return (
          <button
            type="button"
            key={label}
            role="menuitem"
            aria-disabled={!!disabled}
            aria-keyshortcuts={i === 0 ? "Enter" : undefined}
            tabIndex={-1}
            className={
              "flex items-center w-full gap-3 rounded-xl px-3 py-2.5 text-left text-sm hover:bg-elevated focus:bg-elevated focus:outline-none " +
              (disabled ? "text-muted" : i === 3 ? "text-red-400" : i === 0 ? "text-accent" : "")
            }
            onClick={() => {
              if (!disabled) {
                close();
                action();
              }
            }}
          >
            <Icon size={16} />
            <span>
              {label}
              {preview && i === 0 && (
                <small className="block mt-1 text-muted">
                  The map needs the desktop app — it reads your world files directly.
                </small>
              )}
            </span>
          </button>
        );
      })}
    </div>,
    document.body,
  );
}
