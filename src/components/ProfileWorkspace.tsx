import { profileBanner } from "../lib/profileBanner";
import { ProfileIcon } from "./ProfileIcon";
import { RepoIcon, type RepoIconName } from "./RepoIcon";
import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "framer-motion";
import {
  Archive,
  ArrowLeft,
  ClipboardCopy,
  FileCode,
  FilePlus,
  Folder,
  FolderPlus,
  Play,
  Save,
  Settings,
  Trash2,
  X,
} from "lucide-react";
import { HorizonPanel } from "./HorizonPanel";
import { ModDiagnostics } from "./ModTools";
import { ProfileContent } from "./ProfileContent";
import { InstanceTools } from "./InstanceTools";
import { SquishSwitch } from "./SquishSwitch";
import { StopButton } from "./StopButton";
import { isTauriDesktop, LauncherBridge } from "../lib/bridge";
import { shrinkImageDataUrl } from "../lib/profileImage";
import {
  PRESS_TAP,
  PRESS_TRANSITION,
  MODAL_IN,
  MODAL_SHOWN,
  MODAL_OUT,
  MODAL_TRANSITION,
  INDICATOR_SPRING,
  type FileNode,
  type LoaderVersionOption,
  type MinecraftVersionEntry,
  type Profile,
  type ScreenshotItem,
} from "../types/launcher";
import { ProfileArtwork } from "./ProfileArtwork";
import { ProfileWorlds } from "./WorldSaves";
import { LiveLogs } from "./LiveLogs";
import { ModrinthBrowser } from "./ModrinthBrowser";
import { Select } from "./Select";
import { SettingsCard, SettingsGroup, SettingsRow, SettingsValue } from "./SettingsKit";

interface Props {
  profile: Profile;
  allProfiles: Profile[];
  logLines: readonly string[];
  initialTab?: string;
  mcVersions: MinecraftVersionEntry[];
  onOpenSaves: () => void;
  openMap: (world: string) => void;
  returnWorld: React.MutableRefObject<string | null>;
  onBack: () => void;
  onLaunch: (profile: Profile) => void;
  onTrial: (trial: import("../lib/modTrials").Trial) => Promise<boolean | undefined>;
  running: boolean;
  phase?: "preparing" | "running" | "stopping";
  onStop: () => void;
  onSaveProfile: (updated: Profile) => Promise<void>;
  onDeleteProfile: (profileId: string) => Promise<void>;
  onProfilesChanged: (profiles: Profile[], created?: Profile) => void;
  accountSignal: string;
  onToast: (msg: string) => void;
}

const gb = (mb: number) => (mb / 1024).toLocaleString(undefined, { maximumFractionDigits: 1 });

import { Boxes, Compass, Terminal, FolderOpen, Globe, Image as Picture, ChartColumnBig } from "lucide-react";
const Statistics = React.lazy(() => import("./Statistics"));
const TABS = [
  { id: "overview", label: "Content", icon: Boxes },
  { id: "modrinth", label: "Modrinth", icon: Compass },
  { id: "logs", label: "Live Logs", icon: Terminal },
  { id: "files", label: "Files", icon: FolderOpen },
  { id: "worlds", label: "Worlds", icon: Globe },
  { id: "screenshots", label: "Screenshots", icon: Picture },
  { id: "statistics", label: "Statistics", icon: ChartColumnBig },
] as const;

export const ProfileWorkspace: React.FC<Props> = ({
  profile,
  allProfiles,
  logLines,
  initialTab = "overview",
  mcVersions,
  onBack,
  onLaunch, onTrial,
  running, phase, onStop,
  onSaveProfile,
  onDeleteProfile,
  onProfilesChanged,
  accountSignal,
  onOpenSaves, openMap, returnWorld,
  onToast,
}) => {
  const [tab, setTab] = useState(initialTab);
  const [saveState, setSaveState] = useState("");
  const saving = useRef(0);
  const [checkingRam, setCheckingRam] = useState(isTauriDesktop);
  const [windows, setWindows] = useState(false);
  const [systemRam, setSystemRam] = useState<number | null>(null);
  useEffect(() => {
    let active = true;
    if (isTauriDesktop()) void invoke<string>("launcher_platform")
      .then(os => { if (active) setWindows(os === "windows"); }).catch(() => {});
    if (isTauriDesktop()) void invoke<number | null>("system_memory_mb")
      .then(total => { if (active) setSystemRam(total); }).catch(() => {}).finally(() => { if (active) setCheckingRam(false); });
    return () => { active = false; };
  }, []);
  const [nameDraft, setNameDraft] = useState(profile.name);
  // Dragging the memory slider fired one full state save per pixel of travel and
  // out-of-order replies could leave the stored value behind the handle.
  const [ramDraft, setRamDraft] = useState<number | null>(null);
  const ramLimit = systemRam ? Math.max(1024, Math.floor(systemRam * 0.8 / 512) * 512) : 16384;
  const allocatedRam = ramDraft ?? profile.allocated_ram_mb;
  const ramSliderMax = Math.max(ramLimit, allocatedRam);
  const suggestedRam = systemRam ? Math.max(1024, Math.min(8192, Math.floor(systemRam / 1024) * 512)) : 4096;
  const [showSnapshots, setShowSnapshots] = useState(false);
  const [loaderOptions, setLoaderOptions] = useState<LoaderVersionOption[]>([]);

  const [currentDir, setCurrentDir] = useState("");
  const [entries, setEntries] = useState<FileNode[]>([]);
  const [editingPath, setEditingPath] = useState<string | null>(null);
  const [editingReadOnly, setEditingReadOnly] = useState(false);
  const [editingContent, setEditingContent] = useState("");
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [screenshots, setScreenshots] = useState<ScreenshotItem[]>([]);
  const [lightboxShot, setLightboxShot] = useState<ScreenshotItem | null>(null);

  const prevProfileIdRef = useRef(profile.id);
  const submittedNameRef = useRef<string | null>(null);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab, profile.id]);

  useEffect(() => {
    if (prevProfileIdRef.current !== profile.id) {
      prevProfileIdRef.current = profile.id;
      submittedNameRef.current = null;
      setNameDraft(profile.name);
      return;
    }
    setNameDraft((curr) => {
      if (submittedNameRef.current === null || curr === submittedNameRef.current) {
        return profile.name;
      }
      return curr;
    });
    if (submittedNameRef.current === profile.name) {
      submittedNameRef.current = null;
    }
  }, [profile.id, profile.name]);

  useEffect(() => {
    let active = true;
    LauncherBridge.fetchLoaderVersions(profile.loader, profile.mc_version)
      .then((opts) => {
        if (active) setLoaderOptions(opts);
      })
      .catch(() => {
        if (active) setLoaderOptions([]);
      });
    return () => {
      active = false;
    };
  }, [profile.loader, profile.mc_version]);

  // Refresh through the active tab so a late upload cannot show the old folder.
  const [fileRevision, setFileRevision] = useState(0);
  const runFileAction = async (task: () => Promise<void>) => {
    try {
      await task();
    } catch (err) {
      onToast(String(err));
    } finally {
      setFileRevision(value => value + 1);
    }
  };

  useEffect(() => {
    let current = true;
    const failed = (err: unknown) => { if (current) onToast(String(err)); };
    if (tab === "files") {
      setEntries([]);
      LauncherBridge.listDir(profile.id, currentDir)
        .then(list => { if (current) setEntries(list); }, failed);
    } else if (tab === "screenshots") {
      LauncherBridge.listProfileScreenshots(profile.id)
        .then(list => { if (current) setScreenshots(list); }, failed);
    }
    return () => { current = false; };
  }, [tab, currentDir, profile.id, fileRevision]);

  const visibleVersions = mcVersions.filter(
    (v) => showSnapshots || v.type === "release"
  );
  // An old profile's version falls outside the first 80 entries, which left the
  // select showing a different version than the profile actually used.
  const versionChoices = visibleVersions.slice(0, 80);
  if (!versionChoices.some((v) => v.id === profile.mc_version)) {
    versionChoices.unshift({ id: profile.mc_version, type: "release" } as MinecraftVersionEntry);
  }

  const handleUploadFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    // Refuse before reading: the whole file becomes one data URL string, and
    // the native side caps uploads at 128 MiB — don't allocate past it first.
    if (file.size > 128 << 20) {
      onToast("That file is larger than the 128 MiB upload limit.");
      e.target.value = "";
      return;
    }
    const reader = new FileReader();
    reader.onload = () => void runFileAction(async () => {
      await LauncherBridge.uploadFile(profile.id, currentDir, file.name, String(reader.result || ""));
      onToast(`Added ${file.name}`);
    });
    reader.onerror = () => onToast(`Couldn't read ${file.name}`);
    reader.readAsDataURL(file);
    e.target.value = "";
  };

  const openConfigEditor = async (node: FileNode, readOnly = false) => {
    try {
      const txt = await LauncherBridge.readConfigText(profile.id, node.relative_path);
      setEditingReadOnly(readOnly);
      setEditingPath(node.relative_path);
      setEditingContent(txt);
    } catch (err) {
      onToast(String(err));
    }
  };

  const saveConfigEditor = async () => {
    if (!editingPath || editingReadOnly) return;
    await runFileAction(async () => {
      await LauncherBridge.writeConfigText(profile.id, editingPath, editingContent);
      onToast(`Saved ${editingPath}`);
    });
  };

  const copyScreenshotToClipboard = async (shot: ScreenshotItem) => {
    try {
      const res = await fetch(shot.data_url);
      const blob = await res.blob();
      if (navigator.clipboard && "ClipboardItem" in window && blob.type === "image/png") {
        await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
      } else {
        await navigator.clipboard.writeText(shot.data_url);
      }
      onToast(`Copied ${shot.file_name}`);
    } catch {
      onToast(`Failed to copy ${shot.file_name}`);
    }
  };

  const saveSettings = async (updated: Profile) => {
    const id = ++saving.current;
    setSaveState("Saving…");
    try {
      await onSaveProfile(updated);
      if (saving.current === id) setSaveState("Saved");
    } catch (error) {
      if (saving.current === id) setSaveState("Save failed");
      throw error;
    }
  };
  const saveGeneral = (updated: Profile) => saveSettings(updated).catch(err => onToast(String(err)));

  const commitRam = () => {
    if (ramDraft === null) return;
    const value = Math.min(ramLimit, allocatedRam);
    setRamDraft(null);
    if (value !== profile.allocated_ram_mb) {
      void saveGeneral({ ...profile, allocated_ram_mb: value });
    }
  };

  const commitNameDraft = () => {
    const trimmed = nameDraft.trim();
    if (!trimmed) {
      setNameDraft(profile.name);
      return;
    }
    if (trimmed !== profile.name) {
      submittedNameRef.current = trimmed;
      setNameDraft(trimmed);
      void saveSettings({ ...profile, name: trimmed }).catch((err) => {
        submittedNameRef.current = null;
        onToast(String(err));
      });
    }
  };

  return (
    <div className="space-y-5">
      {/* Profile Header */}
      <div
        className="relative rounded-2xl border border-border bg-surface p-5 overflow-hidden"
        style={{
          backgroundImage: `linear-gradient(100deg, #090909d9, #09090975), url("${profileBanner(profile)}")`,
          backgroundSize: "cover",
          backgroundPosition: "center",
        }}
      >
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <motion.button
              type="button"
              whileTap={PRESS_TAP}
              transition={PRESS_TRANSITION}
              onClick={onBack}
              aria-label="Back to profiles"
              className="p-2 rounded-xl bg-elevated border border-border"
            >
              <ArrowLeft className="w-4 h-4" />
            </motion.button>
            <div className="flex items-center gap-2.5 flex-wrap">
              <ProfileIcon icon={profile.icon} />
              <h1 className="text-lg font-bold tracking-tight text-white">{profile.name}</h1>
              <span className="text-[11px] font-mono px-2.5 py-0.5 rounded-full bg-elevated border border-border text-muted">
                {profile.mc_version}
              </span>
              <span className="text-[11px] font-mono px-2.5 py-0.5 rounded-full bg-elevated border border-border text-muted capitalize">
                {profile.horizon ? "Rust Edition" : profile.loader === "none" ? "Vanilla" : profile.loader}
              </span>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {isTauriDesktop() && (
              <button
                type="button"
                aria-label="Open profile folder"
                title="Open profile folder"
                onClick={() => void invoke("open_profile_directory", { profileId: profile.id }).catch(err => onToast(String(err)))}
                className="grid h-9 w-9 shrink-0 place-items-center rounded-xl border border-border bg-elevated text-muted hover:text-fg"
              >
                <Folder aria-hidden="true" className="h-4 w-4" />
              </button>
            )}
            <button
              type="button"
              aria-label="Profile settings"
              aria-pressed={tab === "settings"}
              title="Profile settings"
              onClick={() => setTab(tab === "settings" ? "overview" : "settings")}
              className={`grid h-9 w-9 shrink-0 place-items-center rounded-xl border border-border bg-elevated hover:text-fg ${tab === "settings" ? "text-accent" : "text-muted"}`}
            >
              <Settings aria-hidden="true" className="h-4 w-4" />
            </button>
            {phase === "running" || phase === "stopping"
              ? <div className="flex items-center gap-2 rounded-xl border border-red-500/40 px-3 py-1.5">
                <StopButton name={profile.name} stopping={phase === "stopping"} onClick={onStop} />
                <span className="text-xs font-semibold text-red-500">
                  {phase === "stopping" ? "Stopping…" : "Stop"}
                </span>
              </div>
              : <motion.button
                type="button"
                whileTap={PRESS_TAP}
                transition={PRESS_TRANSITION}
                disabled={phase === "preparing"}
                onClick={() => onLaunch(profile)}
                className="inline-flex items-center gap-2 px-5 py-2.5 rounded-xl bg-accent text-accent-fg text-xs font-semibold disabled:opacity-60"
              >
                {phase === "preparing" ? "Preparing…" : <><Play size={14} fill="currentColor"/> Play</>}
              </motion.button>}
          </div>
        </div>

        <div className="flex flex-wrap gap-1.5 mt-5">
          {TABS.map((t) => {
            const active = tab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => setTab(t.id)}
                aria-pressed={active}
                className={`relative px-3.5 py-2 rounded-xl text-xs font-medium flex items-center gap-2 transition-colors ${
                  active ? "text-fg" : "text-white/85 hover:text-white"
                }`}
              >
                {active && (
                  <motion.div
                    layoutId="profileDetailSubtab"
                    transition={INDICATOR_SPRING}
                    className="absolute inset-0 bg-elevated rounded-xl"
                  />
                )}
                <t.icon size={16} strokeWidth={2} className="relative z-10" />
                <span className="relative z-10">{profile.horizon && t.id === "modrinth" ? "Add content" : t.label}</span>
              </button>
            );
          })}
        </div>
      </div>

      <div key={tab} className="launcher-tab-content">
      {tab === "statistics" && <Statistics key={profile.id} profile={profile} />}
      {tab === "logs" && <LiveLogs lines={logLines} onOpenFolder={() => {
        setCurrentDir("logs");
        setTab("files");
      }} />}
      {tab === "settings" && (
        <div className="space-y-6">
          <div className="flex flex-wrap items-center justify-between gap-3 px-1">
            <h2 className="launcher-heading text-xl">Profile settings</h2>
            <span role="status" className="settings-hint">{running ? "Stop the game to edit" : saveState}</span>
          </div>

          <SettingsGroup title="Artwork">
            <fieldset disabled={running} className="m-0 min-w-0 border-0 p-0">
              <SettingsCard index={0}>
                <ProfileArtwork profile={profile} onSave={saveSettings} />
              </SettingsCard>
            </fieldset>
          </SettingsGroup>

          <SettingsGroup title="General">
            <fieldset disabled={running} className="m-0 min-w-0 border-0 p-0">
              <SettingsCard index={1}>
                <SettingsRow
                  label="Name"
                  htmlFor="profile-name"
                  hint={!nameDraft.trim() ? "Enter a profile name." : undefined}
                  control={
                    <input
                      id="profile-name"
                      aria-invalid={!nameDraft.trim()}
                      value={nameDraft}
                      onChange={(e) => setNameDraft(e.target.value)}
                      onBlur={commitNameDraft}
                      onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
                      className="w-56 rounded-lg border border-transparent bg-elevated px-3 py-1.5 text-xs text-fg transition-colors focus:border-fg focus:outline-none"
                    />
                  }
                />

                {!profile.horizon && (
                  <>
                    <SettingsRow
                      label="Version"
                      hint="Snapshots stay hidden until you ask for them"
                      control={
                        <div className="flex items-center gap-3">
                          <label className="flex cursor-pointer select-none items-center gap-2">
                            <SquishSwitch label="Show snapshots" checked={showSnapshots} onChange={setShowSnapshots} />
                            <span aria-hidden="true" className="settings-hint">Snapshots</span>
                          </label>
                          <Select
                            label="Minecraft version"
                            value={profile.mc_version}
                            onChange={(value) => void saveGeneral({ ...profile, mc_version: value })}
                            className="w-40 rounded-lg border border-transparent bg-elevated px-3 py-1.5 font-mono text-xs text-fg focus:outline-none"
                            items={versionChoices.map((v) => ({ value: v.id, label: v.id }))}
                          />
                        </div>
                      }
                    />

                    <SettingsRow
                      label="Loader"
                      control={
                        <SettingsValue>
                          <RepoIcon name={(profile.loader === "none" ? "vanilla" : profile.loader) as RepoIconName} className="size-3.5" />
                          <span className="capitalize">{profile.loader === "none" ? "Vanilla" : profile.loader}</span>
                        </SettingsValue>
                      }
                    />

                    {profile.loader !== "none" && (
                      <>
                        <SettingsRow
                          label="Loader version"
                          control={
                            <Select
                              label="Loader version"
                              value={profile.loader_version}
                              onChange={(value) =>
                                void saveGeneral({
                                  ...profile,
                                  loader_version: value,
                                  auto_update_loader: value === "latest" ? true : profile.auto_update_loader,
                                })
                              }
                              className="w-40 rounded-lg border border-transparent bg-elevated px-3 py-1.5 font-mono text-xs text-fg"
                              items={[
                                { value: "latest", label: "latest" },
                                ...loaderOptions.map((opt) => ({ value: opt.version, label: opt.version })),
                              ]}
                            />
                          }
                        />
                        <SettingsRow
                          label="Auto-update loader"
                          hint="Keeps the loader in step with the version above"
                          control={
                            <SquishSwitch
                              label="Auto-update loader"
                              checked={profile.auto_update_loader}
                              onChange={(checked) => void saveGeneral({ ...profile, auto_update_loader: checked })}
                            />
                          }
                        />
                      </>
                    )}

                    <SettingsRow
                      label="Share game folder"
                      hint="Saves live in the one folder every sharing profile uses; this profile's mods, config and packs are copied in at launch. Worlds already saved in this profile's own folder are not moved — switch back to a private folder to keep playing them there."
                      control={
                        <SquishSwitch
                          label="Share game folder"
                          checked={profile.isolated_game_dir === false}
                          onChange={(checked) => void saveGeneral({ ...profile, isolated_game_dir: !checked })}
                        />
                      }
                    />
                  </>
                )}
              </SettingsCard>
            </fieldset>
          </SettingsGroup>

          {!profile.horizon && !checkingRam && (
            <SettingsGroup title="Performance">
              <fieldset disabled={running} className="m-0 min-w-0 border-0 p-0">
                <SettingsCard index={2}>
                  <SettingsRow
                    stacked
                    htmlFor="profile-ram"
                    label={`Memory allocation · ${gb(allocatedRam)} GB`}
                    hint={`${systemRam ? `${gb(systemRam)} GB detected` : "System RAM unavailable"} · Safe max ${gb(ramLimit)} GB · Suggested ${gb(suggestedRam)} GB`}
                    control={
                      <button
                        type="button"
                        onClick={() => {
                          setRamDraft(null);
                          void saveGeneral({ ...profile, allocated_ram_mb: suggestedRam });
                        }}
                        className="pressable rounded-lg bg-elevated px-3 py-1.5 text-xs text-muted hover:text-fg"
                      >
                        Use suggested
                      </button>
                    }
                  >
                    <input
                      id="profile-ram"
                      type="range"
                      min={1024}
                      max={ramSliderMax}
                      step={512}
                      value={allocatedRam}
                      onChange={(e) => setRamDraft(Number(e.target.value))}
                      onPointerUp={() => commitRam()}
                      onKeyUp={() => commitRam()}
                      onBlur={() => commitRam()}
                      className="mt-3 w-full accent-accent"
                    />
                    {allocatedRam > ramLimit && (
                      <p role="alert" className="mt-1 text-xs text-amber-500">
                        Above the recommended maximum. Reduce memory to avoid slowdowns.
                      </p>
                    )}
                  </SettingsRow>
                </SettingsCard>
              </fieldset>
            </SettingsGroup>
          )}

          {!profile.horizon && profile.loader !== "none" && isTauriDesktop() &&
            <SettingsGroup title="Repair">
              <SettingsCard index={3}>
                <ModDiagnostics key={profile.id} id={profile.id} running={running} launch={onTrial} />
              </SettingsCard>
            </SettingsGroup>}
          {windows && <SettingsGroup title="Shortcut">
            <SettingsCard index={3}>
              <SettingsRow label="Desktop shortcut" hint="Start this instance directly from your desktop."
                control={<button type="button" className="rounded-lg border border-border px-3 py-2 text-xs hover:bg-elevated"
                  onClick={() => void invoke("create_shortcut", { profileId: profile.id })
                    .then(() => onToast("Desktop shortcut created")).catch(error => onToast(String(error)))}>
                  Create shortcut
                </button>} />
            </SettingsCard>
          </SettingsGroup>}
          <SettingsGroup title="Danger zone">
            <fieldset disabled={running} className="m-0 min-w-0 border-0 p-0">
              <SettingsCard index={3}>
                <SettingsRow
                  muted
                  label="Delete profile"
                  hint={running ? "Stop the game to delete this profile" : "Removes this profile and everything it downloaded"}
                  control={
                    <button
                      type="button"
                      onClick={() => void onDeleteProfile(profile.id)}
                      className="pressable inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs text-muted hover:bg-red-500/10 hover:text-red-400"
                    >
                      <Trash2 className="h-3.5 w-3.5" /> Delete Profile
                    </button>
                  }
                />
              </SettingsCard>
            </fieldset>
          </SettingsGroup>
        </div>
      )}

      {tab === "settings" && !profile.horizon && isTauriDesktop() && (
        <SettingsGroup title="Instance tools" className="mt-6">
          <InstanceTools profile={profile} profiles={allProfiles}
            running={running} save={onSaveProfile} changed={onProfilesChanged} notify={onToast}/>
        </SettingsGroup>
      )}

      {tab === "overview" && !profile.horizon && <ProfileContent changed={onProfilesChanged} notify={onToast} key={profile.id + profile.loader} profile={profile} running={running} openBrowser={() => setTab("modrinth")} />}

      {/* MODRINTH */}
      {tab === "modrinth" && !profile.horizon && (
        <ModrinthBrowser key={profile.id + profile.loader}
          scopedProfile={profile}
          profiles={allProfiles}
          onProfilesChanged={onProfilesChanged}
          onToast={onToast}
        />
      )}

      {/* FILES */}
      {tab === "files" && (
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
          <div
            className={`${
              editingPath ? "lg:col-span-6" : "lg:col-span-12"
            } p-4 rounded-2xl bg-surface border border-border space-y-3`}
          >
            <div className="flex flex-wrap gap-2">
              {[["config", "Mod configs"], ["crash-reports", "Crash reports"]].map(([dir, label]) =>
                <button key={dir} className="rounded-lg bg-elevated px-3 py-1.5 text-xs" onClick={() => {
                  setCurrentDir(dir); setEditingPath(null);
                }}>{label}</button>)}
            </div>
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-1.5 text-xs font-mono">
                <button
                  type="button"
                  onClick={() => setCurrentDir("")}
                  className="px-2.5 py-1 rounded-lg bg-elevated border border-border"
                >
                  /
                </button>
                {currentDir &&
                  currentDir.split("/").map((seg, idx, arr) => {
                    const sub = arr.slice(0, idx + 1).join("/");
                    return (
                      <React.Fragment key={sub}>
                        <span className="text-muted">/</span>
                        <button
                          type="button"
                          onClick={() => setCurrentDir(sub)}
                          className="px-2 py-1 rounded-lg bg-elevated border border-border"
                        >
                          {seg}
                        </button>
                      </React.Fragment>
                    );
                  })}
              </div>

              <div className="flex items-center gap-2">
                <input
                  ref={fileInputRef}
                  type="file"
                  onChange={handleUploadFile}
                  className="hidden"
                />
                <button
                  type="button"
                  onClick={() => fileInputRef.current?.click()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-fg text-bg text-xs font-medium"
                >
                  <FilePlus className="w-3.5 h-3.5" /> Add File
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const folderName = window.prompt("Folder name:");
                    if (!folderName) return;
                    const target = currentDir ? `${currentDir}/${folderName}` : folderName;
                    void runFileAction(() => LauncherBridge.createDir(profile.id, target));
                  }}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-elevated border border-border text-xs"
                >
                  <FolderPlus className="w-3.5 h-3.5" /> New Folder
                </button>
              </div>
            </div>

            <div className="divide-y divide-border/60 border border-border rounded-xl overflow-hidden">
              {currentDir !== "" && (
                <button
                  type="button"
                  onClick={() => {
                    const parts = currentDir.split("/");
                    parts.pop();
                    setCurrentDir(parts.join("/"));
                  }}
                  className="w-full px-3.5 py-2.5 text-left text-xs text-muted hover:bg-elevated flex items-center gap-2"
                >
                  <Folder className="w-4 h-4" /> ..
                </button>
              )}

              {entries.length === 0 ? (
                <div className="py-10 text-center text-xs text-muted">Empty</div>
              ) : (
                entries.map((node) => (
                  <div
                    key={node.relative_path}
                    className="px-3.5 py-2.5 flex items-center justify-between gap-3 hover:bg-elevated/60 text-xs"
                  >
                    <button
                      type="button"
                      onClick={() => {
                        if (node.is_dir) setCurrentDir(node.relative_path);
                        else if (node.editable_config) void openConfigEditor(node, false);
                        else if (node.readable_log) void openConfigEditor(node, true);
                      }}
                      className="flex items-center gap-2.5 min-w-0 text-left flex-1"
                    >
                      {node.is_dir ? (
                        <Folder className="w-4 h-4 text-fg shrink-0" />
                      ) : (
                        <FileCode className="w-4 h-4 text-muted shrink-0" />
                      )}
                      <span className="font-medium truncate">{node.name}</span>
                    </button>

                    <div className="flex items-center gap-1.5 shrink-0">
                      {node.editable_config && (
                        <button
                          type="button"
                          onClick={() => void openConfigEditor(node, false)}
                          className="px-2.5 py-1 rounded-lg bg-elevated border border-border text-[11px]"
                        >
                          Edit
                        </button>
                      )}
                      {node.readable_log && (
                        <button
                          type="button"
                          onClick={() => void openConfigEditor(node, true)}
                          className="px-2.5 py-1 rounded-lg bg-elevated border border-border text-[11px]"
                        >
                          View
                        </button>
                      )}
                      {node.is_archive && (
                        <button
                          type="button"
                          onClick={() => void runFileAction(async () => {
                            const count = await LauncherBridge.extractArchive(profile.id, node.relative_path);
                            onToast(`Extracted ${count} file(s)`);
                          })}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-elevated border border-border text-[11px]"
                        >
                          <Archive className="w-3 h-3" /> Extract
                        </button>
                      )}
                      <button
                        type="button"
                        aria-label={`Delete ${node.name}`}
                        onClick={() => {
                          if (!window.confirm(`Delete ${node.name}${node.is_dir ? " and everything inside it" : ""}?`)) return;
                          void runFileAction(async () => {
                            await LauncherBridge.deleteEntry(profile.id, node.relative_path);
                            onToast(`Deleted ${node.name}`);
                          });
                        }}
                        className="p-1 rounded-lg text-muted hover:text-fg"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </div>

          {editingPath && (
            <div className="lg:col-span-6 p-4 rounded-2xl bg-surface border border-border flex flex-col space-y-3">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <span className="text-xs font-mono font-semibold truncate">
                    {editingPath}
                  </span>
                  {editingReadOnly && (
                    <span className="shrink-0 rounded bg-elevated px-1.5 py-0.5 font-mono text-[10px] text-muted">
                      Read-only
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  {!editingReadOnly && (
                    <button
                      type="button"
                      onClick={() => void saveConfigEditor()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-fg text-bg text-xs font-medium"
                    >
                      <Save className="w-3.5 h-3.5" /> Save
                    </button>
                  )}
                  <button
                    type="button"
                    aria-label="Close editor"
                    onClick={() => {
                      setEditingPath(null);
                      setEditingReadOnly(false);
                    }}
                    className="p-1.5 rounded-lg bg-elevated"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
              <textarea
                aria-label="File contents"
                value={editingContent}
                readOnly={editingReadOnly}
                onChange={(e) => {
                  if (!editingReadOnly) setEditingContent(e.target.value);
                }}
                rows={14}
                className="w-full flex-1 font-mono text-xs p-3 rounded-xl bg-elevated border border-border text-fg focus:outline-none focus:border-fg"
              />
            </div>
          )}
        </div>
      )}

      {/* SCREENSHOTS (Full Original Color + Portaled Fullscreen Blur Lightbox) */}
      {tab === "worlds" && <ProfileWorlds openMap={openMap} returnWorld={returnWorld} key={profile.id} profile={profile} running={running} openSaves={onOpenSaves} />}

      {tab === "screenshots" && (
        <div className="space-y-4">
          {screenshots.length === 0 ? (
            <div className="py-16 text-center text-xs text-muted rounded-2xl border border-dashed border-border">
              No screenshots
            </div>
          ) : (
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
              {screenshots.map((shot) => (
                <div
                  key={shot.relative_path}
                  onClick={() => setLightboxShot(shot)}
                  className="cursor-pointer group rounded-2xl overflow-hidden bg-surface border border-border"
                >
                  <div className="aspect-video bg-elevated overflow-hidden">
                    <img
                      src={shot.data_url}
                      alt={shot.file_name}
                      className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-300"
                    />
                  </div>
                  <div className="p-3 flex items-center justify-between text-xs">
                    <span className="font-mono truncate">{shot.file_name}</span>
                    <button
                      type="button"
                      aria-label="Copy screenshot"
                      onClick={(e) => {
                        e.stopPropagation();
                        void copyScreenshotToClipboard(shot);
                      }}
                      className="p-1.5 rounded-lg bg-elevated border border-border hover:bg-fg hover:text-bg"
                    >
                      <ClipboardCopy className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {typeof document !== "undefined" &&
            createPortal(
              <AnimatePresence>
                {lightboxShot && (
                  <motion.div
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    exit={{ opacity: 0 }}
                    onClick={() => setLightboxShot(null)}
                    className="fixed inset-0 z-[100] bg-black/75 backdrop-blur-md flex items-center justify-center p-6"
                  >
                    <motion.div
                      initial={MODAL_IN}
                      animate={MODAL_SHOWN}
                      exit={MODAL_OUT}
                      transition={MODAL_TRANSITION}
                      onClick={(e) => e.stopPropagation()}
                      className="max-w-4xl w-full bg-surface border border-border rounded-2xl overflow-hidden shadow-2xl"
                    >
                      <img
                        src={lightboxShot.data_url}
                        alt={lightboxShot.file_name}
                        className="w-full max-h-[70vh] object-contain bg-black"
                      />
                      <div className="p-4 flex flex-wrap items-center justify-between gap-3">
                        <span className="font-mono text-xs">{lightboxShot.file_name}</span>
                        <div className="flex items-center gap-2">
                          <button
                            type="button"
                            onClick={() => void copyScreenshotToClipboard(lightboxShot)}
                            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-fg text-bg text-xs font-medium"
                          >
                            <ClipboardCopy className="w-3.5 h-3.5" /> Copy
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              try {
                                const banner = await shrinkImageDataUrl(lightboxShot.data_url);
                                await onSaveProfile({ ...profile, banner_screenshot: banner });
                                onToast("Banner updated");
                                setLightboxShot(null);
                              } catch (err) {
                                onToast(String(err));
                              }
                            }}
                            className="px-3.5 py-2 rounded-xl bg-elevated border border-border text-xs font-medium"
                          >
                            Set Banner
                          </button>
                          <button
                            type="button"
                            aria-label="Close"
                            onClick={() => setLightboxShot(null)}
                            className="p-2 rounded-xl bg-elevated"
                          >
                            <X className="w-4 h-4" />
                          </button>
                        </div>
                      </div>
                    </motion.div>
                  </motion.div>
                )}
              </AnimatePresence>,
              document.body
            )}
        </div>
      )}

      </div>
      {profile.horizon && <div hidden={tab !== "overview" && tab !== "modrinth" && tab !== "settings"}>
        <HorizonPanel key={profile.id} profile={profile} content={tab !== "settings"} showInstalled={tab === "overview"} visible={tab === "overview" || tab === "modrinth" || tab === "settings"} running={running} accountSignal={accountSignal} save={onSaveProfile} />
      </div>}
    </div>
  );
};
