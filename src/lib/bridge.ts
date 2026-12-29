import { randomId } from "./randomId";
import { readProfileImage } from "./profileImage";
import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  Announcement,
  DatapackInstallTarget,
  FileNode,
  JavaRuntimeInfo,
  LauncherSettings,
  LauncherStateSnapshot,
  LoaderVersionOption,
  ModLoaderKind,
  ModrinthContentKind,
  ModrinthSearchHit,
  Profile,
  ScreenshotItem,
  SkinVariant,
  VersionManifest,
  WardrobeAssetKind,
} from "../types/launcher";

export type PackRelease = { id: string; label: string };
export type PackProgress = {
  stage: "preparing" | "archive" | "verifying" | "files" | "extracting" | "finishing";
  completed: number;
  total: number;
};

export const MODRINTH_PAGE_SIZE = 20;

/** What this machine offers the Linux gaming toggles. */
export interface LinuxGamingStatus {
  mangohud: string | null;
  gamemoderun: string | null;
  wayland_glfw: string | null;
  nvidia_driver: boolean;
  wayland_session: boolean;
}

/** A command failure with a stable code the UI can act on; it prints as its message. */
export class LauncherError extends Error {
  constructor(readonly code: string, message: string) {
    super(message);
    this.name = "LauncherError";
  }

  override toString(): string {
    return this.message;
  }
}

/** Error codes that mean the account has to be signed in again. */
export const RECONNECT_CODES = new Set(["sign_in_required", "session_rejected", "ownership_required"]);

/** Invoke a command whose errors are `{ code, message }`. */
export async function invokeCommand<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    if (error && typeof error === "object" && "code" in error && "message" in error) {
      throw new LauncherError(String(error.code), String(error.message));
    }
    throw error;
  }
}

export function isTauriDesktop(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export interface ProfileWorld {
  name: string;
  modified_at: string | null;
  icon: string | null;
}

export interface WorldSave {
  id: string;
  world: string;
  profile: string;
  created_at: string;
}

// The picker, settings and accounts page all change the same native selection.
let accountSwitchQueue = Promise.resolve();

export interface MapInfo {
  name: string; version: string | null; data_version: number; supported: boolean; color_version: string;
  spawn: [number, number]; dimensions: string[]; dimension: string;
}
export type MapOptions = NonNullable<LauncherSettings["map_options"]>;
export interface MapColumn { y: number | null; biome: string | null; block: string | null; water_depth: number }

export function offlineNameError(input: string, accounts: LauncherStateSnapshot["accounts"] = []) {
  const name = input.trim();
  if (!/^[a-zA-Z0-9_]{3,16}$/.test(name)) return "Use 3–16 letters (A–Z), numbers or underscores.";
  return accounts.some(a => a.account_type === "offline" && a.username.toLowerCase() === name.toLowerCase())
    ? "This offline account already exists." : "";
}

/** A skin or cape read from Minecraft's public profile for a name, as data URLs. */
export interface PlayerTextures {
  name: string;
  uuid: string;
  skin: string | null;
  cape: string | null;
}

/**
 * Look up the skin and cape published for a Minecraft name.
 *
 * The download happens in the launcher process, not the page: a cross-origin
 * texture drawn into a canvas would taint it, and every save would then fail.
 */
export async function fetchPlayerTextures(username: string): Promise<PlayerTextures> {
  if (!isTauriDesktop()) {
    throw new LauncherError("desktop_only", "Looking a name up needs the desktop app.");
  }
  return invokeCommand<PlayerTextures>("fetch_player_textures", { username });
}

export const LauncherBridge = {
  revealWorld: (profileId: string, world: string) => invoke<void>("open_world_saves_folder", {profileId, world}),
  mapOpen: (profileId: string, world: string, dimension: string, requestId: string) =>
    invoke<MapInfo>("world_map_open", {profileId, world, dimension, requestId}),
  mapColumn: (requestId: string, x: number, z: number) => invoke<MapColumn | null>("world_map_column", {requestId, x, z}),
  mapTile(requestId: string, run: number, tileX: number, tileZ: number, options: MapOptions, report: (names: string[]) => void) {
    const unknown = new Channel<string[]>();
    unknown.onmessage = report;
    return invoke<ArrayBuffer>("world_map_tile", {requestId, run, tileX, tileZ, size: 512, options, unknown});
  },
  mapCancel: (requestId: string, through?: number) => invoke<void>("world_map_cancel", {requestId, through}),
  mapExport: (png: Uint8Array) => invoke<string>("world_map_export", png),
  /** What the Linux gaming toggles can reach here, or null outside the desktop app. */
  async linuxGamingStatus(): Promise<LinuxGamingStatus | null> {
    if (!isTauriDesktop()) return null;
    return invoke<LinuxGamingStatus>("linux_gaming_status");
  },

  getState: () => isTauriDesktop()
    ? invoke<LauncherStateSnapshot>("get_launcher_state")
    : Promise.reject(new LauncherError("desktop_only", "Open Twilight Launcher in the desktop app.")),

  updateSettings: (settings: LauncherSettings, previous: LauncherSettings) =>
    invoke<LauncherSettings>("update_launcher_settings", { settings, previous }),

  /** Latest backend announcement (already filtered for opt-out/expiry/seen
      natively). Throws on any network/server failure; callers treat that as
      "no announcement this check" and back off. */
  latestAnnouncement: () => invokeCommand<Announcement | null>("latest_announcement"),

  /** Persist an announcement as seen; returns the saved settings. */
  markAnnouncementSeen: (announcement: Announcement) =>
    invoke<LauncherSettings>("mark_announcement_seen", { announcement }),

  recoverableFolders: () => invoke<string[]>("recoverable_folders"),

  async upsertProfile(profile: Profile, folder?: string): Promise<Profile[]> {
    if (folder) return invoke("reconnect_profile", { profile, folder });
    return invoke("upsert_profile", { profile });
  },

  deleteProfile: (profileId: string) => invoke<Profile[]>("delete_profile", { profileId }),

  fetchMcVersions: () => invoke<VersionManifest>("fetch_mc_versions"),

  async fetchLoaderVersions(loader: ModLoaderKind, mcVersion: string): Promise<LoaderVersionOption[]> {
    if (loader === "none") return [];
    return invoke("fetch_loader_versions", { loader, mcVersion });
  },

  createOfflineAccount: (username: string, externalYggdrasilUrl: string | null) =>
    invokeCommand<LauncherStateSnapshot>("create_offline_account_cmd", { username, externalYggdrasilUrl }),

  async setActiveAccount(accountId: string): Promise<LauncherStateSnapshot> {
    const result = accountSwitchQueue.then(() =>
      invokeCommand<LauncherStateSnapshot>("set_active_account", { accountId })
    );
    // A failed switch must release the queue for the next selection.
    accountSwitchQueue = result.then(() => {}, () => {});
    return result;
  },

  removeAccount: (accountId: string) =>
    invokeCommand<LauncherStateSnapshot>("remove_account", { accountId }),

  importAndEquipWardrobePng: (
    accountId: string,
    name: string,
    base64Png: string,
    kind: WardrobeAssetKind,
    variant: SkinVariant
  ) =>
    invokeCommand<LauncherStateSnapshot>("import_and_equip_wardrobe_png", {
      accountId,
      name,
      base64Png,
      kind,
      variant,
    }),

  equipExistingWardrobeItem: (
    accountId: string,
    sha256: string,
    kind: WardrobeAssetKind,
    variant: SkinVariant
  ) =>
    invokeCommand<LauncherStateSnapshot>("equip_existing_wardrobe_item", { accountId, sha256, kind, variant }),

  async renameWardrobeSkin(sha256: string, name: string): Promise<LauncherStateSnapshot> {
    const trimmed = name.trim();
    if (!trimmed || [...trimmed].length > 64 || /[\x00-\x1f\x7f-\x9f]/.test(trimmed)) {
      throw new Error("Enter a skin name of 1 to 64 characters.");
    }
    return invokeCommand("rename_wardrobe_skin", { sha256, name: trimmed });
  },

  removeWardrobeItem: (
    sha256: string,
    kind: WardrobeAssetKind
  ) =>
    invokeCommand<LauncherStateSnapshot>("remove_wardrobe_item", { sha256, kind }),

  selectOfficialCape: (accountId: string, capeId: string | null) =>
    invokeCommand<LauncherStateSnapshot>("select_official_cape_cmd", { accountId, capeId }),

  searchModrinth: (
    query: string,
    kind: ModrinthContentKind,
    mcVersion: string | null,
    loader: ModLoaderKind | null,
    offset: number
  ) =>
    invoke<{ hits: ModrinthSearchHit[]; total_hits: number }>("search_modrinth_cmd", { query, kind, mcVersion, loader, offset }),

  async modrinthInventory(profileId: string, folder: string, projectId: string | null):
    Promise<Record<string, { name: string; version: string; update: { id: string; hash: string; label: string } | null }>> {
    return invoke("modrinth_inventory", { profileId, folder, projectId });
  },

  async updateModrinthProject(profileId: string, folder: string, selection: { name: string; hash: string; id: string }) {
    return invoke<number>("apply_content_updates", { profileId, folder, selections: [selection] });
  },

  projectDetails: <T>(resource: "project" | "version" | "versions", id: string) =>
    invoke<T>("modrinth_details", {resource, id}),

  openProjectLink: (url: string) => invoke<void>("open_project_link", {url}),

  installModrinthToProfile(
    profileId: string,
    request: { projectId: string; kind: ModrinthContentKind; versionId?: string;
      datapackTarget?: DatapackInstallTarget; approved?: Replacement[] },
    report: (event: [number, number, string]) => void,
  ) {
    const progress = new Channel<[number, number, string]>();
    progress.onmessage = report;
    return invoke<Replacement[]>("install_modrinth_to_profile_cmd", {profileId, request, progress});
  },

  modpackVersions: (projectId: string) => invoke<PackRelease[]>("modpack_versions", { projectId }),

  async installModpackNewProfile(
    projectId: string, versionId: string, customName: string, iconUrl: string | null | undefined,
    signal: AbortSignal, onProgress: (progress: PackProgress) => void,
    onCancelError: (retry: () => void) => void
  ): Promise<Profile | null> {
    let icon = "crafting-table";
    if (iconUrl?.startsWith("https://cdn.modrinth.com/")) {
      try {
        const response = await fetch(iconUrl, { signal: AbortSignal.any([signal, AbortSignal.timeout(5000)]) });
        if (response.ok) icon = await readProfileImage(new File([await response.blob()], "pack-icon"), 128);
      } catch { /* Artwork is optional when the CDN is unavailable. */ }
    }
    if (signal.aborted) return null;
    const requestId = randomId();
    const progress = new Channel<PackProgress>();
    let ready = false;
    let settled = false;
    const cancel = () => {
      if (ready && !settled) void invoke("cancel_modpack", { requestId }).catch(() => {
        if (!settled) onCancelError(cancel);
      });
    };
    progress.onmessage = event => {
      if (settled) return;
      // The first event acknowledges registration. An earlier cancel must wait for it.
      if (!ready) {
        ready = true;
        if (signal.aborted) cancel();
      }
      if (!signal.aborted) onProgress(event);
    };
    signal.addEventListener("abort", cancel, { once: true });
    try {
      return await invoke("install_modpack_new_profile_cmd", { projectId, versionId, customName, icon, requestId, progress });
    } finally {
      settled = true;
      signal.removeEventListener("abort", cancel);
    }
  },

  listDir: (profileId: string, relativeDir: string) =>
    invoke<FileNode[]>("explorer_list_dir", { profileId, relativeDir }),

  createDir: (profileId: string, relativeDir: string) =>
    invoke<void>("explorer_create_dir", { profileId, relativeDir }),

  uploadFile: (
    profileId: string,
    relativeDir: string,
    fileName: string,
    base64Bytes: string
  ) =>
    invoke<void>("explorer_upload_file", {
      profileId,
      relativeDir,
      fileName,
      base64Bytes,
    }),

  extractArchive: (profileId: string, archiveRelativePath: string) =>
    invoke<number>("explorer_extract_archive", { profileId, archiveRelativePath }),

  renameOrMove: (profileId: string, fromRel: string, toRel: string) =>
    invoke<void>("explorer_rename_or_move", { profileId, fromRel, toRel }),

  deleteEntry: (profileId: string, relativePath: string) =>
    invoke<void>("explorer_delete_entry", { profileId, relativePath }),

  readConfigText: (profileId: string, relativePath: string) =>
    invoke<string>("config_read_text", { profileId, relativePath }),

  writeConfigText: (profileId: string, relativePath: string, content: string) =>
    invoke<void>("config_write_text", { profileId, relativePath, content }),

  importWorld: (profileId: string | null, folder: boolean) =>
    invoke<string | null>("import_world", { profileId, folder }),

  profileWorlds: (profileId: string) => invoke<ProfileWorld[]>("profile_worlds", { profileId }),

  deleteWorld: (profile: Profile, world: string, backup: boolean) =>
    invoke<void>("delete_world", { profileId: profile.id, world, backup }),

  saveWorld: (profile: Profile, world: string) =>
    invoke<WorldSave>("save_world", { profileId: profile.id, world }),

  stateRecoveryNotice: () => invoke<string | null>("take_state_recovery"),

  listWorldSaves: () => invoke<WorldSave[]>("list_world_saves"),

  deleteWorldSave: (id: string) => invoke<void>("delete_world_save", { id }),

  restoreWorldSave: (profileId: string, id: string) =>
    invoke<string>("restore_world_save", { profileId, id }),

  openWorldSavesFolder: () => invoke<void>("open_world_saves_folder"),

  listProfileWorlds: (profileId: string) => invoke<string[]>("list_profile_worlds_cmd", { profileId }),

  listProfileScreenshots: (profileId: string) =>
    invoke<ScreenshotItem[]>("list_profile_screenshots_cmd", { profileId }),

  listAvailableJavaMajors: () => invoke<number[]>("list_available_java_majors_cmd"),

  listPortableJavas: () => invoke<JavaRuntimeInfo[]>("list_portable_javas_cmd"),

  installPortableJava: (majorVersion: number) =>
    invoke<JavaRuntimeInfo>("install_portable_java_cmd", { majorVersion }),

  async launchProfile(profileId: string, onLog: (line: string) => void, onStarted: () => void, world?: string, server?: string, trial?: import("./modTrials").Trial, join?: { accountId?: string; cloudServerId?: string }): Promise<number | null> {
    const output = new Channel<string>();
    output.onmessage = onLog;
    const started = new Channel<boolean>();
    started.onmessage = onStarted;
    return invoke<number | null>("launch_profile_cmd", { profileId, output, started, options: { world, server, trial, accountId: join?.accountId, cloudServerId: join?.cloudServerId } });
  },
};

export type Replacement = { name: string; hash: string; version: string; id: string };
