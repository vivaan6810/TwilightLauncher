import { profileBanner } from "../lib/profileBanner";
import { LauncherBridge } from "../lib/bridge";
import { InstanceLibrary } from "./InstanceLibrary";
import { ProfileIcon } from "./ProfileIcon";
import { ProfileIconPicker } from "./ProfileIconPicker";
import { Select } from "./Select";
import { StopButton } from "./StopButton";
import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "framer-motion";
import {
  Compass,
  FolderOpen,
  Image as ImageIcon,
  Play,
  Plus,
  X,
} from "lucide-react";
import {
  PRESS_TAP,
  PRESS_TRANSITION,
  MODAL_IN,
  MODAL_SHOWN,
  MODAL_OUT,
  MODAL_TRANSITION,
  type MinecraftVersionEntry,
  type ModLoaderKind,
  type Profile,
} from "../types/launcher";

interface Props {
  profiles: Profile[];
  mcVersions: MinecraftVersionEntry[];
  versionsError?: string | null;
  loadingVersions?: boolean;
  onRetryVersions?: () => void;
  onLibraryChange: () => Promise<void>;
  onLaunchProfile: (profile: Profile, world?: string) => void;
  /** The launch phase of each profile, so a running instance shows its stop control. */
  phases: Record<string, "preparing" | "running" | "stopping">;
  onStopProfile: (profile: Profile) => void;
  onSelectProfile: (profile: Profile, initialTab?: string) => void;
  onOpenUniversalModrinth: () => void;
  onCreateProfile: (p: Profile, folder?: string) => Promise<void>;
}

const LOADERS: { id: ModLoaderKind | "horizon"; label: string }[] = [
  { id: "none", label: "None" },
  { id: "fabric", label: "Fabric" },
  { id: "quilt", label: "Quilt" },
  { id: "neoforge", label: "NeoForge" },
  { id: "forge", label: "Forge" },
  { id: "horizon", label: "Rust Edition" },
];

const dismissalKey = (name: string) => "twilight.dismissedFolder.v1:" + name;

export const StartScreen: React.FC<Props> = ({
  profiles,
  mcVersions,
  versionsError,
  loadingVersions,
  onRetryVersions,
  onLaunchProfile,
  onLibraryChange,
  phases,
  onStopProfile,
  onSelectProfile,
  onOpenUniversalModrinth,
  onCreateProfile,
}) => {
  const [missing, setMissing] = useState<string[]>([]);
  const [dismissed, setDismissed] = useState<string[]>([]);
  const [dismissError, setDismissError] = useState("");
  const [scanError, setScanError] = useState("");
  const [folder, setFolder] = useState("");
  useEffect(() => {
    let active = true;
    LauncherBridge.recoverableFolders().then(names => {
      if (!active) return;
      setMissing(names);
      setScanError("");
      try {
        setDismissed(names.filter(name => localStorage.getItem(dismissalKey(name)) === "1"));
      } catch {
        setDismissed([]);
        setDismissError("Could not read dismissed folders. Showing all folders.");
      }
    }).catch(error => { if (active) setScanError(String(error)); });
    return () => { active = false; };
  }, [profiles]);

  function dismiss(name: string, hide: boolean) {
    try {
      if (hide) localStorage.setItem(dismissalKey(name), "1");
      else localStorage.removeItem(dismissalKey(name));
      setDismissed(current => hide ? [...current, name] : current.filter(item => item !== name));
      setDismissError("");
    } catch {
      setDismissError("Could not save the folder preference. Check available storage.");
    }
  }
  const visibleFolders = missing.filter(name => !dismissed.includes(name));

  const releaseVersions = useMemo(
    () => folder ? mcVersions : mcVersions.filter((v) => v.type === "release").slice(0, 60),
    [mcVersions, folder]
  );
  const [creating, setCreating] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [newIcon, setNewIcon] = useState("crafting-table");
  const [newVersion, setNewVersion] = useState(releaseVersions[0]?.id ?? "");
  const [newLoader, setNewLoader] = useState<ModLoaderKind | "horizon" | "">("none");

  useEffect(() => {
    if (
      !folder && releaseVersions.length > 0 &&
      (!newVersion || !releaseVersions.some((v) => v.id === newVersion))
    ) {
      setNewVersion(releaseVersions[0].id);
    }
  }, [folder, releaseVersions, newVersion]);

  function openForm(existing = "") {
    setFolder(existing);
    setNewName(existing);
    setNewLoader(existing ? "" : "none");
    setNewVersion(existing ? "" : releaseVersions[0]?.id ?? "");
    setCreateError(null);
    setCreating(true);
  }

  const canCreate = newLoader === "horizon" ||
    Boolean(newLoader && newVersion) && releaseVersions.some(v => v.id === newVersion);

  const submitNewProfile = async () => {
    if (!canCreate || !newLoader || submitting) return;
    setSubmitting(true);
    setCreateError(null);
    const created: Profile = {
      id: `prof-${Date.now()}`,
      name: newName.trim() || (newLoader === "horizon" ? "Horizon Rust Edition" : `Minecraft ${newVersion}`),
      icon: newIcon,
      banner_screenshot: null,
      mc_version: newLoader === "horizon" ? "Horizon" : newVersion,
      horizon: newLoader === "horizon",
      loader: newLoader === "horizon" ? "none" : newLoader,
      loader_version: "latest",
      auto_update_loader: true,
      allocated_ram_mb: 4096,
      fullscreen_override: null,
      custom_jvm_args: [],
      created_at: new Date().toISOString(),
      last_played: null,
      linked_modpack_id: null,
      // New profiles share one game folder by default (like OneClient's
      // shared clusters); Horizon keeps its own layout.
      isolated_game_dir: newLoader !== "horizon",
    };
    try {
      await onCreateProfile(created, folder || undefined);
      setCreating(false);
      setNewName("");
      setNewIcon("crafting-table");
      setNewLoader("none");
    } catch (err) {
      setCreateError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="launcher-heading text-3xl">Profiles</h1>

        <div className="flex items-center gap-2">
          <motion.button
            type="button"
            whileTap={PRESS_TAP}
            transition={PRESS_TRANSITION}
            onClick={onOpenUniversalModrinth}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-surface border border-border text-xs font-medium hover:border-fg/40"
          >
            <Compass className="w-3.5 h-3.5" /> Modrinth
          </motion.button>

          <motion.button
            type="button"
            whileTap={PRESS_TAP}
            transition={PRESS_TRANSITION}
            onClick={() => openForm()}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-fg text-bg text-xs font-semibold"
          >
            <Plus className="w-3.5 h-3.5" /> New Profile
          </motion.button>
        </div>
      </div>

      {scanError && <p role="alert" className="text-xs text-muted">Could not check for unlisted profiles. {scanError}</p>}
      {dismissError && <p role="alert" className="text-xs text-muted">{dismissError}</p>}
      {visibleFolders.length > 0 && (
        <section className="rounded-2xl bg-surface p-4 space-y-2">
          <h2 className="text-sm font-semibold">Unlisted profile folders</h2>
          <p className="text-xs text-muted">Reconnect a trusted folder to use its existing worlds and mods. Files stay in place.</p>
          {visibleFolders.map(name => (
            <div key={name} className="flex items-center justify-between gap-2 text-xs">
              <span className="mr-auto break-all">{name}</span>
              <button type="button" aria-label={`Dismiss ${name}`} onClick={() => dismiss(name, true)}
                className="rounded-lg px-3 py-2 text-muted hover:bg-fg/10">Dismiss</button>
              <button type="button" aria-label={`Reconnect ${name}`} onClick={() => openForm(name)}
                className="rounded-lg bg-elevated px-3 py-2 hover:bg-fg/10">Reconnect</button>
            </div>
          ))}
        </section>
      )}

      {dismissed.length > 0 && <details className="text-xs text-muted">
        <summary className="cursor-pointer">Dismissed folders ({dismissed.length})</summary>
        {dismissed.map(name => <div key={name} className="flex items-center justify-between gap-2">
          <span className="break-all">{name}</span>
          <button type="button" aria-label={`Show ${name}`} onClick={() => dismiss(name, false)}
            className="rounded-lg px-3 py-2 hover:bg-fg/10">Show again</button>
        </div>)}
      </details>}

      <InstanceLibrary profiles={profiles} refresh={onLibraryChange}>
        {prof => (
            <motion.div
              key={prof.id}
              layout
              whileHover={{ y: -2 }}
              transition={PRESS_TRANSITION}
              style={{ backgroundImage: `linear-gradient(#1011138c, #101113df), url("${profileBanner(prof)}")`, backgroundSize: "cover", backgroundPosition: "center" }}
              onClick={() => onSelectProfile(prof, "overview")}
              className="cursor-pointer rounded-2xl bg-surface hover:bg-elevated p-4 flex flex-col justify-between gap-4 transition-colors"
            >
              <div className="flex items-center gap-3 min-w-0">
                <ProfileIcon icon={prof.icon} />
                <div className="min-w-0">
                  <div className="flex items-baseline gap-2"><h3 className="min-w-0 text-sm font-semibold text-white"><button className="block max-w-full truncate" type="button" onClick={event => { event.stopPropagation(); onSelectProfile(prof, "overview"); }}>{prof.name}</button></h3>
                    </div>
                  <div className="text-[11px] font-mono text-white/80">
                    {prof.mc_version} •{" "}
                    {prof.horizon ? "Rust Edition" : prof.loader === "none" ? "Vanilla" : prof.loader}
                  </div>
                </div>
              </div>

              <div className="flex items-center justify-between gap-2 pt-2">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    aria-label="Files"
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectProfile(prof, "files");
                    }}
                    className="p-2 rounded-xl bg-elevated border border-border text-muted hover:text-fg"
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    aria-label="Screenshots"
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectProfile(prof, "screenshots");
                    }}
                    className="p-2 rounded-xl bg-elevated border border-border text-muted hover:text-fg"
                  >
                    <ImageIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    aria-label={prof.horizon ? "Horizon content" : "Modrinth"}
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectProfile(prof, "modrinth");
                    }}
                    className="p-2 rounded-xl bg-elevated border border-border text-muted hover:text-fg"
                  >
                    <Compass className="w-3.5 h-3.5" />
                  </button>
                </div>

                {phases[prof.id] === "running" || phases[prof.id] === "stopping"
                  ? <StopButton
                    name={prof.name}
                    stopping={phases[prof.id] === "stopping"}
                    size={36}
                    onClick={() => onStopProfile(prof)}
                  />
                  : <motion.button
                    type="button"
                    whileTap={PRESS_TAP}
                    transition={PRESS_TRANSITION}
                    disabled={phases[prof.id] === "preparing"}
                    onClick={(e) => {
                      e.stopPropagation();
                      onLaunchProfile(prof);
                    }}
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-accent text-accent-fg text-xs font-semibold disabled:opacity-60"
                  >
                    {phases[prof.id] === "preparing"
                      ? "Preparing…"
                      : <><Play className="w-3.5 h-3.5 fill-current" /> Play</>}
                  </motion.button>}
              </div>
            </motion.div>
          )}
      </InstanceLibrary>

      {typeof document !== "undefined" &&
        createPortal(
          <AnimatePresence>
            {creating && (
              <motion.div
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                onClick={() => setCreating(false)}
                className="fixed inset-0 z-[100] bg-black/65 backdrop-blur-md flex items-center justify-center p-4"
              >
                <motion.div
                  initial={MODAL_IN}
                  animate={MODAL_SHOWN}
                  exit={MODAL_OUT}
                  transition={MODAL_TRANSITION}
                  onClick={(e) => e.stopPropagation()}
                  role="dialog" aria-modal="true" aria-label={folder ? "Reconnect profile" : "New Profile"} className="flex flex-col w-full max-w-md max-h-full overflow-hidden bg-surface border border-border rounded-2xl p-5 shadow-2xl space-y-4"
                >
                  <div className="flex items-center justify-between">
                    <h3 className="text-sm font-semibold">{folder ? "Reconnect profile" : "New Profile"}</h3>
                    <button
                      type="button"
                      aria-label="Close"
                      onClick={() => setCreating(false)}
                      className="p-1 rounded-lg text-muted hover:text-fg"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>

                  <div className="min-h-0 overflow-y-auto overscroll-contain px-1 space-y-3">
                  {folder && <p className="text-xs text-muted break-words">Choose the original Minecraft version and loader for {folder}. Other profile settings will use defaults.</p>}
                  <div className="space-y-3">
                    <div className="space-y-1">
                      <label className="text-xs text-muted">Name</label>
                      <input
                        autoFocus
                        aria-label="Profile name"
                        value={newName}
                        onChange={(e) => setNewName(e.target.value)}
                        placeholder={`Minecraft ${newVersion}`}
                        className="w-full px-3.5 py-2 rounded-xl bg-elevated border border-border text-xs text-fg focus:outline-none focus:border-fg"
                      />
                    </div>

                    <ProfileIconPicker icon={newIcon} disabled={submitting} onChange={setNewIcon} />
                    {newLoader !== "horizon" && <div className="space-y-1">
                      <div className="flex items-center justify-between gap-2">
                        <label className="text-xs text-muted">Version</label>
                        {(versionsError || releaseVersions.length === 0) &&
                          onRetryVersions && (
                            <button
                              type="button"
                              disabled={Boolean(loadingVersions)}
                              onClick={onRetryVersions}
                              className="text-[11px] font-medium text-fg underline disabled:opacity-50"
                            >
                              {loadingVersions ? "Loading..." : "Retry"}
                            </button>
                          )}
                      </div>
                      {versionsError && (
                        <div className="text-[11px] text-muted truncate">
                          Failed to load versions
                        </div>
                      )}
                      <Select
                        label="Minecraft version"
                        value={newVersion}
                        disabled={releaseVersions.length === 0}
                        onChange={(value) => setNewVersion(value)}
                        className="w-full px-3.5 py-2 rounded-xl bg-elevated border border-border text-xs font-mono text-fg focus:outline-none disabled:opacity-50"
                        items={[
                          ...(folder ? [{ value: "", label: "Choose original version", disabled: true }] : []),
                          ...releaseVersions.map((v) => ({ value: v.id, label: v.id })),
                        ]}
                      />
                    </div>}

                    <div className="space-y-1">
                      <label className="text-xs text-muted">Loader</label>
                      <div className="grid grid-cols-3 gap-1.5">
                        {LOADERS.map((ldr) => (
                          <button
                            key={ldr.id}
                            type="button"
                            onClick={() => setNewLoader(ldr.id)}
                            className={`py-2 rounded-xl text-[11px] font-medium border transition-colors ${
                              newLoader === ldr.id
                                ? "bg-fg text-bg border-fg"
                                : "bg-elevated border-border text-muted hover:text-fg"
                            }`}
                          >
                            {ldr.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  </div>

                  </div>
                  {createError && <p role="alert" className="text-xs text-fg">{createError}</p>}
                  <div className="flex items-center justify-end gap-2 pt-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => setCreating(false)}
                      className="px-3.5 py-2 rounded-xl text-xs bg-elevated text-muted hover:text-fg"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      disabled={!canCreate || submitting}
                      onClick={() => void submitNewProfile()}
                      className="px-4 py-2 rounded-xl text-xs font-semibold bg-fg text-bg disabled:opacity-45"
                    >
                      {submitting ? "Saving…" : folder ? "Reconnect" : "Create"}
                    </button>
                  </div>
                </motion.div>
              </motion.div>
            )}
          </AnimatePresence>,
          document.body
        )}
    </div>
  );
};
