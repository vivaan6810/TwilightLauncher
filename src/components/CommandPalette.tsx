import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { RepoIcon } from "./RepoIcon";
import {
  Archive,
  Box,
  Compass,
  FolderOpen,
  Home,
  Play,
  Search,
  Settings,
  SunMoon,
  User,
} from "lucide-react";
import { type Account, type MonotoneTheme, type Profile } from "../types/launcher";

const LIST_ID = "command-palette-list";
const optionId = (index: number) => `command-palette-option-${index}`;

const THEME_ORDER: MonotoneTheme[] = ["dark", "oled", "seasonal"];
const THEME_NAMES: Record<MonotoneTheme, string> = { dark: "Dark", oled: "OLED", seasonal: "Seasonal" };

interface CommandItem {
  id: string;
  label: string;
  hint: string;
  icon: React.ReactNode;
  run: () => void;
}

interface Props {
  open: boolean;
  onClose: () => void;
  profiles: Profile[];
  accounts: Account[];
  onLaunchProfile: (profile: Profile) => void;
  onOpenProfileTab: (profile: Profile, tab: string) => void;
  onNavigate: (screen: string) => void;
  onSwitchAccount: (accountId: string) => void;
  theme: MonotoneTheme;
  customBackground: boolean;
  onSetTheme: (theme: MonotoneTheme) => void;
}

export const CommandPalette: React.FC<Props> = ({
  open,
  onClose,
  profiles,
  accounts,
  onLaunchProfile,
  onOpenProfileTab,
  onNavigate,
  onSwitchAccount,
  theme,
  customBackground,
  onSetTheme,
}) => {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  // Closing a dialog must put the keyboard back where it was. Without this, a
  // keyboard user who opened the palette from a row lands on <body> and has to tab
  // from the top of the window to get back.
  const returnFocusTo = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    returnFocusTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setQuery("");
    setSelectedIndex(0);
    // The list scrolls; the page behind it must not.
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    // `autoFocus` is not enough once the portal has been opened before: the input is
    // a new element every time, but focus itself can still be on the trigger.
    input.current?.focus();
    return () => {
      document.body.style.overflow = previousOverflow;
      const opener = returnFocusTo.current;
      returnFocusTo.current = null;
      if (!opener || opener === document.body) return;
      // The hand-back happens on the next frame: a command changes the view, so
      // the opener can be replaced or a newly mounted control can autofocus, and
      // both land after this cleanup. Focusing now loses the race.
      requestAnimationFrame(() => {
        if (opener.isConnected) {
          opener.focus();
        } else {
          document.querySelector<HTMLElement>("[data-palette-trigger]")?.focus();
        }
      });
    };
  }, [open]);

  const commands = useMemo<CommandItem[]>(() => {
    const items: CommandItem[] = [
      {
        id: "nav-home",
        label: "Home",
        hint: "Recent worlds and servers",
        icon: <Home className="w-4 h-4" />,
        run: () => onNavigate("home"),
      },
      { id: "nav-profiles", label: "Profiles", hint: "Full library", icon: <RepoIcon name="box" className="w-4 h-4" />, run: () => onNavigate("profiles") },
      { id: "nav-statistics", label: "Statistics", hint: "Playtime", icon: <RepoIcon name="chart-column-big" className="w-4 h-4" />, run: () => onNavigate("statistics") },
      { id: "nav-saves", label: "Saves", hint: "World backups", icon: <Archive className="w-4 h-4" />, run: () => onNavigate("saves") },
      {
        id: "nav-modrinth",
        label: "Modrinth",
        hint: "Browse",
        icon: <Compass className="w-4 h-4" />,
        run: () => onNavigate("modrinth"),
      },
      {
        id: "nav-accounts",
        label: "Wardrobe",
        hint: "Skins & Capes",
        icon: <User className="w-4 h-4" />,
        run: () => onNavigate("accounts"),
      },
      {
        id: "nav-settings",
        label: "Settings",
        hint: "Preferences",
        icon: <Settings className="w-4 h-4" />,
        run: () => onNavigate("settings"),
      },
    ];
    const current = customBackground ? null : theme;
    const next = current ? THEME_ORDER[(THEME_ORDER.indexOf(current) + 1) % THEME_ORDER.length] : "dark";
    items.push({
      id: "toggle-theme",
      label: "Toggle Theme",
      hint: `${current ? THEME_NAMES[current] : "Custom"} → ${THEME_NAMES[next]}`,
      icon: <SunMoon className="w-4 h-4" />,
      run: () => onSetTheme(next),
    });
    for (const option of THEME_ORDER) {
      items.push({
        id: `theme-${option}`,
        label: `${THEME_NAMES[option]} theme`,
        hint: option === current ? "Current" : "Theme",
        icon: <SunMoon className="w-4 h-4" />,
        run: () => onSetTheme(option),
      });
    }

    for (const p of profiles) {
      items.push({
        id: `launch-${p.id}`,
        label: `Play ${p.name}`,
        hint: p.mc_version,
        icon: <Play className="w-4 h-4" />,
        run: () => onLaunchProfile(p),
      });
      items.push({
        id: `files-${p.id}`,
        label: `${p.name} Files`,
        hint: "Explorer",
        icon: <FolderOpen className="w-4 h-4" />,
        run: () => onOpenProfileTab(p, "files"),
      });
    }

    for (const a of accounts) {
      items.push({
        id: `acct-${a.id}`,
        label: `Account: ${a.username}`,
        hint: a.account_type === "microsoft" ? "Java" : "Offline",
        icon: <Box className="w-4 h-4" />,
        run: () => onSwitchAccount(a.id),
      });
    }

    const q = query.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (i) =>
        i.label.toLowerCase().includes(q) || i.hint.toLowerCase().includes(q)
    );
  }, [
    query,
    profiles,
    accounts,
    onLaunchProfile,
    onOpenProfileTab,
    onNavigate,
    onSwitchAccount,
    theme,
    customBackground,
    onSetTheme,
  ]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      // An IME uses arrows and Enter for its own candidate list; stealing them
      // chooses a command while someone is still typing a word.
      if (e.isComposing) return;
      // A native dialog paints in the browser top layer, above this overlay: while
      // one is open the palette is not the thing being used, so the keys belong to
      // the dialog even though the palette is still on screen underneath.
      if (document.querySelector("dialog[open]")) return;
      const count = commands.length;
      // Arrows step from the highlight that is drawn, not from an index a shorter
      // list may have left behind.
      const current = count ? Math.min(Math.max(selectedIndex, 0), count - 1) : -1;
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex(count ? (current + 1) % count : 0);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex(count ? (current - 1 + count) % count : 0);
      } else if (e.key === "Enter") {
        const command = commands[current];
        if (!command) return;
        e.preventDefault();
        command.run();
        onClose();
      } else if (e.key === "Tab") {
        // The overlay covers the window but not its focus order. Without this,
        // Tab walks out of the palette onto controls hidden behind it, and
        // Enter there presses a button nobody can see.
        e.preventDefault();
        input.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, commands, selectedIndex, onClose]);

  // Profiles or accounts can disappear while the palette is open, leaving the
  // highlight past the end of the list with nothing marked as selected.
  const activeIndex = commands.length ? Math.min(selectedIndex, commands.length - 1) : -1;
  const activeButton = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    activeButton.current?.scrollIntoView({ block: "nearest" });
  }, [open, activeIndex, query, commands]);
  if (typeof document === "undefined") return null;

  return createPortal(
    open && (
        <div
          onClick={onClose}
          className="fixed inset-0 z-[100] bg-black/65 backdrop-blur-md flex items-start justify-center pt-24 px-4"
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-label="Command palette"
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-lg bg-surface border border-border rounded-2xl shadow-2xl overflow-hidden"
          >
            <div className="flex items-center gap-3 px-4 py-3 border-b border-border">
              <Search className="w-4 h-4 text-muted shrink-0" />
              <input
                ref={input}
                autoFocus
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setSelectedIndex(0);
                }}
                placeholder="Search..."
                role="combobox"
                aria-label="Search commands"
                aria-expanded="true"
                aria-controls={LIST_ID}
                aria-autocomplete="list"
                // The highlight is the selection for a screen reader too: without
                // this the list is announced as a pile of buttons and nothing says
                // which one Enter would run.
                aria-activedescendant={activeIndex >= 0 ? optionId(activeIndex) : undefined}
                className="w-full bg-transparent text-xs text-fg placeholder:text-muted focus:outline-none"
              />
              <span role="status" aria-live="polite" className="sr-only">
                {commands.length === 1 ? "1 command" : `${commands.length} commands`}
              </span>
              <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-elevated text-muted border border-border">
                ESC
              </span>
            </div>

            <div id={LIST_ID} role="listbox" aria-label="Commands" className="max-h-72 overflow-y-auto p-2 space-y-1">
              {commands.length === 0 ? (
                <div className="py-6 text-center text-xs text-muted">No results</div>
              ) : (
                commands.map((cmd, idx) => {
                  const active = idx === activeIndex;
                  return (
                    <button
                      key={cmd.id}
                      id={optionId(idx)}
                      role="option"
                      aria-selected={active}
                      // The highlight is the selection; the options are not
                      // separate stops in the tab order.
                      tabIndex={-1}
                      ref={active ? activeButton : null}
                      type="button"
                      onMouseMove={() => setSelectedIndex(idx)}
                      onClick={() => {
                        cmd.run();
                        onClose();
                      }}
                      className={`w-full flex items-center justify-between px-3 py-2 rounded-xl text-xs transition-colors ${
                        active ? "bg-fg text-bg" : "text-fg hover:bg-elevated"
                      }`}
                    >
                      <span className="flex items-center gap-2.5 font-medium">
                        {cmd.icon}
                        <span>{cmd.label}</span>
                      </span>
                      <span
                        className={`text-[10px] font-mono ${
                          active ? "text-bg/75" : "text-muted"
                        }`}
                      >
                        {cmd.hint}
                      </span>
                    </button>
                  );
                })
              )}
            </div>
          </div>
        </div>
      ),
    document.body
  );
};
