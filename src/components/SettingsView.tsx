import { beginActivity } from "../lib/notifications";
import { TwilightSignIn } from "./TwilightSignIn";
import { Changelog } from "./Changelog";
import { invoke } from "@tauri-apps/api/core";
import { MicrosoftSignIn } from "./MicrosoftSignIn";
import React, { useEffect, useRef, useState } from "react";
import { AccentSettings } from "./AccentSettings";
import { BackgroundSettings } from "./BackgroundSettings";
import { RubberSegment } from "./RubberSegment";
import { SquishSwitch } from "./SquishSwitch";
import { ArrowLeft, Check, ChevronRight, Download, Palette, Plus, Trash2 } from "lucide-react";
import { UninstallDialog } from "./UninstallDialog";
import { isTauriDesktop, LauncherBridge, offlineNameError, type LinuxGamingStatus } from "../lib/bridge";
import {
  type Account,
  type JavaRuntimeInfo,
  type LauncherSettings,
  type LauncherStateSnapshot,
  type WindowLaunchAction,
} from "../types/launcher";

interface Props {
  settings: LauncherSettings;
  accounts: Account[];
  onSaveSettings: (next: LauncherSettings) => Promise<void>;
  onSaveAccent: (color: string | null) => Promise<void>;
  onSaveBackground: (image: string | null, options: import("../lib/background").BackgroundOptions) => Promise<void>;
  onStateChange: (next: LauncherStateSnapshot) => void;
  onToast: (msg: string) => void;
}

/** What this machine offers one Linux toggle, or nothing when it was not read. */
function linuxHint(status: LinuxGamingStatus | null, key: string): string {
  if (!status) return "";
  switch (key) {
    case "mangohud":
      return status.mangohud ? "mangohud found" : "mangohud is not installed, so this does nothing";
    case "feral_gamemode":
      return status.gamemoderun ? "gamemoderun found" : "gamemoderun is not installed, so this does nothing";
    case "wayland_native_glfw":
      if (!status.wayland_session) return "This session is not Wayland";
      return status.wayland_glfw ? "Wayland GLFW found" : "No Wayland-capable GLFW found";
    case "discrete_gpu_dri_prime":
      return status.nvidia_driver ? "NVIDIA driver loaded: with both GPU switches on, NVIDIA wins" : "No NVIDIA driver loaded";
    case "nvidia_prime_offload":
      return status.nvidia_driver ? "NVIDIA driver loaded" : "No NVIDIA driver loaded, so this does nothing";
    default:
      return "";
  }
}

const LAUNCH_ACTIONS: { id: WindowLaunchAction; label: string }[] = [
  { id: "minimize", label: "Minimize" },
  { id: "keep_open", label: "Keep Open" },
  { id: "minimize_to_tray", label: "Tray" },
  { id: "close", label: "Close" },
];

export const SettingsView: React.FC<Props> = ({
  settings,
  accounts,
  onSaveSettings,
  onSaveAccent,
  onSaveBackground,
  onStateChange,
  onToast,
}) => {
  const [appearance, setAppearance] = useState(false);
  // What the Linux toggles can reach here. Read once, because the answer only
  // changes when the user installs something.
  const [linux, setLinux] = useState<LinuxGamingStatus | null>(null);
  const [linuxUnread, setLinuxUnread] = useState(false);
  const appearanceLink = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!isTauriDesktop()) return;
    let active = true;
    LauncherBridge.linuxGamingStatus()
      .then(status => { if (active) setLinux(status); })
      .catch(() => { if (active) setLinuxUnread(true); });
    return () => { active = false; };
  }, []);
  const backLink = useRef<HTMLButtonElement>(null);
  const navigating = useRef(false);
  React.useLayoutEffect(() => {
    if (!navigating.current) return;
    navigating.current = false;
    const link = appearance ? backLink.current : appearanceLink.current;
    link?.closest(".launcher-view")?.scrollTo(0, 0);
    link?.focus({ preventScroll: true });
  }, [appearance]);

  function showAppearance(open: boolean) {
    navigating.current = true;
    setAppearance(open);
  }

  const [platform, setPlatform] = useState<string | null>(() => isTauriDesktop() ? null : /Linux/i.test(navigator.platform) ? "linux" : null);
  useEffect(() => {
    if (!isTauriDesktop()) return;
    let active = true;
    void invoke<string>("launcher_platform").then(value => { if (active) setPlatform(value); }).catch(() => {});
    void invoke<boolean>("can_uninstall_launcher").then(value => { if (active) setCanUninstall(value); }).catch(() => {});
    return () => { active = false; };
  }, []);
  const [javas, setJavas] = useState<JavaRuntimeInfo[]>([]);
  const [javaMajors, setJavaMajors] = useState<number[]>([8, 17, 21, 25]);
  const [installingJavaMajors, setInstallingJavaMajors] = useState<number[]>([]);
  const [clientId, setClientId] = useState(settings.microsoft_client_id ?? "");
  const [savingId, setSavingId] = useState(false);
  const [cloudEndpoint, setCloudEndpoint] = useState(settings.cloud_api_base_url ?? "");
  const [savingEndpoint, setSavingEndpoint] = useState(false);
  const [offlineName, setOfflineName] = useState("");
  const [addingOffline, setAddingOffline] = useState(false);
  const [busyAccountId, setBusyAccountId] = useState<string | null>(null);
  const [canRestorePreviousVersion, setCanRestorePreviousVersion] = useState(false);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [canUninstall, setCanUninstall] = useState(false);
  const [uninstallOpen, setUninstallOpen] = useState(false);
  const [uninstallBusy, setUninstallBusy] = useState(false);
  const restoreAvailabilityRevision = useRef(0);
  // Bumped whenever a portable Java install succeeds, so an older inventory read
  // cannot overwrite the runtime that install added.
  const javaRevision = useRef(0);

  useEffect(() => {
    if (!isTauriDesktop()) return;
    let active = true;
    const updateAvailability = (event: Event) => {
      if (event instanceof CustomEvent && typeof event.detail === "boolean") {
        restoreAvailabilityRevision.current += 1;
        setCanRestorePreviousVersion(event.detail);
      }
    };
    window.addEventListener("twilight:restore-availability", updateAvailability);
    const queryRevision = restoreAvailabilityRevision.current;
    void invoke<boolean>("can_restore_appimage")
      .then(value => {
        if (active && restoreAvailabilityRevision.current === queryRevision) {
          setCanRestorePreviousVersion(value);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      window.removeEventListener("twilight:restore-availability", updateAvailability);
    };
  }, []);

  useEffect(() => {
    let active = true;
    LauncherBridge.listPortableJavas()
      .then((list) => {
        if (active) setJavas(list);
      })
      .catch(() => {});
    LauncherBridge.listAvailableJavaMajors()
      .then((majors) => {
        if (active && majors.length > 0) setJavaMajors(majors);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const invalidOffline = offlineNameError(offlineName, accounts);
  const handleAddOffline = async () => {
    if (addingOffline) return;
    const clean = offlineName.trim();
    if (invalidOffline) return;
    setAddingOffline(true);
    try {
      const next = await LauncherBridge.createOfflineAccount(clean, null);
      onStateChange(next);
      setOfflineName("");
      onToast(`Added ${clean}`);
    } catch (err) {
      onToast(String(err));
    } finally {
      setAddingOffline(false);
    }
  };

  const handleActivateAccount = async (accountId: string) => {
    if (busyAccountId) return;
    setBusyAccountId(accountId);
    try {
      const next = await LauncherBridge.setActiveAccount(accountId);
      onStateChange(next);
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyAccountId(null);
    }
  };

  const handleRemoveAccount = async (accountId: string) => {
    if (busyAccountId) return;
    // A single misclick used to drop the saved sign-in, and getting it back means
    // going through the whole Microsoft flow again.
    const name = accounts.find(account => account.id === accountId)?.username ?? "this account";
    if (!window.confirm(`Remove ${name} from Twilight Launcher?`)) return;
    setBusyAccountId(accountId);
    try {
      const next = await LauncherBridge.removeAccount(accountId);
      onStateChange(next);
    } catch (err) {
      onToast(String(err));
      try { onStateChange(await LauncherBridge.getState()); } catch { /* Retain the last known state. */ }
    } finally {
      setBusyAccountId(null);
    }
  };

  const handleUninstall = async (deleteData: boolean) => {
    if (uninstallBusy) return;
    setUninstallBusy(true);
    try {
      await invoke("uninstall_launcher", { deleteData });
      if (deleteData) {
        try { localStorage.clear(); sessionStorage.clear(); } catch { /* Browser storage may be unavailable. */ }
      }
      onToast(deleteData ? "Uninstall started. Launcher data will be removed." : "Uninstall started. Launcher data will be kept.");
    } catch (error) {
      onToast(String(error));
      setUninstallBusy(false);
    }
  };

  return (
    <>
    <div hidden={!appearance} className="enter-rise max-w-3xl space-y-6 pb-8">
      <div className="flex items-center gap-3">
        <button ref={backLink} type="button" onClick={() => showAppearance(false)}
          aria-label="Back to Settings" className="rounded-lg bg-surface p-2 hover:bg-elevated">
          <ArrowLeft size={16} aria-hidden="true" />
        </button>
        <h2 className="text-lg font-semibold tracking-tight">Appearance</h2>
      </div>
      <AccentSettings color={settings.accent_color} onSave={onSaveAccent} />
      <BackgroundSettings settings={settings} onSave={onSaveBackground} onModeChange={mode =>
        onSaveSettings({ ...settings, theme: mode === "custom" ? settings.theme : mode, custom_background_enabled: mode === "custom" })} />
      <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">Seasonal details</h3>
        <div className="settings-card">
          {([
            ["weather_particles", "Falling weather"],
            ["weather_ground", "Ground accumulation"],
            ["weather_robot", "Cleaning robot"],
            ["weather_interactions", "Robot interactions"],
            ["weather_cottage", "Seasonal cottage"],
            ["weather_tree", "Seasonal tree"],
          ] as const).map(([key, label]) => (
            <div key={key} className="settings-row">
              <span className="text-xs font-medium">{label}</span>
              <SquishSwitch label={label} checked={settings[key] ?? true}
                onChange={checked => void onSaveSettings({ ...settings, [key]: checked })} />
            </div>
          ))}
        </div>
      </section>
    </div>
    <div hidden={appearance} className="enter-rise max-w-3xl space-y-6 pb-8">
      <h2 className="text-lg font-semibold tracking-tight">Settings</h2>
      <button ref={appearanceLink} type="button" onClick={() => showAppearance(true)}
        aria-label="Appearance" aria-describedby="appearance-summary"
        className="pressable flex w-full items-center gap-3 rounded-2xl bg-surface px-5 py-4 text-left hover:bg-elevated">
        <Palette size={18} aria-hidden="true" className="text-muted" />
        <span className="flex-1">
          <span className="block text-sm font-medium">Appearance</span>
          <span id="appearance-summary" className="block text-xs text-muted">Accent colour, backgrounds and seasonal details</span>
        </span>
        <ChevronRight size={16} aria-hidden="true" className="text-muted" />
      </button>

      <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">
          Accounts
        </h3>
        <div className="settings-card">
          {accounts.map((acct) => (
            <div
              key={acct.id}
              className="settings-row"
            >
              <div className="flex items-center gap-2.5 min-w-0">
                <span className="text-xs font-semibold truncate">{acct.username}</span>
                <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-elevated border border-border text-muted uppercase">
                  {acct.account_type === "microsoft" ? "Java" : "Offline"}
                </span>
                {acct.secrets_in_file && (
                  <span className="text-xs text-amber-400">
                    Sign-in tokens are stored in state-v2.json. Unlock your system keychain and restart Twilight.
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2">
                {acct.active ? (
                  <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-fg text-bg text-[11px] font-semibold">
                    <Check className="w-3 h-3" /> Active
                  </span>
                ) : (
                  <button
                    type="button"
                    disabled={busyAccountId === acct.id}
                    onClick={() => void handleActivateAccount(acct.id)}
                    className="px-2.5 py-1 rounded-lg bg-elevated border border-border text-[11px] font-medium hover:border-fg/40 disabled:opacity-45"
                  >
                    Use
                  </button>
                )}

                {accounts.length > 1 && (
                  <button
                    type="button"
                    disabled={busyAccountId === acct.id}
                    aria-label={`Remove ${acct.username}`}
                    onClick={() => void handleRemoveAccount(acct.id)}
                    className="p-1.5 rounded-lg text-muted hover:text-fg hover:bg-elevated disabled:opacity-45"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
            </div>
          ))}

          {/* Add Offline Account Row */}
          <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">Offline Account</span>
            <div className="flex items-center gap-2">
              <input
                aria-label="Offline account username" aria-invalid={!!offlineName && !!invalidOffline} aria-describedby="offline-hint"
                value={offlineName}
                disabled={addingOffline}
                onChange={(e) => setOfflineName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void handleAddOffline();
                }}
                placeholder="Username"
                className="w-44 px-3 py-1.5 rounded-lg bg-elevated border border-border text-xs text-fg focus:outline-none focus:border-fg disabled:opacity-50"
              />
              <button
                type="button"
                disabled={addingOffline || !!invalidOffline}
                onClick={() => void handleAddOffline()}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-fg text-bg text-xs font-semibold disabled:opacity-50"
              >
                <Plus className="w-3.5 h-3.5" /> {addingOffline ? "Adding…" : "Add"}
              </button>
            </div>
            <p id="offline-hint" aria-live="polite" className="w-full text-xs text-muted empty:hidden">{offlineName && invalidOffline}</p>
          </div>

          <details className="px-5 py-2 text-xs">
            <summary className="cursor-pointer text-muted">Use a separate Java client registration</summary>
            <form className="mt-2 flex gap-2" onSubmit={async event => {
              event.preventDefault();
              setSavingId(true);
              try {
                await onSaveSettings({...settings, microsoft_client_id: clientId.trim() || null});
              } catch (error) { onToast(String(error)); }
              finally { setSavingId(false); }
            }}>
              <input aria-label="Public Microsoft application ID" placeholder="Use launcher default" value={clientId}
                onChange={e => setClientId(e.target.value.trim())} pattern="[0-9A-Fa-f]{8}(-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}"
                className="min-w-0 flex-1 rounded-lg bg-elevated px-3 py-2" />
              <button disabled={savingId || clientId === (settings.microsoft_client_id ?? "")}>Save</button>
            </form>
            <div className="mt-2"><MicrosoftSignIn label="Sign in for Java only" onAccount={onStateChange} /></div>
          </details>

          <details className="px-5 py-2 text-xs">
            <summary className="cursor-pointer text-muted">Cloud account API endpoint</summary>
            <form className="mt-2 flex gap-2" onSubmit={async event => {
              event.preventDefault();
              const endpoint = cloudEndpoint.trim().replace(/\/+$/, "");
              if (endpoint) {
                let valid = false;
                try {
                  const url = new URL(endpoint);
                  const local = ["localhost", "127.0.0.1", "::1"].includes(url.hostname);
                  valid = (url.protocol === "https:" || (url.protocol === "http:" && local))
                    && !url.username && !url.password && !url.search && !url.hash;
                } catch { valid = false; }
                if (!valid) {
                  onToast("Enter an https:// API endpoint. http:// is allowed only on localhost.");
                  return;
                }
              }
              setSavingEndpoint(true);
              try {
                await onSaveSettings({...settings, cloud_api_base_url: endpoint || null});
                onToast(endpoint ? "Cloud API endpoint saved." : "Cloud accounts turned off.");
              } catch (error) { onToast(String(error)); }
              finally { setSavingEndpoint(false); }
            }}>
              <input aria-label="Cloud account API endpoint" placeholder="Not configured (cloud accounts off)"
                className="min-w-0 flex-1 rounded-lg bg-elevated px-3 py-2"
                value={cloudEndpoint} onChange={e => setCloudEndpoint(e.target.value)} />
              <button disabled={savingEndpoint || cloudEndpoint === (settings.cloud_api_base_url ?? "")}>Save</button>
            </form>
            <p className="mt-1 text-muted">Leave empty to hide cloud linking. HTTPS is required; http://localhost works for local development. Offline and Microsoft accounts keep working without it.</p>
          </details>
          <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">Minecraft account · Java and Rust Edition</span>
            <TwilightSignIn onAccount={onStateChange} />
          </div>
        </div>
      </section>

      {/* GENERAL & WINDOW (Vertical Line Format) */}
      <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">
          Window & Launch
        </h3>
        <div className="settings-card">
          <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">On Launch</span>
            <RubberSegment
              label="On Launch"
              items={LAUNCH_ACTIONS.map(({ id, label }) => ({ value: id, label }))}
              value={settings.window_launch_action}
              onChange={(value) => void onSaveSettings({ ...settings, window_launch_action: value })}
            />
          </div>

          <div className="settings-row">
              <span className="text-xs font-medium">Fullscreen on Launch</span>
              <SquishSwitch label="Fullscreen on Launch"
              checked={settings.auto_fullscreen}
              onChange={(checked) =>
                void onSaveSettings({ ...settings, auto_fullscreen: checked })
              }
              />
            </div>

          <div className="settings-row">
              <span className="text-xs font-medium">Restore Window on Exit</span>
              <SquishSwitch label="Restore Window on Exit"
              checked={settings.restore_on_game_close}
              onChange={(checked) =>
                void onSaveSettings({
                  ...settings,
                  restore_on_game_close: checked,
                })
              }
              />
            </div>
        </div>
      </section>

      {/* JAVA RUNTIMES (Vertical Line Format) */}
      <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">
          Java
        </h3>
        <div className="settings-card">
          {Array.from(new Set([...javaMajors, ...javas.map((j) => j.major_version)]))
            .sort((a, b) => a - b)
            .map((major) => {
              const installed = javas.find((j) => j.major_version === major);
              const busy = installingJavaMajors.includes(major);
              return (
                <div
                  key={major}
                  className="settings-row"
                >
                  <div className="flex items-center gap-2.5">
                    <span className="text-xs font-medium font-mono">
                      OpenJDK {major}
                    </span>
                    {installed && (
                      <span className="text-[11px] font-mono text-muted">
                        {installed.version_string}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={async () => {
                      if (installingJavaMajors.includes(major)) return;
                      setInstallingJavaMajors((prev) => [...prev, major]);
                      const finish = beginActivity(`Installing OpenJDK ${major}`);
                      try {
                        const info = await LauncherBridge.installPortableJava(major);
                        javaRevision.current++;
                        setJavas((prev) => [
                          ...prev.filter((x) => x.major_version !== major),
                          info,
                        ]);
                        onToast(`OpenJDK ${major} ready`);
                      } catch (err) {
                        onToast(String(err));
                        // An interrupted download can still leave files behind, so
                        // show what the launcher actually has instead of the list
                        // from before the attempt. The revision check discards a
                        // snapshot taken before a concurrent install finished, and an
                        // empty answer is skipped because the native scanner reports
                        // an unreadable Java folder as an empty list rather than as
                        // an error.
                        const revision = javaRevision.current;
                        try {
                          const list = await LauncherBridge.listPortableJavas();
                          if (list.length && revision === javaRevision.current) setJavas(list);
                        } catch {
                          /* Keep the current list when it cannot be read. */
                        }
                      } finally {
                        finish();
                        setInstallingJavaMajors((prev) =>
                          prev.filter((m) => m !== major)
                        );
                      }
                    }}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-fg text-bg text-xs font-medium disabled:opacity-50"
                  >
                    <Download className="w-3 h-3" />{" "}
                    {busy ? "Working..." : installed ? "Verify" : "Install"}
                  </button>
                </div>
              );
            })}
        </div>
      </section>

      {platform === "linux" && <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">
          Linux
        </h3>
        {linuxUnread && (
          <p className="px-1 text-[11px] text-muted">Could not read this machine's tools.</p>
        )}
        <div className="settings-card">
          {(
            [
              { key: "discrete_gpu_dri_prime", label: "Discrete GPU (DRI_PRIME=1)" },
              { key: "nvidia_prime_offload", label: "NVIDIA Prime Offload" },
              { key: "wayland_native_glfw", label: "Native Wayland GLFW" },
              { key: "feral_gamemode", label: "GameMode" },
              { key: "mangohud", label: "MangoHud" },
            ] as const
          ).map((item) => (
            <div
              key={item.key}
              className="settings-row"
            >
              <div className="min-w-0">
                <span className="text-xs font-medium">{item.label}</span>
                {linuxHint(linux, item.key) && (
                  <p className="text-[11px] text-muted">{linuxHint(linux, item.key)}</p>
                )}
              </div>
              <SquishSwitch label={item.label}
                checked={settings.linux_gaming[item.key]}
                onChange={(checked) =>
                  void onSaveSettings({
                    ...settings,
                    linux_gaming: {
                      ...settings.linux_gaming,
                      [item.key]: checked,
                    },
                  })
                }
              />
            </div>
          ))}
        </div>
      </section>}

      <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">
          Updates & Release Notes
        </h3>
        <div className="settings-card">
          {isTauriDesktop() && <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">Launcher updates</span>
            <button type="button" onClick={() => window.dispatchEvent(new Event("twilight:check-update"))}
              className="rounded-lg bg-elevated px-3 py-2 text-xs hover:text-fg">Check for updates</button>
          </div>}
          <div className="settings-row">
            <span className="settings-row-text">
              <span className="text-xs font-medium">Show announcements</span>
              <span className="text-xs text-muted">One-time notices about updates, maintenance and events. Each appears once.</span>
            </span>
            <SquishSwitch label="Show announcements" checked={settings.announcements_enabled ?? true}
              onChange={checked => void onSaveSettings({ ...settings, announcements_enabled: checked })} />
          </div>
          <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">Release notes</span>
            <button type="button" onClick={() => setChangelogOpen(true)}
              className="rounded-lg bg-elevated px-3 py-2 text-xs hover:text-fg">
              View changelog
            </button>
          </div>
          {isTauriDesktop() && canRestorePreviousVersion && <div className="settings-row flex-wrap">
            <span className="text-xs font-medium">Previous AppImage backup available</span>
            <button type="button" onClick={() => window.dispatchEvent(new Event("twilight:restore-previous-version"))}
              className="rounded-lg bg-elevated px-3 py-2 text-xs hover:text-fg">
              Restore previous version
            </button>
          </div>}
        </div>
      </section>
      {canUninstall && <section className="space-y-2.5">
        <h3 className="settings-group-label px-1">Uninstall</h3>
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-surface px-5 py-4">
          <span className="text-xs text-muted">Remove TwilightLauncher from this device.</span>
          <button type="button" onClick={() => setUninstallOpen(true)}
            className="rounded-lg border border-red-500/40 px-3 py-2 text-xs font-semibold text-red-300 hover:bg-red-500/10">
            Uninstall TwilightLauncher
          </button>
        </div>
      </section>}
    </div>
      {uninstallOpen && <UninstallDialog busy={uninstallBusy} onClose={() => setUninstallOpen(false)} onConfirm={deleteData => void handleUninstall(deleteData)} />}
      {changelogOpen && <Changelog onClose={() => setChangelogOpen(false)} />}
    </>
  );
};
