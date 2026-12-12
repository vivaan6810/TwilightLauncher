import { Changelog } from "./components/Changelog";
import { CrashDialog, type LaunchFailure } from "./components/CrashDialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AccountPicker } from "./components/AccountPicker";
import React, { Suspense, useEffect, useRef, useState } from "react";
import { ToastStack } from "./components/ToastStack";
import "./components/ToastStack";
import { motion } from "framer-motion";
import { Bell, History, X, Command } from "lucide-react";
import { RepoIcon, type RepoIconName } from "./components/RepoIcon";
import { accentRgb, readableAccentText } from "./lib/accent";
import { isTauriDesktop, LauncherBridge } from "./lib/bridge";
import {
  INDICATOR_SPRING,
  type LauncherSettings,
  type LauncherStateSnapshot,
  type MinecraftVersionEntry,
  type Profile,
} from "./types/launcher";
import { SavesView } from "./components/WorldSaves";
import { AccountWelcome } from "./components/AccountWelcome";
import { TitleBar } from "./components/TitleBar";
import { CommandPalette } from "./components/CommandPalette";
import { HomeScreen } from "./components/HomeScreen";
import { StartScreen } from "./components/StartScreen";
const ProfileWorkspace = React.lazy(() => import("./components/ProfileWorkspace").then(m => ({default:m.ProfileWorkspace})));
const ModrinthBrowser = React.lazy(() => import("./components/ModrinthBrowser").then(m => ({default:m.ModrinthBrowser})));
const SettingsView = React.lazy(() => import("./components/SettingsView").then(m => ({default:m.SettingsView})));

const Statistics = React.lazy(() => import("./components/Statistics").then(m=>({default:m.Statistics})));
const WardrobeView = React.lazy(() => import("./components/WardrobeView"));

export const App: React.FC = () => {
  const [skippedAccounts, setSkippedAccounts] = useState(false);
  const [state, setState] = useState<LauncherStateSnapshot | null>(null);
  const [initError, setInitError] = useState<string | null>(null);
  const [loadingState, setLoadingState] = useState(false);
  const [mcVersions, setMcVersions] = useState<MinecraftVersionEntry[]>([]);
  const [versionsError, setVersionsError] = useState<string | null>(null);
  const [loadingVersions, setLoadingVersions] = useState(false);
  const [screen, setScreen] = useState<
    "home" | "profiles" | "profile" | "modrinth" | "accounts" | "settings" | "saves" | "statistics"
  >("home");
  const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
  const [profileInitialTab, setProfileInitialTab] = useState("overview");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const toastStack = useRef<ToastStack>(null);
  const [notifications, setNotifications] = useState<{id: number; text: string; time: string}[]>([]);
  const noticeId = useRef(0);
  const [noticesOpen, setNoticesOpen] = useState(false);
  const [launchSequence, setLaunchSequence] = useState(0);
  const [profileLogs, setProfileLogs] = useState<Record<string, string[]>>({});
  const [failures, setFailures] = useState<LaunchFailure[]>([]);
  const [phases, setPhases] = useState<Record<string, "preparing" | "running" | "stopping">>({});
  const launchingProfiles = useRef(new Map<string, symbol>());
  const profileSaveQueue = useRef(Promise.resolve());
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
      setMcVersions(m.versions);
    } catch (err) {
      setVersionsError(String(err));
    } finally {
      setLoadingVersions(false);
    }
  };

  useEffect(() => {
    void loadLauncherState();
    void loadMcVersions();
  }, []);

  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  const showToast = (msg: string) => {
    const entry = {id: ++noticeId.current, text: msg, time: new Date().toLocaleTimeString()};
    setNotifications(prev => [entry, ...prev].slice(0, 100));
    toastStack.current?.push(msg);
  };

  // Messages the backend raises outside a command (for example a keychain migration problem).
  const noticeToast = useRef(showToast);
  noticeToast.current = showToast;
  useEffect(() => {
    if (!isTauriDesktop()) return;
    const collect = () => invoke<string[]>("take_launcher_notices")
      .then(notices => notices.forEach(notice => noticeToast.current(notice)))
      .catch(() => {});
    void collect();
    const stop = listen("twilight://notices", () => void collect());
    return () => { void stop.then(unlisten => unlisten()); };
  }, []);

  const handleSaveSettings = async (nextSettings: LauncherSettings, reportInSettings = false) => {
    try {
      if (!state) return;
      const saved = await LauncherBridge.updateSettings(nextSettings, state.settings);
      document.documentElement.setAttribute("data-theme", saved.theme);
      setState((prev) => (prev ? { ...prev, settings: saved } : prev));
    } catch (err) {
      if (reportInSettings) throw err;
      showToast(String(err));
    }
  };

  const handleLaunch = async (profile: Profile, world?: string, server?: string) => {
    if (!state || launchingProfiles.current.has(profile.id)) return;
    if (profile.horizon && !state.accounts.some(account => account.id.startsWith("horizon:"))) {
      setScreen("settings");
      showToast("Sign in with Microsoft to play Rust Edition.");
      return;
    }
    if (!state.accounts.length && !profile.horizon) {
      setSkippedAccounts(false);
      return;
    }
    const session = Symbol(profile.id);
    launchingProfiles.current.set(profile.id, session);
    setPhases(previous => ({ ...previous, [profile.id]: "preparing" }));
    setSelectedProfileId(profile.id);
    setProfileInitialTab("logs");
    setLaunchSequence(n => n + 1);
    setScreen("profile");
    setProfileLogs(previous => ({ ...previous, [profile.id]: [`Preparing ${profile.name}…`] }));
    const tail: string[] = [`Preparing ${profile.name}…`];
    const appendLog = (line: string) => {
      if (launchingProfiles.current.get(profile.id) !== session) return;
      tail.push(line.slice(0, 2048));
      if (tail.length > 400) tail.shift();
      setProfileLogs(previous => ({
        ...previous,
        [profile.id]: [...(previous[profile.id] ?? []).slice(-1499), line.slice(0, 8192)],
      }));
    };

    const report = async (title: string, detail: string) => {
      const failure: LaunchFailure = { id: crypto.randomUUID(), title, profile: profile.name, profileId: profile.id, detail };
      try {
        failure.logId = await invoke<string>("save_failure_log", {
          content: [new Date().toISOString(), profile.name, ...tail, detail].join("\n")
        });
      } catch (err) { failure.logError = "Could not save the local log: " + String(err); }
      try {
        failure.diagnosis = await LauncherBridge.diagnoseCrash([...tail, detail].join("\n"));
      } catch { /* Keep the crash dialog useful when analysis is unavailable. */ }
      setFailures(previous => [...previous, failure]);
    };
    try {
      const desktop = isTauriDesktop();
      showToast(desktop ? `Preparing ${profile.name}` : `Previewing launch for ${profile.name}`);
      const exitCode = await LauncherBridge.launchProfile(profile.id, appendLog, () => {
        if (launchingProfiles.current.get(profile.id) === session) setPhases(previous => ({ ...previous, [profile.id]: "running" }));
      }, world, server);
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
    } catch (err) {
      appendLog(`Launch failed: ${err}`);
      if (isTauriDesktop()) await report(profile.horizon ? "Rust Edition failed to launch" : "Minecraft failed to launch", String(err));
      else showToast(String(err));
    } finally {
      launchingProfiles.current.delete(profile.id);
      setPhases(previous => { const next = { ...previous }; delete next[profile.id]; return next; });
    }
  };

  if (!state) {
    return (
      <div className="launcher-shell h-screen w-screen flex flex-col text-fg overflow-hidden">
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

  if (!state.accounts.length && !skippedAccounts) {
    return <AccountWelcome onAccount={setState} onSkip={() => setSkippedAccounts(true)} />;
  }

  const selectedProfile =
    state.profiles.find((p) => p.id === selectedProfileId) ?? state.profiles[0];

  const navItems: { id: "home" | "profiles" | "modrinth" | "accounts" | "settings" | "statistics" | "saves"; label: string; icon: RepoIconName }[] = [
    { id: "home", label: "Home", icon: "home" },
    { id: "profiles", label: "Profiles", icon: "minecraft" },
    { id: "modrinth", label: "Modrinth", icon: "compass" },
    { id: "accounts", label: "Wardrobe", icon: "user" },
    { id: "settings", label: "Settings", icon: "settings" },
    { id: "statistics", label: "Statistics", icon: "chart-column-big" },
    { id: "saves", label: "Saves", icon: "archive" },
  ];

  const isWardrobeScreen = screen === "accounts";

  return (
    <div className="launcher-shell launcher-reveal relative isolate h-screen w-screen flex flex-col text-fg overflow-hidden">
      {(state.settings.custom_background_enabled ?? Boolean(state.settings.background_image)) && state.settings.background_image && (
        <div className="absolute inset-0 -z-10 overflow-hidden pointer-events-none" aria-hidden="true">
          <img src={state.settings.background_image} alt="" className="h-full w-full object-cover"
            style={{ filter: `blur(${Math.min(32, Math.max(0, state.settings.background_blur ?? 0))}px)`, transform: "scale(1.12)" }} />
          <div className="absolute inset-0 bg-bg/65" />
        </div>
      )}
      {/* Custom Frameless TitleBar (Replaces Native OS Titlebar) */}
      <TitleBar><button aria-label="Notifications" aria-expanded={noticesOpen} onClick={() => setNoticesOpen(v => !v)} className="flex items-center gap-1 rounded-lg px-2 py-1 text-muted hover:bg-elevated"><Bell size={15}/>{notifications.length > 0 && <small>{notifications.length}</small>}</button><AccountPicker state={state} onChange={setState}/></TitleBar>
      {noticesOpen && <section aria-label="Notification history" className="absolute right-2 top-10 z-50 max-h-[65vh] w-80 max-w-[95vw] overflow-auto rounded-2xl bg-surface p-4 shadow-2xl">
        <div className="flex justify-between"><strong>Notifications</strong><button aria-label="Close notifications" onClick={() => setNoticesOpen(false)}><X size={16}/></button></div>
        {notifications.length ? notifications.map(n => <div key={n.id} className="mt-3 rounded-xl bg-elevated p-3 text-xs break-words"><time className="block text-muted">{n.time}</time>{n.text}</div>) : <p className="mt-3 text-sm text-muted">No notifications yet.</p>}
      </section>}

      <div className="flex-1 min-h-0 flex overflow-hidden">
        {/* Left Navigation Dock */}
        <aside className="launcher-dock w-[3.75rem] md:w-44 shrink-0 flex flex-col justify-between p-2 md:p-3">
          <nav className="space-y-1">
            {navItems.map((item) => {
              const active =
                screen === item.id || (item.id === "profiles" && screen === "profile");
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
            <button type="button" onClick={() => setChangelogOpen(true)} aria-label="Changelog"
              className="flex w-full items-center justify-center gap-2.5 rounded-xl px-3 py-2.5 text-xs font-medium text-muted hover:bg-elevated hover:text-fg md:justify-start">
              <History className="h-4 w-4 shrink-0" />
              <span className="hidden md:inline">Changelog</span>
            </button>
          </nav>

          <button
            type="button"
            onClick={() => setPaletteOpen(true)}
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
            isWardrobeScreen
              ? "launcher-view flex-1 min-w-0 h-full overflow-hidden"
              : "launcher-view flex-1 min-w-0 h-full overflow-y-auto px-5 md:px-7 py-6"
          }
        >
          {isWardrobeScreen ? (
            <Suspense
              fallback={
                <div className="w-full h-full flex items-center justify-center font-mono text-xs text-muted">
                  Loading...
                </div>
              }
            >
              <WardrobeView
                state={state}
                onStateChange={setState}
                onRefresh={(id, next) => setState(prev => {
                  const refreshed = next.accounts.find(a => a.id === id);
                  if (!prev || !refreshed || !prev.accounts.some(a => a.id === id && a.active)) return prev;
                  const item = next.wardrobe.find(w => w.kind === "skin" && w.sha256 === refreshed.skin_sha256);
                  const wardrobe = item ? [item, ...prev.wardrobe.filter(w => w.kind !== item.kind || w.sha256 !== item.sha256)] : prev.wardrobe;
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
            <Suspense fallback={<span role="status">Loading…</span>}><div className="max-w-5xl mx-auto">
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
                  onLaunchProfile={(p, world) => void handleLaunch(p, world)}
                  onSelectProfile={(p, initialTab = "overview") => {
                    setSelectedProfileId(p.id);
                    setProfileInitialTab(initialTab);
                    setScreen("profile");
                  }}
                  onOpenUniversalModrinth={() => setScreen("modrinth")}
                  onCreateProfile={async (created) => {
                    const updated = await LauncherBridge.upsertProfile(created);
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
                  onStop={async () => {
                    const id = selectedProfile.id;
                    const session = launchingProfiles.current.get(id);
                    setPhases(previous => ({ ...previous, [id]: "stopping" }));
                    try { await invoke("stop_profile", { profileId: id }); }
                    catch (err) {
                      if (session && launchingProfiles.current.get(id) === session) setPhases(previous => ({ ...previous, [id]: "running" }));
                      showToast(String(err));
                    }
                  }}
                  profile={selectedProfile}
                  allProfiles={state.profiles}
                  accountSignal={state.accounts.map(account => `${account.id}:${account.active}`).join("|")}
                  logLines={profileLogs[selectedProfile.id] ?? []}
                  initialTab={profileInitialTab}
                  mcVersions={mcVersions}
                  onBack={() => setScreen("profiles")}
                  onLaunch={(p) => void handleLaunch(p)}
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
                    const nextList = await LauncherBridge.deleteProfile(id);
                    setState((prev) =>
                      prev ? { ...prev, profiles: nextList } : prev
                    );
                    setSelectedProfileId(nextList[0]?.id ?? null);
                    setScreen("profiles");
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

              {screen === "modrinth" && (
                <ModrinthBrowser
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

              {screen === "statistics" && <Statistics profiles={state.profiles} />}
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
                  onSaveBackground={async (image, blur) => {
                    const settings = latestSettings.current;
                    if (settings) await handleSaveSettings({ ...settings, background_image: image, background_blur: blur }, true);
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

      {changelogOpen && <Changelog onClose={() => setChangelogOpen(false)} />}
      {failures[0] && <CrashDialog key={failures[0].id}
        failure={failures[0]} dismiss={() => setFailures(previous => previous.slice(1))}/>}
      {/* Command Palette */}
      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        profiles={state.profiles}
        accounts={state.accounts}
        onLaunchProfile={(p) => void handleLaunch(p)}
        onOpenProfileTab={(p, tab) => {
          setSelectedProfileId(p.id);
          setProfileInitialTab(tab);
          setScreen("profile");
        }}
        onNavigate={(target) =>
          setScreen(
            target as "home" | "profiles" | "profile" | "modrinth" | "accounts" | "settings" | "saves" | "statistics"
          )
        }
        onSwitchAccount={async (id) => {
          try {
            setState(await LauncherBridge.setActiveAccount(id));
          } catch (err) {
            showToast(String(err));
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

      {React.createElement("twilight-toasts", { ref: toastStack, className: "launcher-toasts" })}
    </div>
  );
};

export default App;

