import { inkOrigin, revealTheme } from "./lib/ink";
import { randomId } from "./lib/randomId";
import manifest from "../package.json";
import { CrashDialog, type LaunchFailure } from "./components/CrashDialog";
import { BackgroundMedia } from "./components/BackgroundMedia";
import { Weather } from "./components/Weather";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AccountPicker } from "./components/AccountPicker";
import React, { Suspense, useCallback, useEffect, useRef, useState } from "react";
import type { ToastStack } from "./components/ToastStack";
// Register the custom element; ToastStack above is only referenced as a type.
import "./components/ToastStack";
import { motion } from "framer-motion";
import { NotificationCenter } from "./components/NotificationCenter";
import { notifications, notify, type ToastOptions } from "./lib/notifications";
import { disposeAnnouncements, initAnnouncements } from "./lib/announcementCenter";
import { navigationHeld } from "./lib/navigationLock";

/** Every screen the launcher's router can show. */
type Screen =
  | "home" | "profiles" | "profile" | "modpacks" | "modrinth"
  | "accounts" | "settings" | "saves" | "map" | "servers";
import { Command } from "lucide-react";
import { RepoIcon, type RepoIconName } from "./components/RepoIcon";
import { accentRgb, readableAccentText } from "./lib/accent";
import { isTauriDesktop, LauncherBridge } from "./lib/bridge";
import {
  INDICATOR_SPRING,
  type CloudServer,
  type LauncherSettings,
  type LauncherStateSnapshot,
  type MinecraftVersionEntry,
  type Profile,
} from "./types/launcher";
const Changelog = React.lazy(() => import("./components/Changelog").then(m => ({default: m.Changelog})));
const SavesView = React.lazy(() => import("./components/WorldSaves").then(m => ({default: m.SavesView})));
import { takeShelvesFault } from "./components/InstanceLibrary";
import { AccountWelcome } from "./components/AccountWelcome";
import { TitleBar } from "./components/TitleBar";
import { CommandPalette } from "./components/CommandPalette";
import { HomeScreen } from "./components/HomeScreen";
import { ServersView } from "./components/ServersView";
const StartScreen = React.lazy(() => import("./components/StartScreen").then(m => ({default: m.StartScreen})));
import { StopButton } from "./components/StopButton";
const WorldMapView = React.lazy(() => import("./views/WorldMapView"));
const ProfileWorkspace = React.lazy(() => import("./components/ProfileWorkspace").then(m => ({default:m.ProfileWorkspace})));
const ModrinthBrowser = React.lazy(() => import("./components/ModrinthBrowser").then(m => ({default:m.ModrinthBrowser})));
const SettingsView = React.lazy(() => import("./components/SettingsView").then(m => ({default:m.SettingsView})));

const WardrobeView = React.lazy(() => import("./components/WardrobeView"));

export const App: React.FC<{ starting?: boolean }> = ({ starting = false }) => {
  const [skippedAccounts, setSkippedAccounts] = useState(false);
  const [state, setState] = useState<LauncherStateSnapshot | null>(null);
  const [initError, setInitError] = useState<string | null>(null);
  const [loadingState, setLoadingState] = useState(false);
  const [mcVersions, setMcVersions] = useState<MinecraftVersionEntry[]>([]);
  const [versionsError, setVersionsError] = useState<string | null>(null);
  const [loadingVersions, setLoadingVersions] = useState(false);
  const [screen, setScreenState] = useState<Screen>("home");
  const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
  const [mapTarget, setMapTarget] = useState<{ profileId: string; world: string } | null>(null);
  const returnWorld = useRef<string | null>(null);
  const [profileInitialTab, setProfileInitialTab] = useState("overview");
  // A screen with unsaved work raises the latch and the router refuses to move,
  // so the dock, the palette, a shortcut or any future button cannot go around
  // that screen's own guard and silently drop the work.
  const setScreen = useCallback((next: Screen) => {
    if (navigationHeld()) {
      notify("Save or discard your changes before leaving the editor.", undefined, { tone: "info" });
      return;
    }
    setScreenState(next);
  }, []);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [notesOpen, setNotesOpen] = useState(false);
  const toastStack = useRef<ToastStack | null>(null);
  const [launchSequence, setLaunchSequence] = useState(0);
  const [profileLogs, setProfileLogs] = useState<Record<string, string[]>>({});
  const [failures, setFailures] = useState<LaunchFailure[]>([]);
  const [phases, setPhases] = useState<Record<string, "preparing" | "running" | "stopping">>({});
  // The launcher idles while a game runs. `browsingWhilePlaying` is the escape
  // hatch: someone who wants to queue a download mid-session can keep the UI.
  const [browsingWhilePlaying, setBrowsingWhilePlaying] = useState(false);
  // "preparing" is the asset/log phase and "stopping" is a shutdown: both need a
  // live UI. Only a running game process justifies going idle.
  // A game that is still stopping is still running: the idle screen must not
  // disappear while the process it describes is alive.
  const gameRunning = Object.values(phases).some(phase => phase === "running" || phase === "stopping");
  const idleWhilePlaying = gameRunning && !browsingWhilePlaying;
  const stopping = useRef(new Set<symbol>());
  const launchingProfiles = useRef(new Map<string, symbol>());
  const serverJoinsInFlight = useRef(new Set<string>());
  const profileSaveQueue = useRef(Promise.resolve());
  const latestProfiles = useRef(state?.profiles);
  latestProfiles.current = state?.profiles;
  const latestSettings = useRef(state?.settings);
  latestSettings.current = state?.settings;
  const accent = state?.settings.accent_color;
  useEffect(() => {
    const rgb = accentRgb(accent);
    document.documentElement.style.setProperty("--tw-accent-rgb", rgb.join(" "));
    document.documentElement.style.setProperty("--tw-accent-fg-rgb", readableAccentText(rgb));
  }, [accent]);

  const loadLauncherState = async () => {
    if (loadingState) return;
    setLoadingState(true);
    setInitError(null);
    try {
      const s = await LauncherBridge.getState();
      setState(s);
      document.documentElement.setAttribute("data-theme", s.settings.theme);
    } catch (err) {
      setInitError(String(err));
    } finally {
      setLoadingState(false);
    }
  };

  const loadMcVersions = async () => {
    setLoadingVersions(true);
    setVersionsError(null);
    try {
      const m = await LauncherBridge.fetchMcVersions();
      if (!m.versions.length) throw Error("Minecraft versions unavailable. Try again.");
      setMcVersions(m.versions);
    } catch (err) {
      setVersionsError(String(err));
    } finally {
      setLoadingVersions(false);
    }
  };

  useEffect(() => {
    void loadLauncherState();
  }, []);

  // Announcements poll on their own schedule from the saved settings. The
  // center stops (and dismisses any pending dialog) the moment the saved
  // setting goes off, and resumes with a fresh check when it comes back on.
  useEffect(() => {
    if (state?.settings) initAnnouncements(state.settings);
  }, [state?.settings]);
  useEffect(() => () => disposeAnnouncements(), []);
  useEffect(() => {
    const seen = (event: Event) => {
      const settings = (event as CustomEvent<LauncherSettings>).detail;
      if (settings?.seen_announcements) {
        setState(prev => prev && { ...prev, settings: { ...prev.settings, seen_announcements: settings.seen_announcements } });
      }
    };
    window.addEventListener("twilight:announcements-seen", seen);
    return () => window.removeEventListener("twilight:announcements-seen", seen);
  }, []);

  const needsVersions = screen === "profiles" || screen === "profile";
  useEffect(() => {
    if (needsVersions && !loadingVersions && !versionsError && !mcVersions.length) void loadMcVersions();
  }, [needsVersions, loadingVersions, versionsError, mcVersions.length]);

  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if (e.isComposing || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "k") return;
      // A native <dialog> paints in the browser's top layer, above anything a
      // portal can draw, so a palette opened now is invisible while it still eats
      // Escape and the arrow keys. A confirmation dialog keeps the shortcut.
      if (document.querySelector("dialog[open]")) return;
      // The palette can navigate straight through the router, so it must not even
      // open on top of edits that have no answer yet.
      if (navigationHeld()) {
        notify("Save or discard your changes before searching.", undefined, { tone: "info" });
        return;
      }
      e.preventDefault();
      setPaletteOpen((v) => !v);
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  // Freeze the launcher once a game starts: the weather layer, the 3D viewers,
  // the notification poller and every list are unmounted, so the game is not
  // sharing the CPU, GPU or heap with a launcher nobody is looking at. The flag
  // clears itself the moment the last game exits.
  useEffect(() => {
    const root = document.documentElement;
    if (idleWhilePlaying) root.dataset.gameMode = "";
    else delete root.dataset.gameMode;
    return () => { delete root.dataset.gameMode; };
  }, [idleWhilePlaying]);

  useEffect(() => {
    if (!gameRunning) setBrowsingWhilePlaying(false);
  }, [gameRunning]);

  // A minimised window should not keep animating particles either.
  useEffect(() => {
    const root = document.documentElement;
    const sync = () => {
      if (document.hidden) root.dataset.windowHidden = "";
      else delete root.dataset.windowHidden;
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => document.removeEventListener("visibilitychange", sync);
  }, []);

  // Notifications are cards: the caller can name the title and the tone, and the
  // message becomes the muted second line under it, the way the wardrobe and the
  // editor notifications were asked to look.
  const showToast = (msg: string, options: ToastOptions = {}) => notify(msg, undefined, options);
  useEffect(() => {
    if (!toastStack.current || !isTauriDesktop()) return;
    try {
      const key = "twilight.lastVersion";
      const previous = localStorage.getItem(key);
      localStorage.setItem(key, manifest.version);
      if (previous && previous !== manifest.version) notify("Twilight " + manifest.version + " installed.",
        {label: "What's new", run: () => setNotesOpen(true)}, {tone: "success"});
    } catch { /* Storage may be unavailable. */ }
  }, [!!state, starting, skippedAccounts, idleWhilePlaying, state?.accounts.length]);
  useEffect(() => notifications.onToast((text, action, tone, options) => toastStack.current?.push(text, action, tone, options)), []);
  useEffect(() => {
    if (!isTauriDesktop()) return;
    const collect = () => invoke<string[]>("take_launcher_notices")
      .then(notices => notices.forEach(notice => notify(notice)))
      .catch(() => {});
    void collect();
    const stop = listen("twilight://notices", () => void collect());
    return () => { void stop.then(unlisten => unlisten()); };
  }, []);

  // Older releases may have left a pending state recovery notice.
  useEffect(() => {
    if (!isTauriDesktop()) return;
    LauncherBridge.stateRecoveryNotice()
      .then(notice => { if (notice) notify(notice, undefined, { persistent: true }); })
      .catch(() => {});
  }, []);

  // A layout that could not be read is found by whichever screen reads it first,
  // which may be Home rather than the library. Take it here as well: the library
  // page is not always opened, and the message must not wait for it.
  useEffect(() => {
    const fault = takeShelvesFault();
    if (fault) notify(fault, undefined, { persistent: true });
  }, []);

  const handleSaveSettings = async (nextSettings: LauncherSettings, reportInSettings = false) => {
    try {
      if (!state) return;
      const point = inkOrigin();
      const saved = await LauncherBridge.updateSettings(nextSettings, state.settings);
      const apply = () => {
        document.documentElement.setAttribute("data-theme", saved.theme);
        setState(prev => prev && { ...prev, settings: saved });
      };
      if (
        saved.theme !== state.settings.theme ||
        !!saved.custom_background_enabled !== !!state.settings.custom_background_enabled ||
        saved.background_image !== state.settings.background_image
      )
        revealTheme(point, apply);
      else apply();
    } catch (err) {
      if (reportInSettings) throw err;
      notify(String(err), undefined, {tone: "error"});
    }
  };

  const pendingLogs = useRef(new Map<string, string[]>());
  const logFlush = useRef<number | null>(null);
  const flushLogs = () => {
    logFlush.current = null;
    if (!pendingLogs.current.size) return;
    const batch = pendingLogs.current;
    pendingLogs.current = new Map();
    setProfileLogs(previous => {
      const next = { ...previous };
      for (const [id, lines] of batch) {
        const merged = [...(next[id] ?? []), ...lines];
        next[id] = merged.length > 1500 ? merged.slice(-1500) : merged;
      }
      return next;
    });
  };

  const handleLaunch = async (profile: Profile, world?: string, server?: string, trial?: import("./lib/modTrials").Trial, join?: { accountId?: string; cloudServerId?: string }) => {
    if (!state || launchingProfiles.current.has(profile.id)) return;
    if (profile.horizon && !state.accounts.some(account => account.id.startsWith("horizon:"))) {
      setScreen("settings");
      notify("Sign in with Microsoft to play Rust Edition.", undefined, {tone: "warning"});
      return;
    }
    if (!state.accounts.length && !profile.horizon) {
      setSkippedAccounts(false);
      return;
    }
    const session = Symbol(profile.id);
    launchingProfiles.current.set(profile.id, session);
    setPhases(previous => ({ ...previous, [profile.id]: "preparing" }));
    const logs = { label: "View logs", run: () => {
      if (!latestProfiles.current?.some(p => p.id === profile.id)) return notify("This profile is no longer available.");
      setSelectedProfileId(profile.id);
      setProfileInitialTab("logs");
      setLaunchSequence(n => n + 1);
      setScreen("profile");
    }};
    if (trial) setProfileInitialTab("settings");
    else logs.run();
    setProfileLogs(previous => ({ ...previous, [profile.id]: [`Preparing ${profile.name}…`] }));
    const tail: string[] = [`Preparing ${profile.name}…`];
    const appendLog = (line: string) => {
      if (launchingProfiles.current.get(profile.id) !== session) return;
      tail.push(line.slice(0, 2048));
      if (tail.length > 400) tail.shift();
      // A launch can print hundreds of lines in a burst; each one used to
      // re-render the whole window. Collect them and flush in frames instead.
      const pending = pendingLogs.current.get(profile.id) ?? [];
      if (pending.length === 1500) pending.shift();
      pending.push(line.slice(0, 8192));
      pendingLogs.current.set(profile.id, pending);
      if (logFlush.current === null) {
        logFlush.current = window.setTimeout(flushLogs, 80);
      }
    };

    const report = async (title: string, detail: string) => {
      notify(title + " · " + profile.name, logs);
      const failure: LaunchFailure = { id: randomId(), title, profile: profile.name, profileId: profile.id, detail };
      try {
        failure.logId = await invoke<string>("save_failure_log", {
          content: [new Date().toISOString(), profile.name, ...tail, detail].join("\n")
        });
      } catch (err) { failure.logError = "Could not save the local log: " + String(err); }
      setFailures(previous => [...previous, failure]);
    };
    try {
      const desktop = isTauriDesktop();
      notify(desktop ? `Preparing ${profile.name}` : `Previewing launch for ${profile.name}`, logs);
      const exitCode = await LauncherBridge.launchProfile(profile.id, appendLog, () => {
        if (launchingProfiles.current.get(profile.id) === session && !stopping.current.has(session)) setPhases(previous => ({ ...previous, [profile.id]: "running" }));
      }, world, server, trial, join);
      appendLog(exitCode === null ? "Stopped by player." : `Exited with code ${exitCode}.`);
      if (desktop) {
        if (exitCode === null) showToast(`${profile.name} stopped`);
        else if (exitCode !== 0) await report(profile.horizon ? "Rust Edition has crashed" : "Minecraft has crashed", `The game exited unexpectedly (code ${exitCode}).`);
        else showToast(`${profile.name} exited`);
        try {
          const latest = await LauncherBridge.getState();
          setState(previous => previous && { ...previous, profiles: latest.profiles });
        } catch (err) { showToast("Could not refresh profiles: " + String(err)); }
      }
      return true;
    } catch (err) {
      appendLog(`Launch failed: ${err}`);
      if (isTauriDesktop()) await report(profile.horizon ? "Rust Edition failed to launch" : "Minecraft failed to launch", String(err));
      else notify(String(err), undefined, {tone: "error"});
    } finally {
      stopping.current.delete(session);
      launchingProfiles.current.delete(profile.id);
      setPhases(previous => { const next = { ...previous }; delete next[profile.id]; return next; });
      if (logFlush.current !== null) { clearTimeout(logFlush.current); logFlush.current = null; }
      flushLogs();
    }
  };

  if (!state || starting) {
    return (
      <div className="launcher-shell relative isolate h-screen w-screen flex flex-col text-fg overflow-hidden">
        <Weather settings={state?.settings} />
        <TitleBar />
        <div className="flex-1 flex flex-col items-center justify-center gap-3 px-6 text-center font-mono text-xs text-muted">
          {initError ? (
            <>
              <span className="text-fg max-w-md break-words">{initError}</span>
              <button
                type="button"
                disabled={loadingState}
                onClick={() => void loadLauncherState()}
                className="px-3.5 py-1.5 rounded-lg bg-fg text-bg font-sans font-semibold text-xs disabled:opacity-50"
              >
                {loadingState ? "Retrying..." : "Retry"}
              </button>
            </>
          ) : (
            <div className="startup-panel" role="status">
              <h1 className="launcher-heading text-3xl text-fg">Twilight Launcher</h1>
              <span>Loading launcher</span>
              <div className="startup-track" aria-hidden="true"><span /></div>
            </div>
          )}
        </div>
      </div>
    );
  }

  // One stop path for every surface that shows a running instance. The phase
  // goes back to `running` only if the stop did not reach the process.
  const stopProfile = async (profile: Profile) => {
    const session = launchingProfiles.current.get(profile.id);
    if (!session || stopping.current.has(session)) return;
    stopping.current.add(session);
    setPhases(previous => ({ ...previous, [profile.id]: "stopping" }));
    try {
      // The id alone is not enough: if the game already exited and the profile was
      // relaunched, this stop would land on the new process instead of the one the
      // player was looking at.
      if (session && launchingProfiles.current.get(profile.id) !== session) return;
      await invoke("stop_profile", { profileId: profile.id });
    } catch (err) {
      stopping.current.delete(session);
      if (launchingProfiles.current.get(profile.id) === session) {
        setPhases(previous => ({ ...previous, [profile.id]: "running" }));
      }
      notify(String(err), undefined, {tone: "error"});
    }
  };

  if (!state.accounts.length && !skippedAccounts) {
    return <AccountWelcome settings={state.settings} onAccount={setState} onSkip={() => setSkippedAccounts(true)} />;
  }

  if (idleWhilePlaying) {
    // Stopping profiles keep their control: it is disabled, and removing it would
    // make the game look gone before it is.
    const running = state.profiles.filter(profile =>
      phases[profile.id] === "running" || phases[profile.id] === "stopping");
    return (
      <div className="launcher-shell relative isolate h-screen w-screen flex flex-col text-fg overflow-hidden">
        <TitleBar />
        <div className="flex-1 flex flex-col items-center justify-center gap-3 px-6 text-center">
          <p className="font-mono text-[11px] uppercase tracking-[0.2em] text-muted">Launcher idle</p>
          <h1 className="launcher-heading text-2xl">Minecraft is running</h1>
          {running.map(profile => (
            <div key={profile.id} className="flex items-center gap-2">
              <p className="font-mono text-xs text-fg">{profile.name}</p>
              <StopButton name={profile.name} stopping={phases[profile.id] === "stopping"}
                size={30} onClick={() => void stopProfile(profile)} />
            </div>
          ))}
          <p className="max-w-sm text-xs leading-relaxed text-muted">
            Weather, animations and background refreshes are paused so the game keeps the machine to
            itself. Everything comes back when the game exits.
          </p>
          <button type="button" onClick={() => setBrowsingWhilePlaying(true)}
            className="mt-1 rounded-xl bg-elevated px-4 py-2 text-xs font-semibold hover:bg-surface">
            Browse anyway
          </button>
        </div>
      </div>
    );
  }

  const selectedProfile =
    state.profiles.find((p) => p.id === selectedProfileId) ?? state.profiles[0];

  // One server join at a time: the ticket handoff file belongs to the
  // selected profile, so overlapping prepares could replace each other's
  // ticket before either launch starts. The native launch binds the
  // account explicitly and refreshes the ticket until the process starts,
  // so no ticket is fetched here ahead of the downloads.
  const handleServerJoin = async (server: CloudServer, address?: string) => {
    const profile = selectedProfile;
    if (!profile) {
      notify("Create a profile before joining a server.", undefined, { tone: "warning" });
      return;
    }
    if (serverJoinsInFlight.current.has(profile.id)) {
      notify("That profile is already joining a server.", undefined, { tone: "warning" });
      return;
    }
    serverJoinsInFlight.current.add(profile.id);
    try {
      const account = state.accounts.find(a => a.active && a.account_type === "offline" && !a.external_yggdrasil_url);
      if (!account) {
        notify("Select an offline account to join with a verified ticket. Joining without one.", undefined, { tone: "warning" });
      }
      await handleLaunch(profile, undefined, address, undefined,
        account ? { accountId: account.id, cloudServerId: server.id } : undefined);
    } finally {
      serverJoinsInFlight.current.delete(profile.id);
    }
  };

  const navItems: { id: "home" | "profiles" | "modrinth" | "accounts" | "settings" | "saves" | "servers"; label: string; icon: RepoIconName }[] = [
    { id: "home", label: "Home", icon: "home" },
    { id: "profiles", label: "Profiles", icon: "box" },
    { id: "modrinth", label: "Modrinth", icon: "compass" },
    { id: "accounts", label: "Wardrobe", icon: "user" },
    { id: "settings", label: "Settings", icon: "settings" },
    { id: "saves", label: "Saves", icon: "archive" },
    { id: "servers", label: "Servers", icon: "server" },
  ];
  const visibleNavItems = state.settings.cloud_api_base_url?.trim()
    ? navItems
    : navItems.filter(item => item.id !== "servers");

  const isWardrobeScreen = screen === "accounts";

  return (
    <div className="launcher-shell launcher-reveal relative isolate h-screen w-screen flex flex-col text-fg overflow-hidden">
      {(state.settings.custom_background_enabled ?? Boolean(state.settings.background_image)) && state.settings.background_image && (
        <div className="absolute inset-0 -z-10 overflow-hidden pointer-events-none" aria-hidden="true">
          <BackgroundMedia source={state.settings.background_image} options={state.settings} suspended={gameRunning}
            onError={() => notify("Background unavailable. Choose another file in Appearance.", undefined, {tone:"warning"})} />
        </div>
      )}
      <Weather settings={state?.settings} />
      {/* Custom Frameless TitleBar (Replaces Native OS Titlebar) */}
      <TitleBar><NotificationCenter/><AccountPicker state={state} onChange={setState}/></TitleBar>
      <div className="flex-1 min-h-0 flex overflow-hidden">
        {/* Left Navigation Dock */}
        <aside className="launcher-dock w-[3.75rem] md:w-44 shrink-0 flex flex-col justify-between p-2 md:p-3">
          <nav className="space-y-1">
            {visibleNavItems.map((item) => {
              const active =
                screen === item.id || (item.id === "profiles" && (screen === "profile" || screen === "modpacks"));
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setScreen(item.id)}
                  aria-label={item.label}
                  aria-current={active ? "page" : undefined}
                  className={`relative w-full flex items-center justify-center md:justify-start gap-2.5 px-3 py-2.5 rounded-xl text-xs font-medium transition-colors ${
                    active ? "text-fg" : "text-muted hover:text-fg"
                  }`}
                >
                  {active && (
                    <motion.div
                      layoutId="sidebarActivePill"
                      transition={INDICATOR_SPRING}
                      className="absolute inset-0 bg-elevated rounded-xl"
                    />
                  )}
                  <RepoIcon name={item.icon} className={`w-4 h-4 relative z-10 ${active ? "text-accent" : ""}`} />
                  <span className="hidden md:inline relative z-10">{item.label}</span>
                </button>
              );
            })}
          </nav>

          <button
            type="button"
            onClick={() => setPaletteOpen(true)}
            data-palette-trigger
            aria-haspopup="dialog"
            aria-keyshortcuts="Control+K Meta+K"
            className="w-full flex items-center justify-center md:justify-between px-3 py-2 rounded-xl bg-surface hover:bg-elevated text-xs text-muted hover:text-fg"
          >
            <span className="flex items-center gap-2">
              <Command className="w-3.5 h-3.5" />
              <span className="hidden md:inline">Search</span>
            </span>
            <kbd className="hidden md:inline font-mono text-[10px]">Ctrl+K</kbd>
          </button>
        </aside>

        {/* Main Content Area */}
        <div className="launcher-reveal-content flex min-w-0 flex-1 overflow-hidden">
        <main
          key={screen}
          className={
            isWardrobeScreen || screen === "map"
              ? "launcher-view flex-1 min-w-0 h-full overflow-hidden"
              : "launcher-view flex-1 min-w-0 h-full overflow-y-auto px-5 md:px-7 py-6"
          }
        >
          {screen === "map" && mapTarget ? (
            <Suspense fallback={<p role="status">Loading map…</p>}>
              <WorldMapView {...mapTarget} running={!!phases[mapTarget.profileId]}
                settings={state.settings} saveOptions={map_options => handleSaveSettings({ ...state.settings, map_options }, true)}
                back={() => {
                  setSelectedProfileId(mapTarget.profileId);
                  returnWorld.current = mapTarget.world;
                  setProfileInitialTab("worlds");
                  setScreen("profile");
                }} />
            </Suspense>
          ) : isWardrobeScreen ? (
            <Suspense
              fallback={<p role="status" className="p-6 text-sm text-muted">Loading wardrobe…</p>}
            >
              <WardrobeView
                state={state}
                onStateChange={setState}
                onRefresh={(id, next) => setState(prev => {
                  const refreshed = next.accounts.find(a => a.id === id);
                  if (!prev || !refreshed || !prev.accounts.some(a => a.id === id && a.active)) return prev;
                  const item = next.wardrobe.find(w => w.kind === "skin" && w.sha256 === refreshed.skin_sha256);
                  const capes = new Map(next.wardrobe.filter(w => w.kind === "cape").map(w => [w.sha256, w]));
                  const retained = prev.wardrobe.filter(w => !item || w.kind !== "skin" || w.sha256 !== item.sha256).map(w => {
                    if (w.kind !== "cape") return w;
                    const cached = capes.get(w.sha256);
                    capes.delete(w.sha256);
                    return cached?.cape_url ? {...w, cape_url: cached.cape_url} : w;
                  });
                  const wardrobe = [...capes.values(), ...(item ? [item] : []), ...retained];
                  return {...prev, wardrobe, accounts: prev.accounts.map(a => a.id === id ? {
                    ...a, skin_sha256: refreshed.skin_sha256, skin_variant: refreshed.skin_variant,
                    official_capes: refreshed.official_capes, official_cape_id: refreshed.official_cape_id,
                  } : a)};
                })}
                onToast={showToast}
                onReconnect={() => setScreen("settings")}
              />
            </Suspense>
          ) : (
            <Suspense fallback={<p role="status" className="p-6 text-sm text-muted">Loading…</p>}><div className="max-w-5xl mx-auto">
              {screen === "servers" && <ServersView
                state={state}
                selectedProfile={selectedProfile ?? null}
                playing={selectedProfile ? !!phases[selectedProfile.id] : false}
                onJoin={handleServerJoin} />}
              {screen === "home" && <HomeScreen profiles={state.profiles} playing={Object.keys(phases).length > 0}
                play={(profile, world, server) => void handleLaunch(profile, world, server)}
                openProfiles={() => setScreen("profiles")}
                openProfile={profile => {
                  setSelectedProfileId(profile.id);
                  setProfileInitialTab("overview");
                  setScreen("profile");
                }} />}
              {screen === "profiles" && (
                <StartScreen
                  profiles={state.profiles}
                  mcVersions={mcVersions}
                  versionsError={versionsError}
                  loadingVersions={loadingVersions}
                  onRetryVersions={() => void loadMcVersions()}
                  onLibraryChange={async () => { const latest = await LauncherBridge.getState(); setState(prev => prev && {...prev, profiles: latest.profiles}); }}
                  phases={phases}
                  onStopProfile={(p) => void stopProfile(p)}
                  onLaunchProfile={(p, world) => void handleLaunch(p, world)}
                  onSelectProfile={(p, initialTab = "overview") => {
                    setSelectedProfileId(p.id);
                    setProfileInitialTab(initialTab);
                    setScreen("profile");
                  }}
                  onOpenUniversalModrinth={() => setScreen("modpacks")}
                  onCreateProfile={async (created, folder) => {
                    const updated = await LauncherBridge.upsertProfile(created, folder);
                    setState((prev) =>
                      prev ? { ...prev, profiles: updated } : prev
                    );
                    setSelectedProfileId(created.id);
                    setProfileInitialTab("overview");
                    setScreen("profile");
                  }}
                />
              )}

              {screen === "profile" && selectedProfile && (
                <ProfileWorkspace
                  key={selectedProfile.id + ":" + launchSequence}
                  running={!!phases[selectedProfile.id]}
                  phase={phases[selectedProfile.id]}
                  onStop={() => void stopProfile(selectedProfile)}
                  profile={selectedProfile}
                  allProfiles={state.profiles}
                  accountSignal={state.accounts.map(account => `${account.id}:${account.active}`).join("|")}
                  logLines={profileLogs[selectedProfile.id] ?? []}
                  onOpenSaves={() => setScreen("saves")}
                  openMap={world => {
                    setMapTarget({profileId: selectedProfile.id, world});
                    setScreen("map");
                  }}
                  returnWorld={returnWorld}
                  initialTab={profileInitialTab}
                  mcVersions={mcVersions}
                  onBack={() => setScreen("profiles")}
                  onLaunch={(p) => void handleLaunch(p)}
                  onTrial={trial => handleLaunch(selectedProfile, undefined, undefined, trial)}
                  onSaveProfile={(updated) => {
                    // A second control may still be rendering the profile from before a pending save.
                    const changes = Object.entries(updated).filter(([key, value]) =>
                      JSON.stringify(value) !== JSON.stringify(selectedProfile[key as keyof Profile]));
                    const save = profileSaveQueue.current.then(async () => {
                      const latest = await LauncherBridge.getState();
                      const current = latest.profiles.find(p => p.id === updated.id);
                      if (!current) throw new Error("Profile no longer exists");
                      const profiles = await LauncherBridge.upsertProfile({ ...current, ...Object.fromEntries(changes) });
                      setState(prev => prev && { ...prev, profiles });
                    });
                    profileSaveQueue.current = save.catch(() => {});
                    return save;
                  }}
                  onDeleteProfile={async (id) => {
                    try {
                      const nextList = await LauncherBridge.deleteProfile(id);
                      setState((prev) =>
                        prev ? { ...prev, profiles: nextList } : prev
                      );
                      setSelectedProfileId(nextList[0]?.id ?? null);
                      setScreen("profiles");
                    } catch (err) {
                      showToast("Could not delete profile: " + String(err));
                    }
                  }}
                  onProfilesChanged={(profiles, created) => {
                    setState((prev) => (prev ? { ...prev, profiles } : prev));
                    if (created) {
                      setSelectedProfileId(created.id);
                    }
                  }}
                  onToast={showToast}
                />
              )}

              {(screen === "modrinth" || screen === "modpacks") && (
                <ModrinthBrowser
                  modpacksOnly={screen === "modpacks"}
                  onBack={screen === "modpacks" ? () => setScreen("profiles") : undefined}
                  scopedProfile={null}
                  profiles={state.profiles}
                  onProfilesChanged={(profiles, created) => {
                    setState((prev) => (prev ? { ...prev, profiles } : prev));
                    if (created) {
                      setSelectedProfileId(created.id);
                      setProfileInitialTab("overview");
                      setScreen("profile");
                    }
                  }}
                  onToast={showToast}
                />
              )}

              {screen === "saves" && <SavesView profiles={state.profiles} />}
              {screen === "settings" && (
                <SettingsView
                  settings={state.settings}
                  accounts={state.accounts}
                  onSaveSettings={handleSaveSettings}
                  onSaveAccent={async (color) => {
                    const settings = latestSettings.current;
                    if (settings) await handleSaveSettings({ ...settings, accent_color: color }, true);
                  }}
                  onSaveBackground={async (image, options) => {
                    const settings = latestSettings.current;
                    if (settings) await handleSaveSettings({ ...settings, ...options, background_image: image, custom_background_enabled: !!image }, true);
                  }}
                  onStateChange={setState}
                  onToast={showToast}
                />
              )}
            </div></Suspense>
          )}
        </main>
        </div>
      </div>

      {notesOpen && <Suspense fallback={null}><Changelog onClose={() => setNotesOpen(false)} /></Suspense>}
      {failures[0] && <CrashDialog key={failures[0].id}
        failure={failures[0]} dismiss={() => setFailures(previous => previous.slice(1))}/>}
      {/* Command Palette */}
      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        profiles={state.profiles}
        accounts={state.accounts}
        onLaunchProfile={(p) => void handleLaunch(p)}
        onWorld={(profileId, world) => {
          setSelectedProfileId(profileId);
          setMapTarget({profileId, world});
          setScreen("map");
        }}
        onOpenProfileTab={(p, tab) => {
          setSelectedProfileId(p.id);
          setProfileInitialTab(tab);
          setScreen("profile");
        }}
        onNavigate={(target) =>
          setScreen(
            target as "home" | "profiles" | "profile" | "modpacks" | "modrinth" | "accounts" | "settings" | "saves"
          )
        }
        onSwitchAccount={async (id) => {
          try {
            setState(await LauncherBridge.setActiveAccount(id));
          } catch (err) {
            notify(String(err), undefined, {tone: "error"});
          }
        }}
        theme={state.settings.theme}
        customBackground={(state.settings.custom_background_enabled ?? Boolean(state.settings.background_image)) && Boolean(state.settings.background_image)}
        onSetTheme={(theme) =>
          void handleSaveSettings({
            ...state.settings,
            theme,
            custom_background_enabled: false,
          })
        }
      />

      {/* `twilight-toasts` is a custom element, and React writes `className` on
          one of those as a literal className attribute — no `.launcher-toasts`
          rule can match that, so the stack fell back to static layout and sat
          full width at the bottom of the window. The class is put on the node
          itself, which no React version can rename. */}
      {React.createElement("twilight-toasts", {
        ref: (node: ToastStack | null) => {
          toastStack.current = node;
          node?.classList.add("launcher-toasts");
        },
      })}
    </div>
  );
};

export default App;

