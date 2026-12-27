import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { LauncherBridge } from "../lib/bridge";
import { RepoIcon } from "./RepoIcon";
import {
  Archive,
  Box,
  Compass,
  FolderOpen, Globe,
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

const THEME_ORDER: MonotoneTheme[] = ["dark", "oled", "seasonal", "light"];
const THEME_NAMES: Record<MonotoneTheme, string> = { light: "Light", dark: "Dark", oled: "OLED", seasonal: "Seasonal" };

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
  onWorld: (id: string, world: string) => void;
  onOpenProfileTab: (profile: Profile, tab: string) => void;
  onNavigate: (screen: string) => void;
  onSwitchAccount: (accountId: string) => void;
  theme: MonotoneTheme;
  customBackground: boolean;
  onSetTheme: (theme: MonotoneTheme) => void;
}

const recentKey = "twilight.commands.v1";
function recentIds(): string[] {
  try {
    const data = JSON.parse(localStorage.getItem(recentKey) || "[]");
    return Array.isArray(data) ? data.filter(id => typeof id === "string").slice(0, 4) : [];
  } catch { return []; }
}
function runCommand(command: CommandItem) {
  try { localStorage.setItem(recentKey, JSON.stringify([command.id, ...recentIds().filter(id => id !== command.id)].slice(0,4))); }
  catch { /* Storage is optional. */ }
  command.run();
}
function group(id: string) {
  if (id.startsWith("nav-")) return "Navigation";
  if (id.startsWith("world-")) return "Worlds";
  if (id.startsWith("acct-")) return "Accounts";
  return id.includes("theme") ? "Appearance" : "Profiles";
}
// One substitution, insertion, deletion or adjacent transposition.
function near(a: string, b: string) {
  if (a.length < 4 || Math.abs(a.length-b.length) > 1) return false;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  if (a.length !== b.length) return a.slice(i + Number(a.length > b.length)) === b.slice(i + Number(b.length > a.length));
  return a.slice(i+1) === b.slice(i+1) ||
    (a[i] === b[i+1] && a[i+1] === b[i] && a.slice(i+2) === b.slice(i+2));
}

export const CommandPalette: React.FC<Props> = ({
  open,
  onClose,
  profiles,
  accounts,
  onLaunchProfile,
  onWorld,
  onOpenProfileTab,
  onNavigate,
  onSwitchAccount,
  theme,
  customBackground,
  onSetTheme,
}) => {
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  // Closing a dialog must put the keyboard back where it was. Without this, a
  // keyboard user who opened the palette from a row lands on <body> and has to tab
  // from the top of the window to get back.
  const returnFocusTo = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    returnFocusTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setQuery("");
    setSelectedId(null);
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

  const [worlds, setWorlds] = useState<{profile: Profile; name: string}[]>([]);
  const recent = useMemo(() => open ? recentIds() : [], [open]);
  useEffect(() => {
    if (!open) return;
    let active = true;
    async function load() {
      const found = [];
      for (const profile of profiles) {
        if (!active) return;
        const names = await LauncherBridge.listProfileWorlds(profile.id).catch(() => []);
        for (const name of names) found.push({profile, name});
      }
      if (active) setWorlds(found);
    }
    setWorlds([]);
    void load();
    return () => { active = false; };
  }, [open, profiles]);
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
      items.push({ id: "stats-" + p.id, label: p.name + " Statistics", hint: "Playtime",
        icon: <RepoIcon name="chart-column-big" className="size-4" />, run: () => onOpenProfileTab(p, "statistics") });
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

    for (const p of profiles) items.push({
      id: "settings-" + p.id, label: p.name + " settings", hint: "Edit profile",
      icon: <Settings className="size-4" />, run: () => onOpenProfileTab(p, "settings"),
    });
    for (const {profile, name} of worlds) items.push({
      id: "world-" + JSON.stringify([profile.id, name]), label: name, hint: profile.name,
      icon: <Globe className="size-4" />, run: () => onWorld(profile.id, name),
    });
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
    if (!q) return items.sort((a,b) => {
      const rank = (id: string) => recent.includes(id) ? recent.indexOf(id) : 4;
      return rank(a.id) - rank(b.id);
    });
    const rank = (item: CommandItem) => {
      const label = item.label.toLowerCase();
      if (label === q) return 0;
      if (label.startsWith(q)) return 1;
      if (label.includes(q)) return 2;
      if (item.hint.toLowerCase().includes(q)) return 3;
      return q.split(/\s+/).every(part => label.split(/\s+/).some(word => word.startsWith(part) || near(part, word))) ? 4 : 5;
    };
    return items.map(item => ({item, score: rank(item)})).filter(row => row.score < 5)
      .sort((a,b) => a.score - b.score).map(row => row.item);
  }, [
    query, worlds, onWorld, recent,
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

  // The highlight follows the command itself: worlds finish loading after the palette
  // opened and are inserted before the account commands, which used to shift whatever
  // was already selected onto a different command.
  const selectedIndex = useMemo(() => {
    const index = selectedId ? commands.findIndex(command => command.id === selectedId) : -1;
    return index >= 0 ? index : 0;
  }, [commands, selectedId]);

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
        setSelectedId(count ? commands[(current + 1) % count]?.id ?? null : null);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedId(count ? commands[(current - 1 + count) % count]?.id ?? null : null);
      } else if (e.key === "Enter") {
        const command = commands[current];
        if (!command) return;
        e.preventDefault();
        runCommand(command);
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
          className="fixed inset-0 z-[100] bg-black/65 backdrop-blur-md flex items-start justify-center pt-[12vh] px-4"
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-label="Command palette"
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl bg-surface/95 backdrop-blur-xl border border-border rounded-2xl shadow-2xl overflow-hidden"
          >
            <div className="flex items-center gap-3 px-5 py-5 border-b border-border">
              <Search className="w-4 h-4 text-muted shrink-0" />
              <input
                ref={input}
                autoFocus
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setSelectedId(null);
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
                className="w-full bg-transparent text-base text-fg placeholder:text-muted focus:outline-none"
              />
              <span role="status" aria-live="polite" className="sr-only">
                {commands.length === 1 ? "1 command" : `${commands.length} commands`}
              </span>
              <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-elevated text-muted border border-border">
                ESC
              </span>
            </div>

            <div id={LIST_ID} role="listbox" aria-label="Commands" className="max-h-[55vh] overflow-y-auto p-2 space-y-1">
              {commands.length === 0 ? (
                <div className="py-6 text-center text-xs text-muted">No results</div>
              ) : (
                commands.map((cmd, idx) => {
                  const active = idx === activeIndex;
                  const category = (id: string) => !query.trim() && recent.includes(id) ? "Recent" : group(id);
                  const heading = !idx || category(cmd.id) !== category(commands[idx-1].id);
                  return (
                    <React.Fragment key={cmd.id}>
                    {heading && <div aria-hidden="true" className="px-3 pt-3 pb-1 text-[11px] font-medium text-muted">{category(cmd.id)}</div>}
                    <button
                      id={optionId(idx)}
                      role="option"
                      aria-selected={active}
                      // The highlight is the selection; the options are not
                      // separate stops in the tab order.
                      tabIndex={-1}
                      ref={active ? activeButton : null}
                      type="button"
                      onMouseMove={() => setSelectedId(cmd.id)}
                      onClick={() => {
                        runCommand(cmd);
                        onClose();
                      }}
                      className={`w-full flex items-center justify-between gap-3 px-3 py-3 rounded-xl text-sm transition-colors duration-100 ${
                        active ? "bg-elevated text-fg ring-1 ring-inset ring-accent" : "text-fg hover:bg-elevated"
                      }`}
                    >
                      <span className="flex items-center gap-2.5 font-medium">
                        {cmd.icon}
                        <span className="break-all text-left">{cmd.label}</span>
                      </span>
                      <span
                        className={`text-[10px] font-mono ${
                          active ? "text-fg" : "text-muted"
                        }`}
                      >
                        {cmd.hint}
                      </span>
                    </button>
                    </React.Fragment>
                  );
                })
              )}
            </div>
            <footer className="flex items-center gap-2 border-t border-border px-5 py-3 text-xs text-muted">
              <kbd className="rounded bg-elevated px-2 py-1">↑ ↓</kbd> Navigate
              <span className="ml-auto truncate text-fg">{commands[activeIndex]?.label}</span>
              <kbd className="rounded bg-elevated px-2 py-1">Enter ↵</kbd>
            </footer>
          </div>
        </div>
      ),
    document.body
  );
};
