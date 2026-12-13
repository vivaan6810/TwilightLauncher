import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  Archive,
  BarChart,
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

  useEffect(() => {
    if (open) {
      setQuery("");
      setSelectedIndex(0);
    }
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
      { id: "nav-profiles", label: "Profiles", hint: "Full library", icon: <Box className="w-4 h-4" />, run: () => onNavigate("profiles") },
      { id: "nav-statistics", label: "Statistics", hint: "Playtime", icon: <BarChart className="w-4 h-4" />, run: () => onNavigate("statistics") },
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
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((i) => Math.min(commands.length - 1, i + 1));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((i) => Math.max(0, i - 1));
      } else if (e.key === "Enter" && commands[Math.min(selectedIndex, commands.length - 1)]) {
        e.preventDefault();
        commands[Math.min(selectedIndex, commands.length - 1)].run();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, commands, selectedIndex, onClose]);

  // Profiles or accounts can disappear while the palette is open, leaving the
  // highlight past the end of the list with nothing marked as selected.
  const activeIndex = Math.min(selectedIndex, commands.length - 1);
  const activeButton = React.useRef<HTMLButtonElement>(null);
  React.useLayoutEffect(() => {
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
                autoFocus
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setSelectedIndex(0);
                }}
                placeholder="Search..."
                aria-label="Search commands"
                className="w-full bg-transparent text-xs text-fg placeholder:text-muted focus:outline-none"
              />
              <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-elevated text-muted border border-border">
                ESC
              </span>
            </div>

            <div className="max-h-72 overflow-y-auto p-2 space-y-1">
              {commands.length === 0 ? (
                <div className="py-6 text-center text-xs text-muted">No results</div>
              ) : (
                commands.map((cmd, idx) => {
                  const active = idx === activeIndex;
                  return (
                    <button
                      key={cmd.id}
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
