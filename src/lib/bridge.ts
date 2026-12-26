import { randomId } from "./randomId";
import { readProfileImage } from "./profileImage";
import { withStorageLock } from "./lock";
import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  Account, WardrobeItem, DatapackInstallTarget,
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

// --- Web Preview Persistence & Sample Monotone Assets (only used when !isTauriDesktop()) ---
const STORAGE_KEY = "twilight_launcher_web_state_v1";
const VFS_KEY = "twilight_launcher_web_vfs_v1";

function makeMonotoneScreenshotSvgDataUrl(title: string, seed: number): string {
  const shadeA = seed % 2 === 0 ? "#121216" : "#18181e";
  const shadeB = seed % 2 === 0 ? "#e4e4e7" : "#d4d4d8";
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="960" height="540" viewBox="0 0 960 540">
    <defs>
      <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#09090b"/>
        <stop offset="65%" stop-color="#1f1f26"/>
        <stop offset="100%" stop-color="#2e2e38"/>
      </linearGradient>
    </defs>
    <rect width="960" height="540" fill="url(#sky)"/>
    <circle cx="${720 - seed * 90}" cy="135" r="46" fill="#fafafa" opacity="0.92"/>
    <rect x="0" y="340" width="960" height="200" fill="${shadeA}"/>
    <rect x="90" y="260" width="140" height="80" fill="#23232b"/>
    <rect x="230" y="210" width="190" height="130" fill="#2c2c35"/>
    <rect x="420" y="280" width="160" height="60" fill="#1d1d24"/>
    <rect x="610" y="230" width="220" height="110" fill="#272730"/>
    <rect x="285" y="245" width="22" height="22" fill="${shadeB}" opacity="0.85"/>
    <rect x="330" y="245" width="22" height="22" fill="${shadeB}" opacity="0.6"/>
    <text x="36" y="498" fill="#a1a1aa" font-family="monospace" font-size="16">TWILIGHT // ${title}</text>
  </svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

interface WebVfsEntry {
  modrinthId?: string;
  isDir: boolean;
  content?: string;
  binary?: string;
  size: number;
  modifiedAt: string;
}

type WebVfsMap = Record<string, Record<string, WebVfsEntry>>;

function previewWorld(files: Record<string, WebVfsEntry>, path: string) {
  if (!/^saves\/[^/\\]+$/.test(path) || !files[path]?.isDir || ["saves/.", "saves/.."].includes(path)) return false;
  return ["level.dat", "level.dat_old"].some(name => files[path + "/" + name]?.isDir === false);
}

// Same ordering as twilight-core/loaders.rs, including four-part Forge versions.
function compareLoaderVersions(a: string, b: string): number {
  function parts(left: string, right: string, prerelease: boolean) {
    const x = left.split(".");
    const y = right.split(".");
    for (let i = 0; i < Math.max(x.length, y.length); i++) {
      if (prerelease && (i >= x.length || i >= y.length)) return x.length - y.length;
      const l = x[i] ?? "0", r = y[i] ?? "0";
      if (l === r) continue;
      const ln = /^\d+$/.test(l), rn = /^\d+$/.test(r);
      if (ln && rn) {
        const diff = BigInt(l) - BigInt(r);
        if (diff) return diff > 0n ? 1 : -1;
      } else if (prerelease && ln !== rn) return ln ? -1 : 1;
      else return l < r ? -1 : 1;
    }
    return 0;
  }
  const [left, preL] = b.split("+")[0].split(/-(.*)/);
  const [right, preR] = a.split("+")[0].split(/-(.*)/);
  const core = parts(left, right, false);
  if (core) return core;
  if (preL === undefined || preR === undefined) return Number(preR !== undefined) - Number(preL !== undefined);
  return parts(preL, preR, true);
}

function previewJava(major: number, version = `${major}.0.5-jre`): JavaRuntimeInfo {
  return {
    major_version: major,
    vendor: "Eclipse Temurin (Portable)",
    version_string: version,
    executable_path: `shared/java/temurin-${major}/bin/java`,
    managed_portable: true,
  };
}

const previewContent = {
  mod: { folder: "mods", size: 842_000 },
  resourcepack: { folder: "resourcepacks", size: 4_120_000 },
  shader: { folder: "shaderpacks", size: 1_950_000 },
};

function previewFilename(slug: string, kind: ModrinthContentKind) {
  return slug.toLowerCase().replace(/\s+/g, "-") + (kind === "mod" ? ".jar" : ".zip");
}

/** The folders and sample files a preview profile starts with. */
function seedProfileVfs(now: string, withMods: boolean): Record<string, WebVfsEntry> {
  const dir = (): WebVfsEntry => ({ isDir: true, size: 0, modifiedAt: now });
  const file = (size: number, content?: string): WebVfsEntry =>
    content === undefined
      ? { isDir: false, size, modifiedAt: now }
      : { isDir: false, size, modifiedAt: now, content };
  const vfs: Record<string, WebVfsEntry> = {
    mods: dir(),
    config: dir(),
    resourcepacks: dir(),
    shaderpacks: dir(),
    saves: dir(),
    "saves/Twilight Survival": dir(),
    "saves/Twilight Survival/level.dat": file(0),
    "saves/Creative Redstone Lab": dir(),
    "saves/Creative Redstone Lab/level.dat": file(0),
    screenshots: dir(),
    logs: dir(),
    datapacks_global: dir(),
    "options.txt": file(
      168,
      "fov:0.75\ngamma:1.0\nguiScale:2\nmaxFps:240\nfullscreen:false\nrenderDistance:16\nsoundCategory_master:0.8\n"
    ),
    "config/sodium-options.json": file(215, JSON.stringify(
      {
        quality: { weather_quality: "FAST", leaves_quality: "FANCY" },
        performance: { chunk_builder_threads: 4, always_defer_chunk_updates: true },
      },
      null,
      2
    )),
  };
  if (withMods) {
    vfs["mods/sodium-fabric-0.6.5+mc1.21.4.jar"] = file(1_142_800);
    vfs["mods/iris-fabric-1.8.4+mc1.21.4.jar"] = file(2_310_400);
  }
  return vfs;
}

// Treat a missing index as first run. Never replace unreadable user data.
function readPreview<T>(key: string): T | null {
  const raw = localStorage.getItem(key);
  if (raw === null) return null;
  const value = JSON.parse(raw);
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Invalid preview data.");
  return value;
}

function loadWebVfs(profiles = getInitialWebState().profiles): WebVfsMap {
  const saved = readPreview<WebVfsMap>(VFS_KEY);
  if (saved) {
    for (const profile of profiles) {
      const files = saved[profile.id];
      if (files) files.logs ??= { isDir: true, size: 0, modifiedAt: profile.created_at };
    }
    return saved;
  }
  const now = new Date().toISOString();
  const init: WebVfsMap = {};
  for (const p of profiles) init[p.id] = seedProfileVfs(now, p.loader !== "none");
  localStorage.setItem(VFS_KEY, JSON.stringify(init));
  return init;
}

function saveWebVfs(vfs: WebVfsMap) {
  localStorage.setItem(VFS_KEY, JSON.stringify(vfs));
}

const SUPPORTED_THEMES: LauncherSettings["theme"][] = ["dark", "oled", "seasonal", "light"];

/** The preview VFS is stored as one map, so two windows saving at once would
 *  drop one another's work; the shared storage lock serialises the write. */
const withPreviewLock = <T,>(task: () => T) => withStorageLock("twilight-preview-vfs", task);

function changeFiles<T>(profileId: string, edit: (files: WebVfsMap[string]) => T) {
  return withPreviewLock(() => {
    const vfs = loadWebVfs();
    const result = edit(vfs[profileId] ??= {});
    saveWebVfs(vfs);
    return result;
  });
}

const DEFAULT_WEB_SETTINGS: LauncherSettings = {
  window_launch_action: "minimize", // Spec default: Minimize on launch
  auto_fullscreen: false, // Spec default: Auto-Fullscreen OFF
  restore_on_game_close: true,
  theme: "dark",
  default_memory_mb: 4096,
  concurrent_downloads: 24,
  global_jvm_args: [
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+UseG1GC",
    "-XX:MaxGCPauseMillis=50",
  ],
  linux_gaming: {
    discrete_gpu_dri_prime: true,
    nvidia_prime_offload: false,
    wayland_native_glfw: false,
    feral_gamemode: true,
    mangohud: false,
  },
};

function getInitialWebState(initialize = false): LauncherStateSnapshot {
  const stored = readPreview<Partial<LauncherStateSnapshot>>(STORAGE_KEY);
  const settings = {
    ...DEFAULT_WEB_SETTINGS,
    ...stored?.settings,
    linux_gaming: { ...DEFAULT_WEB_SETTINGS.linux_gaming, ...stored?.settings?.linux_gaming },
  };
  if (!SUPPORTED_THEMES.includes(settings.theme)) settings.theme = "dark";
  const { profiles = [], accounts = [], wardrobe = [] } = stored ?? {};
  if (![profiles, accounts, wardrobe].every(Array.isArray)) throw new Error("Invalid preview index.");
  const state = { settings, profiles, accounts, wardrobe };
  if (!stored && initialize) {
    try { saveWebState(state); } catch { /* Allow a read-only preview when storage is full. */ }
  }
  return state;
}

function saveWebState(next: LauncherStateSnapshot) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    throw new Error("Could not save the preview. Check browser storage and available space.");
  }
}

function changePreview(change: (state: LauncherStateSnapshot) => void) {
  return withStorageLock(STORAGE_KEY, () => {
    const state = getInitialWebState();
    change(state);
    saveWebState(state);
    return state;
  });
}

function changeAccount(id: string, change: (account: Account, state: LauncherStateSnapshot) => void) {
  return changePreview(state => {
    const account = state.accounts.find(a => a.id === id);
    if (!account) throw new LauncherError("account_removed", "This account was removed.");
    change(account, state);
  });
}

function equip(account: Account, item: WardrobeItem | undefined, kind: WardrobeAssetKind, variant: SkinVariant) {
  if (kind === "cape") {
    account.custom_cape_sha256 = item?.sha256 ?? null;
    return;
  }
  if (item) item.variant = variant;
  account.skin_sha256 = item?.sha256 ?? null;
  account.skin_variant = variant;
  account.pending_skin_upload = false;
}

// ============================================================================
// UNIFIED LAUNCHER API (Native Rust Tauri IPC + Live Web Preview Fallback)
// ============================================================================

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

const editableExtensions = new Set(["toml", "json", "json5", "properties", "txt", "cfg", "conf", "yml", "yaml", "ini", "mcmeta"]);
const previewSaveKey = "twilight_world_saves_v1";
function previewSaves(): Array<WorldSave & { zip: string }> {
  // A truncated or hand-edited entry used to throw out of every caller, which
  // takes the Saves screen down with it. Treat unreadable storage as empty.
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(previewSaveKey) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter(save => save && typeof save.id === "string") : [];
  } catch { return []; }
}

function encodeBytes(bytes: Uint8Array): string {
  let value = "";
  for (let i = 0; i < bytes.length; i += 8192) value += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(value);
}

function decodeBytes(value: string): Uint8Array {
  return Uint8Array.from(atob(value), char => char.charCodeAt(0));
}

// The picker, settings and accounts page all change the same native selection.
let accountSwitchQueue = Promise.resolve();

export interface MapInfo {
  name: string; version: string | null; data_version: number; supported: boolean; color_version: string;
  spawn: [number, number]; dimensions: string[]; dimension: string;
}
export type MapOptions = NonNullable<LauncherSettings["map_options"]>;
export interface MapColumn { y: number | null; biome: string | null; block: string | null; water_depth: number }

function savePreviewProfile(profile: Profile, signal?: AbortSignal) {
  return withStorageLock(STORAGE_KEY, () => {
    signal?.throwIfAborted();
    const s = getInitialWebState();
    const idx = s.profiles.findIndex((p) => p.id === profile.id);
    if (idx >= 0) s.profiles[idx] = profile;
    else s.profiles.push(profile);
    const vfs = loadWebVfs(s.profiles);
    saveWebState(s);
    if (!vfs[profile.id]) {
      vfs[profile.id] = seedProfileVfs(new Date().toISOString(), profile.loader !== "none");
      saveWebVfs(vfs);
    }
    return s.profiles;
  });
}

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
    return await invoke<LinuxGamingStatus>("linux_gaming_status");
  },

  async getState(): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) return invoke("get_launcher_state");
    return withStorageLock(STORAGE_KEY, () => getInitialWebState(true));
  },

  async updateSettings(settings: LauncherSettings, previous: LauncherSettings): Promise<LauncherSettings> {
    if (isTauriDesktop()) return invoke("update_launcher_settings", { settings, previous });
    return withStorageLock(STORAGE_KEY, () => {
      const s = getInitialWebState();
      const changes = Object.entries(settings).filter(([key, value]) =>
        JSON.stringify(value) !== JSON.stringify(previous[key as keyof LauncherSettings]));
      s.settings = { ...s.settings, ...Object.fromEntries(changes) };
      saveWebState(s);
      return s.settings;
    });
  },

  async recoverableFolders(): Promise<string[]> {
    return isTauriDesktop() ? invoke("recoverable_folders") : [];
  },

  async upsertProfile(profile: Profile, folder?: string): Promise<Profile[]> {
    if (folder) return invoke("reconnect_profile", { profile, folder });
    if (isTauriDesktop()) return invoke("upsert_profile", { profile });
    return savePreviewProfile(profile);
  },

  async deleteProfile(profileId: string): Promise<Profile[]> {
    if (isTauriDesktop()) return invoke("delete_profile", { profileId });
    return withStorageLock(STORAGE_KEY, () => {
      const s = getInitialWebState();
      s.profiles = s.profiles.filter((p) => p.id !== profileId);
      saveWebState(s);
      return s.profiles;
    });
  },

  async fetchMcVersions(): Promise<VersionManifest> {
    if (isTauriDesktop()) return invoke("fetch_mc_versions");
    try {
      const r = await fetch("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
      if (r.ok) return await r.json();
    } catch {
      // Fallback if preview iframe blocks external network
    }
    return {
      latest: { release: "26.3", snapshot: "26.4-pre-2" },
      versions: [
        { id: "26.3", type: "release", url: "", time: "", releaseTime: "2026-09-15T11:23:02Z" },
        { id: "26.2", type: "release", url: "", time: "", releaseTime: "2026-06-16T12:03:33Z" },
        { id: "26.1.2", type: "release", url: "", time: "", releaseTime: "2026-04-09T10:12:23Z" },
        { id: "1.21.11", type: "release", url: "", time: "", releaseTime: "2025-12-09T10:00:00Z" },
        { id: "1.21.4", type: "release", url: "", time: "", releaseTime: "2024-12-03T10:00:00Z" },
        { id: "1.21.1", type: "release", url: "", time: "", releaseTime: "2024-08-08T10:00:00Z" },
        { id: "1.20.4", type: "release", url: "", time: "", releaseTime: "2023-12-07T10:00:00Z" },
        { id: "1.20.1", type: "release", url: "", time: "", releaseTime: "2023-06-12T10:00:00Z" },
        { id: "1.19.4", type: "release", url: "", time: "", releaseTime: "2023-03-14T10:00:00Z" },
        { id: "1.18.2", type: "release", url: "", time: "", releaseTime: "2022-02-28T10:00:00Z" },
        { id: "1.16.5", type: "release", url: "", time: "", releaseTime: "2021-01-15T10:00:00Z" },
        { id: "1.12.2", type: "release", url: "", time: "", releaseTime: "2017-09-18T10:00:00Z" },
        { id: "1.8.9", type: "release", url: "", time: "", releaseTime: "2015-12-09T10:00:00Z" },
        { id: "26.4-pre-2", type: "snapshot", url: "", time: "", releaseTime: "2026-11-27T10:00:38Z" },
      ],
    };
  },

  async fetchLoaderVersions(loader: ModLoaderKind, mcVersion: string): Promise<LoaderVersionOption[]> {
    if (loader === "none") return [];
    if (isTauriDesktop()) {
      return invoke("fetch_loader_versions", { loader, mcVersion });
    }

    const option = (version: string, stable = !/-|beta|alpha/.test(version)) => ({ version, stable, loader });
    const newest = (versions: string[]) => versions.sort(compareLoaderVersions).slice(0, 25);
    try {
      if (loader === "fabric" || loader === "quilt") {
        const host = loader === "fabric" ? "meta.fabricmc.net/v2" : "meta.quiltmc.org/v3";
        const response = await fetch(`https://${host}/versions/loader/${mcVersion}`);
        if (response.ok) {
          const entries: { loader: { version: string; stable?: boolean } }[] = await response.json();
          if (loader === "fabric") return entries.slice(0, 25).map(({ loader: v }) => option(v.version, v.stable ?? true));
          return newest(entries.map(v => v.loader.version)).map(v => option(v));
        }
      } else if (loader === "neoforge") {
        const response = await fetch("/api-neoforge/api/maven/versions/releases/net/neoforged/neoforge");
        if (response.ok) {
          const { versions }: { versions: string[] } = await response.json();
          const base = mcVersion.split("-")[0].trim();
          const prefix = base.replace(/^1\./, "") + (base.split(".").length === 2 ? ".0." : ".");
          const snapshot = mcVersion.split("-snapshot-")[1];
          const matches = versions.filter(v => v.startsWith(prefix) &&
            (snapshot === undefined ? !v.includes("+snapshot-") : v.endsWith(`+snapshot-${snapshot}`)));
          if (matches.length) return newest(matches).map(v => option(v));
        }
      } else {
        const base = "/api-forge/net/minecraftforge/forge";
        const [metadata, promotions] = await Promise.all([
          fetch(`${base}/maven-metadata.json`).then(r => r.ok ? r.json() : null).catch(() => null),
          fetch(`${base}/promotions_slim.json`).then(r => r.ok ? r.json() : null).catch(() => null),
        ]);
        const recommended = promotions?.promos?.[`${mcVersion}-recommended`];
        const latest = promotions?.promos?.[`${mcVersion}-latest`];
        const builds: string[] = metadata?.[mcVersion] ?? [];
        const prefix = mcVersion + "-";
        if (builds.length) {
          return newest(builds.map(v => v.startsWith(prefix) ? v.slice(prefix.length) : v))
            .map(v => option(v, recommended ? v === recommended : !v.includes("beta")));
        }
        const fallback = [...new Set([recommended, latest].filter(v => typeof v === "string" && v))];
        if (fallback.length) return fallback.map((v, i) => option(v, i === 0));
      }
    } catch {
      // Offline fallback below
    }

    const FORGE_VERIFIED_FALLBACKS: Record<string, string[]> = {
      "26.3": ["66.1.9", "66.1.8"],
      "26.2": ["65.1.6", "65.1.5"],
      "26.1.2": ["64.1.6", "64.1.5"],
      "26.1.1": ["63.0.2"],
      "26.1": ["62.0.9"],
      "1.21.11": ["61.2.5", "61.2.4"],
      "1.21.4": ["54.1.0", "54.0.18"],
      "1.20.4": ["49.1.13"],
      "1.20.1": ["47.3.12", "47.2.20"],
      "1.19.4": ["45.3.7"],
      "1.18.2": ["40.2.21"],
      "1.16.5": ["36.2.42"],
      "1.12.2": ["14.23.5.2860"],
      "1.8.9": ["11.15.1.2318"],
    };

    const NEOFORGE_VERIFIED_FALLBACKS: Record<string, string[]> = {
      "26.3": ["26.3.0.118", "26.3.0.117"],
      "26.1.2": ["26.1.2.130", "26.1.2.129"],
      "1.21.4": ["21.4.88-beta", "21.4.76-beta"],
      "1.21.1": ["21.1.268", "21.1.92"],
    };

    const defaults: Record<Exclude<ModLoaderKind, "none">, string[]> = {
      fabric: ["0.20.1", "0.20.0", "0.19.5", "0.18.4"],
      quilt: ["0.30.2", "0.31.0-beta.6", "0.30.1", "0.29.2"],
      neoforge: NEOFORGE_VERIFIED_FALLBACKS[mcVersion] ?? [],
      forge: FORGE_VERIFIED_FALLBACKS[mcVersion] ?? [],
    };
    return defaults[loader].map((v, i) => ({
      version: v,
      stable: !v.includes("-") && !v.includes("beta") && (i === 0 || loader !== "forge"),
      loader,
    }));
  },

  async createOfflineAccount(username: string, externalYggdrasilUrl: string | null): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) {
      return invokeCommand("create_offline_account_cmd", { username, externalYggdrasilUrl });
    }
    return changePreview(s => {
      const error = offlineNameError(username, s.accounts);
      if (error) throw new Error(error);
      s.accounts.forEach((a) => (a.active = false));
      s.accounts.push({
        id: `offline-${randomId()}`,
        username: username.trim(),
        uuid: randomId(),
        account_type: "offline",
        active: true,
        skin_sha256: null,
        skin_variant: "classic",
        custom_cape_sha256: null,
        official_cape_id: null,
        official_capes: [],
        external_yggdrasil_url: externalYggdrasilUrl || null,
      });
    });
  },

  async setActiveAccount(accountId: string): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) {
      const result = accountSwitchQueue.then(() =>
        invokeCommand<LauncherStateSnapshot>("set_active_account", { accountId })
      );
      // A failed switch must release the queue for the next selection.
      accountSwitchQueue = result.then(() => {}, () => {});
      return result;
    }
    return changeAccount(accountId, (selected, state) => {
      state.accounts.forEach(account => account.active = account === selected);
    });
  },

  async removeAccount(accountId: string): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) return invokeCommand("remove_account", { accountId });
    return changeAccount(accountId, (removed, state) => {
      state.accounts = state.accounts.filter(account => account !== removed);
      if (state.accounts.length && !state.accounts.some(a => a.active)) state.accounts[0].active = true;
    });
  },

  async importAndEquipWardrobePng(
    accountId: string,
    name: string,
    base64Png: string,
    kind: WardrobeAssetKind,
    variant: SkinVariant
  ): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) {
      return invokeCommand("import_and_equip_wardrobe_png", {
        accountId,
        name,
        base64Png,
        kind,
        variant,
      });
    }
    return changeAccount(accountId, (account, { wardrobe }) => {
      let item = wardrobe.find(w => w.kind === kind && w.preview_data_url === base64Png);
      if (!item) {
        if (kind === "skin") {
          const next = wardrobe.reduce((latest, w) => {
            const number = Number(/^Skin (\d+)$/.exec(w.name)?.[1]);
            return w.kind === "skin" && Number.isSafeInteger(number) ? Math.max(latest, number) : latest;
          }, 0) + 1;
          name = `Skin ${next}`;
        }
        item = {
          sha256: randomId().replaceAll("-", ""),
          name, kind, variant,
          file_name: `${name.toLowerCase().replace(/\s+/g, "_")}.png`,
          added_at: new Date().toISOString(),
          preview_data_url: base64Png,
        };
        wardrobe.unshift(item);
      }
      equip(account, item, kind, variant);
    });
  },

  async equipExistingWardrobeItem(
    accountId: string,
    sha256: string,
    kind: WardrobeAssetKind,
    variant: SkinVariant
  ): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) {
      return invokeCommand("equip_existing_wardrobe_item", { accountId, sha256, kind, variant });
    }
    return changeAccount(accountId, (account, { wardrobe }) => {
      const item = wardrobe.find(w => w.kind === kind && w.sha256 === sha256);
      if (sha256 && !item) throw new LauncherError("not_found", "That wardrobe item was removed.");
      equip(account, item, kind, variant);
    });
  },

  async renameWardrobeSkin(sha256: string, name: string): Promise<LauncherStateSnapshot> {
    const trimmed = name.trim();
    if (!trimmed || [...trimmed].length > 64 || /[\x00-\x1f\x7f-\x9f]/.test(trimmed)) {
      throw new Error("Enter a skin name of 1 to 64 characters.");
    }
    if (isTauriDesktop()) return invokeCommand("rename_wardrobe_skin", { sha256, name: trimmed });
    return changePreview(state => {
      const skin = state.wardrobe.find(item => item.kind === "skin" && item.sha256 === sha256);
      if (!skin) throw new Error("Skin not found");
      skin.name = trimmed;
    });
  },

  async removeWardrobeItem(
    sha256: string,
    kind: WardrobeAssetKind
  ): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) {
      return invokeCommand("remove_wardrobe_item", { sha256, kind });
    }
    return changePreview(s => {
      s.wardrobe = s.wardrobe.filter((w) => !(w.sha256 === sha256 && w.kind === kind));
      s.accounts.forEach((a) => {
        if (kind === "skin" && a.skin_sha256 === sha256) equip(a, undefined, kind, a.skin_variant);
        if (kind === "cape" && a.custom_cape_sha256 === sha256) a.custom_cape_sha256 = null;
      });
    });
  },

  async selectOfficialCape(accountId: string, capeId: string | null): Promise<LauncherStateSnapshot> {
    if (isTauriDesktop()) return invokeCommand("select_official_cape_cmd", { accountId, capeId });
    return changeAccount(accountId, account => {
      account.custom_cape_sha256 = null;
      account.official_cape_id = capeId;
      for (const cape of account.official_capes ?? []) cape.state = cape.id === capeId ? "ACTIVE" : "INACTIVE";
    });
  },

  async searchModrinth(
    query: string,
    kind: ModrinthContentKind,
    mcVersion: string | null,
    loader: ModLoaderKind | null,
    offset: number
  ): Promise<{ hits: ModrinthSearchHit[]; total_hits: number }> {
    if (isTauriDesktop()) {
      return invoke("search_modrinth_cmd", { query, kind, mcVersion, loader, offset });
    }
    try {
      const facets: string[][] = [[`project_type:${kind}`]];
      if (mcVersion) facets.push([`versions:${mcVersion}`]);
      if ((kind === "mod" || kind === "modpack") && loader && loader !== "none") {
        facets.push([`categories:${loader}`]);
      }
      const url = new URL("https://api.modrinth.com/v2/search");
      url.searchParams.set("query", query);
      url.searchParams.set("facets", JSON.stringify(facets));
      url.searchParams.set("limit", String(MODRINTH_PAGE_SIZE));
      url.searchParams.set("offset", String(offset));
      const r = await fetch(url.toString());
      if (!r.ok) throw new Error(`Modrinth returned HTTP ${r.status}`);
      return await r.json();
    } catch (error) {
      if (offset > 0) throw error;
    }
    const hits = FALLBACK_MODRINTH_CATALOG.filter(
      (item) =>
        item.project_type === kind &&
        (!mcVersion || item.versions.includes(mcVersion)) &&
        (!loader || loader === "none" || kind !== "mod" || item.categories.includes(loader)) &&
        (!query || item.title.toLowerCase().includes(query.toLowerCase()))
    );
    return { hits, total_hits: hits.length };
  },

  async modrinthInventory(profileId: string, folder: string, projectId: string | null, hits: ModrinthSearchHit[] = []):
    Promise<Record<string, { name: string; version: string; update: { id: string; hash: string; label: string } | null }>> {
    if (isTauriDesktop()) return invoke("modrinth_inventory", { profileId, folder, projectId });
    const vfs = loadWebVfs();
    const files = vfs[profileId] ?? {};
    // Old previews stored simulated installs by slug and fixed size, without a project ID.
    // Match only that exact format, never uploaded archives or similarly named projects.
    const kind = folder === "mods" ? "mod" : folder === "resourcepacks" ? "resourcepack" : "shader";
    const { size } = previewContent[kind];
    let migrated = false;
    for (const hit of [...FALLBACK_MODRINTH_CATALOG, ...hits]) {
      if (hit.project_type !== kind || (projectId && projectId !== hit.project_id)) continue;
      const path = folder + "/" + previewFilename(hit.slug || hit.title, kind);
      for (const file of [files[path], files[path + ".disabled"]]) {
        if (!file || file.isDir || file.modrinthId || file.size !== size ||
            file.binary !== undefined || file.content !== undefined) continue;
        file.modrinthId = hit.project_id;
        migrated = true;
      }
    }
    if (migrated) saveWebVfs(vfs);
    return Object.fromEntries(Object.entries(files).flatMap(([path, file]) => {
      const [dir, name, ...rest] = path.split("/");
      if (rest.length || dir !== folder || file.isDir || !file.modrinthId || (projectId && projectId !== file.modrinthId)) return [];
      return [[file.modrinthId, { name, version: "", update: null }]];
    }));
  },

  async updateModrinthProject(profileId: string, folder: string, selection: { name: string; hash: string; id: string }) {
    if (isTauriDesktop()) return invoke<number>("apply_content_updates", { profileId, folder, selections: [selection] });
    // The preview inventory never reports an update, but if it ever does the
    // call must not reach a Tauri command that is not there.
    return 0;
  },

  async installModrinthToProfile(
    profileId: string,
    projectId: string,
    titleSlug: string,
    kind: ModrinthContentKind,
    datapackTarget?: DatapackInstallTarget
  ): Promise<string[]> {
    if (isTauriDesktop()) {
      return invoke("install_modrinth_to_profile_cmd", {
        profileId,
        projectId,
        kind,
        datapackTarget: datapackTarget ?? null,
      });
    }
    if (kind === "modpack") throw new Error("Install modpacks as a new profile.");
    return changeFiles(profileId, files => {
      const modifiedAt = new Date().toISOString();
      const name = previewFilename(titleSlug, kind);
      if (kind === "datapack") {
        const pack = { isDir: false, size: 320_000, modifiedAt };
        const specific = datapackTarget?.mode === "specific_worlds";
        const worlds = specific ? datapackTarget.worlds.map(w => `saves/${w}`) :
          Object.keys(files).filter(path => previewWorld(files, path));
        if (!specific) files[`datapacks_global/${name}`] = pack;
        for (const world of worlds) {
          files[`${world}/datapacks`] = { isDir: true, size: 0, modifiedAt };
          files[`${world}/datapacks/${name}`] = pack;
        }
      } else {
        const { folder, size } = previewContent[kind];
        files[`${folder}/${name}`] = { isDir: false, modrinthId: projectId, size, modifiedAt };
      }
      return [name];
    });
  },

  async modpackVersions(projectId: string): Promise<PackRelease[]> {
    if (isTauriDesktop()) return invoke("modpack_versions", { projectId });
    const response = await fetch(`https://api.modrinth.com/v2/project/${encodeURIComponent(projectId)}/version`);
    if (!response.ok) throw new Error("Could not load modpack versions");
    const versions: { id: string; version_number: string; game_versions: string[]; loaders: string[]; files: {filename: string}[] }[] = await response.json();
    return versions.filter(v => v.files.some(f => f.filename.endsWith(".mrpack")))
      .map(v => ({ id: v.id, label: [v.version_number, v.game_versions.join(", "), v.loaders.join(", ")].join(" · ") }));
  },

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
    if (isTauriDesktop()) {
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
    }
    const s = getInitialWebState();
    const created: Profile = {
      id: `modpack-${Date.now()}`,
      name: customName,
      icon,
      banner_screenshot: null,
      mc_version: "1.21.4",
      loader: "fabric",
      loader_version: "0.16.10",
      auto_update_loader: true,
      allocated_ram_mb: s.settings.default_memory_mb,
      fullscreen_override: null,
      custom_jvm_args: [],
      created_at: new Date().toISOString(),
      last_played: null,
      linked_modpack_id: projectId,
      linked_version_id: versionId,
    };
    try {
      await savePreviewProfile(created, signal);
    } catch (error) {
      if (signal.aborted && error === signal.reason) return null;
      throw error;
    }
    return created;
  },

  async listDir(profileId: string, relativeDir: string): Promise<FileNode[]> {
    if (isTauriDesktop()) return invoke("explorer_list_dir", { profileId, relativeDir });
    const vfs = loadWebVfs()[profileId] || {};
    const cleanPrefix = relativeDir.replace(/^\/+|\/+$/g, "");
    const nodes: FileNode[] = [];

    for (const [path, meta] of Object.entries(vfs)) {
      const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
      if (parent !== cleanPrefix) continue;
      const name = path.includes("/") ? path.slice(path.lastIndexOf("/") + 1) : path;
      const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
      nodes.push({
        name,
        relative_path: path,
        is_dir: meta.isDir,
        size_bytes: meta.size,
        modified_at: meta.modifiedAt,
        editable_config:
          !meta.isDir &&
          editableExtensions.has(ext),
        readable_log: !meta.isDir && ext === "log",
        is_archive: !meta.isDir && ext === "zip",
      });
    }
    return nodes.sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || a.name.localeCompare(b.name));
  },

  async createDir(profileId: string, relativeDir: string): Promise<void> {
    if (isTauriDesktop()) return invoke("explorer_create_dir", { profileId, relativeDir });
    return changeFiles(profileId, files => {
      files[relativeDir.replace(/^\/+|\/+$/g, "")] = {
        isDir: true,
        size: 0,
        modifiedAt: new Date().toISOString(),
      };
    });
  },

  async uploadFile(
    profileId: string,
    relativeDir: string,
    fileName: string,
    base64Bytes: string
  ): Promise<void> {
    if (isTauriDesktop()) {
      return invoke("explorer_upload_file", {
        profileId,
        relativeDir,
        fileName,
        base64Bytes,
      });
    }
    return changeFiles(profileId, files => {
      const cleanDir = relativeDir.replace(/^\/+|\/+$/g, "");
      const full = cleanDir ? `${cleanDir}/${fileName}` : fileName;
      files[full] = {
        isDir: false,
        size: Math.round(base64Bytes.length * 0.75),
        modifiedAt: new Date().toISOString(),
        binary: full.startsWith("saves/") ? base64Bytes.split(",").pop() : undefined,
        content: base64Bytes.startsWith("data:text") ? atob(base64Bytes.split(",")[1] || "") : undefined,
      };
    });
  },

  async extractArchive(profileId: string, archiveRelativePath: string): Promise<number> {
    if (isTauriDesktop()) {
      return invoke("explorer_extract_archive", { profileId, archiveRelativePath });
    }
    return changeFiles(profileId, files => {
      const folder = archiveRelativePath.replace(/\.zip$/i, "");
      const now = new Date().toISOString();
      files[folder] = { isDir: true, size: 0, modifiedAt: now };
      files[`${folder}/pack.mcmeta`] = {
        isDir: false,
        size: 128,
        modifiedAt: now,
        content: '{\n  "pack": {\n    "pack_format": 46,\n    "description": "Extracted inside TwilightLauncher"\n  }\n}\n',
      };
      return 1;
    });
  },

  async renameOrMove(profileId: string, fromRel: string, toRel: string): Promise<void> {
    if (isTauriDesktop()) return invoke("explorer_rename_or_move", { profileId, fromRel, toRel });
    if (fromRel === toRel) return;
    if (!fromRel || !toRel || toRel.startsWith(fromRel + "/")) throw new Error("Invalid destination.");
    return changeFiles(profileId, files => {
      const paths = Object.keys(files);
      const moving = paths.filter(path => path === fromRel || path.startsWith(fromRel + "/"));
      if (!moving.length) throw new Error("Source no longer exists.");
      if (paths.some(path => path === toRel || path.startsWith(toRel + "/"))) throw new Error("Destination already exists.");
      for (const path of moving) {
        files[toRel + path.slice(fromRel.length)] = files[path];
        delete files[path];
      }
    });
  },

  async deleteEntry(profileId: string, relativePath: string): Promise<void> {
    if (isTauriDesktop()) return invoke("explorer_delete_entry", { profileId, relativePath });
    return changeFiles(profileId, files => {
      for (const k of Object.keys(files)) {
        if (k === relativePath || k.startsWith(`${relativePath}/`)) delete files[k];
      }
    });
  },

  async readConfigText(profileId: string, relativePath: string): Promise<string> {
    if (isTauriDesktop()) return invoke("config_read_text", { profileId, relativePath });
    const vfs = loadWebVfs();
    return vfs[profileId]?.[relativePath]?.content ?? "# Empty config file\n";
  },

  async writeConfigText(profileId: string, relativePath: string, content: string): Promise<void> {
    if (isTauriDesktop()) return invoke("config_write_text", { profileId, relativePath, content });
    if (relativePath.toLowerCase().endsWith(".log")) {
      throw new Error("Log files are read-only");
    }
    return changeFiles(profileId, files => {
      files[relativePath] = {
        isDir: false,
        size: content.length,
        modifiedAt: new Date().toISOString(),
        content,
      };
    });
  },

  async importWorld(profileId: string | null, folder: boolean): Promise<string | null> {
    return invoke("import_world", { profileId, folder });
  },

  async profileWorlds(profileId: string): Promise<ProfileWorld[]> {
    if (isTauriDesktop()) return invoke("profile_worlds", { profileId });
    const files = loadWebVfs()[profileId] || {};
    return (await LauncherBridge.listProfileWorlds(profileId)).map(name => ({
      name, icon: null, modified_at: files["saves/" + name]?.modifiedAt ?? null,
    }));
  },

  async deleteWorld(profile: Profile, world: string, backup: boolean): Promise<void> {
    if (isTauriDesktop()) return invoke("delete_world", { profileId: profile.id, world, backup });
    if (!(await LauncherBridge.listProfileWorlds(profile.id)).includes(world)) throw new Error("World unavailable");
    if (backup) await LauncherBridge.saveWorld(profile, world);
    await LauncherBridge.deleteEntry(profile.id, "saves/" + world);
  },

  async saveWorld(profile: Profile, world: string): Promise<WorldSave> {
    if (isTauriDesktop()) return invoke("save_world", { profileId: profile.id, world });
    const { zipSync } = await import("fflate");
    const files = loadWebVfs([profile])[profile.id];
    const folder = "saves/" + world;
    if (!files || !previewWorld(files, folder)) throw new Error("World folder unavailable");
    const contents: Record<string, Uint8Array> = Object.create(null);
    for (const [path, entry] of Object.entries(files)) {
      if (!path.startsWith(folder + "/")) continue;
      const rel = path.slice(folder.length + 1);
      if (rel === "session.lock") continue;
      if (entry.isDir) contents[rel + "/"] = new Uint8Array();
      else if (entry.binary !== undefined) contents[rel] = decodeBytes(entry.binary);
      else if (entry.content !== undefined || !entry.size) contents[rel] = new TextEncoder().encode(entry.content ?? "");
      else throw new Error("This preview world contains simulated files without downloadable contents.");
    }
    const info = { id: randomId(), world, profile: profile.name, created_at: new Date().toISOString() };
    const zip = encodeBytes(zipSync(contents));
    await withStorageLock(previewSaveKey, () => {
      localStorage.setItem(previewSaveKey, JSON.stringify([{ ...info, zip }, ...previewSaves()]));
    });
    return info;
  },

  /**
   * The one-shot warning that this launch replaced an unreadable state file with
   * defaults, or null when the saved state loaded. Taken once per launch.
   */
  async stateRecoveryNotice(): Promise<string | null> {
    if (isTauriDesktop()) return invoke("take_state_recovery");
    return null;
  },

  async listWorldSaves(): Promise<WorldSave[]> {
    if (isTauriDesktop()) return invoke("list_world_saves");
    return previewSaves().map(({ id, world, profile, created_at }) => ({ id, world, profile, created_at }));
  },

  async deleteWorldSave(id: string): Promise<void> {
    if (isTauriDesktop()) return invoke("delete_world_save", { id });
    return withStorageLock(previewSaveKey, () => {
      const saves = previewSaves();
      const index = saves.findIndex(save => save.id === id);
      if (index < 0) throw new Error("This backup is no longer available.");
      saves.splice(index, 1);
      localStorage.setItem(previewSaveKey, JSON.stringify(saves));
    });
  },

  async restoreWorldSave(profileId: string, id: string): Promise<string> {
    if (isTauriDesktop()) return invoke("restore_world_save", { profileId, id });
    const save = previewSaves().find(s => s.id === id);
    if (!save) throw new Error("Save unavailable");
    const { unzipSync } = await import("fflate");
    const state = getInitialWebState();
    if (!state.profiles.some(p => p.id === profileId)) throw new Error("Profile unavailable");
    return withPreviewLock(() => {
      const vfs = loadWebVfs(state.profiles);
      const files = vfs[profileId];
      if (!files) throw new Error("Profile unavailable");
      // Mirrors snapshots::restore: strip what the desktop build rejects, cap at
      // 48 characters, then " (restored)", numbered on repeat — so a profile
      // restored in the browser and on the desktop ends up with the same name.
      const safe = Array.from(save.world.replace(/[^\p{L}\p{N} _-]/gu, "")).slice(0, 48).join("").trim();
      let name = safe + " (restored)";
      for (let nth = 2; files["saves/" + name]; nth++) name = safe + " (restored " + nth + ")";
      const root = "saves/" + name;
      const modifiedAt = new Date().toISOString();
      files[root] = { isDir: true, size: 0, modifiedAt };
      for (const [path, bytes] of Object.entries(unzipSync(decodeBytes(save.zip)))) {
        const isDir = path.endsWith("/");
        const relative = path.replace(/\/$/, "");
        if (relative.split("/").some(part => !part || part === "." || part === "..")) throw new Error("Invalid archived path");
        const entry: WebVfsEntry = { isDir, size: bytes.length, modifiedAt };
        if (!isDir) {
          const extension = /\.([^./]+)$/.exec(relative)?.[1].toLowerCase() ?? "";
          if (editableExtensions.has(extension) || extension === "log") {
            try {
              entry.content = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
            } catch {
              entry.binary = encodeBytes(bytes);
            }
          } else {
            entry.binary = encodeBytes(bytes);
          }
        }
        files[root + "/" + relative] = entry;
      }
      saveWebVfs(vfs);
      return name;
    });
  },

  async openWorldSavesFolder(): Promise<void> {
    if (!isTauriDesktop()) return;
    await invoke("open_world_saves_folder");
  },

  async listProfileWorlds(profileId: string): Promise<string[]> {
    if (isTauriDesktop()) return invoke("list_profile_worlds_cmd", { profileId });
    const vfs = loadWebVfs()[profileId] || {};
    return Object.keys(vfs).filter(path => previewWorld(vfs, path)).map(path => path.slice("saves/".length));
  },

  async listProfileScreenshots(profileId: string): Promise<ScreenshotItem[]> {
    if (isTauriDesktop()) return invoke("list_profile_screenshots_cmd", { profileId });
    return [
      {
        file_name: "2026-11-24_21.14.08.png",
        relative_path: "screenshots/2026-11-24_21.14.08.png",
        size_bytes: 1_420_880,
        captured_at: new Date(Date.now() - 3600_000).toISOString(),
        data_url: makeMonotoneScreenshotSvgDataUrl("OBSIDIAN CITADEL • NIGHTFALL", 1),
      },
      {
        file_name: "2026-11-23_18.02.41.png",
        relative_path: "screenshots/2026-11-23_18.02.41.png",
        size_bytes: 1_198_200,
        captured_at: new Date(Date.now() - 86400_000).toISOString(),
        data_url: makeMonotoneScreenshotSvgDataUrl("MONOLITH VALLEY • SHADERS ON", 2),
      },
      {
        file_name: "2026-11-20_09.45.12.png",
        relative_path: "screenshots/2026-11-20_09.45.12.png",
        size_bytes: 980_440,
        captured_at: new Date(Date.now() - 240000_000).toISOString(),
        data_url: makeMonotoneScreenshotSvgDataUrl("REDSTONE PERIMETER • DAY 140", 3),
      },
    ];
  },

  async listAvailableJavaMajors(): Promise<number[]> {
    if (isTauriDesktop()) {
      return invoke("list_available_java_majors_cmd");
    }
    const majors = new Set<number>([8, 17, 21, 25]);
    try {
      const r = await fetch("https://api.adoptium.net/v3/info/available_releases");
      if (r.ok) {
        const info: {
          available_lts_releases?: number[];
          most_recent_feature_release?: number;
        } = await r.json();
        for (const lts of info.available_lts_releases ?? []) {
          if (lts >= 8 && lts !== 11) majors.add(lts);
        }
        if (
          info.most_recent_feature_release &&
          info.most_recent_feature_release > 25
        ) {
          majors.add(info.most_recent_feature_release);
        }
      }
    } catch {
      // Offline fallback keeps 8, 17, 21, 25
    }
    return Array.from(majors).sort((a, b) => a - b);
  },

  async listPortableJavas(): Promise<JavaRuntimeInfo[]> {
    if (isTauriDesktop()) return invoke("list_portable_javas_cmd");
    return [previewJava(25, "25.0.5+10-jre"), previewJava(21, "21.0.9+11-jre"), previewJava(17, "17.0.17+10-jre")];
  },

  async installPortableJava(majorVersion: number): Promise<JavaRuntimeInfo> {
    if (isTauriDesktop()) return invoke("install_portable_java_cmd", { majorVersion });
    return previewJava(majorVersion);
  },

  async launchProfile(profileId: string, onLog: (line: string) => void, onStarted: () => void, world?: string, server?: string): Promise<number | null> {
    if (isTauriDesktop()) {
      const output = new Channel<string>();
      output.onmessage = onLog;
      const started = new Channel<boolean>();
      started.onmessage = onStarted;
      return invoke<number | null>("launch_profile_cmd", { profileId, output, started, world, server });
    }

    const demo = [
      "[Preview] Simulating a Minecraft launch.",
      "[Preview] Loading profile settings.",
      "[Preview] Simulation finished.",
    ];
    onLog(demo[0]);
    await new Promise(resolve => setTimeout(resolve, 300));
    onLog(demo[1]);
    await new Promise(resolve => setTimeout(resolve, 600));
    onLog(demo[2]);
    // Report the running phase so the preview shows the idle screen for a few
    // seconds, the same way a real launch hands the machine to the game.
    onStarted();
    onLog("[Preview] Game window open. Launcher idling…");
    await new Promise(resolve => setTimeout(resolve, 4000));
    onLog("[Preview] Game closed.");
    await changeFiles(profileId, files => {
      const modifiedAt = new Date().toISOString();
      const content = demo.join("\n") + "\n";
      files.logs ??= { isDir: true, size: 0, modifiedAt };
      files["logs/latest.log"] = { isDir: false, size: content.length, content, modifiedAt };
    });
    return 0;
  },
};

const FALLBACK_MODRINTH_CATALOG: ModrinthSearchHit[] = [
  {
    project_id: "AANobbMI",
    slug: "sodium",
    title: "Sodium",
    description: "The fastest and most compatible rendering optimization mod for Minecraft.",
    author: "jellysquid3",
    project_type: "mod",
    downloads: 48_200_000,
    icon_url: null,
    categories: ["fabric", "neoforge", "quilt", "optimization"],
    versions: ["1.21.4", "1.21.1", "1.20.1"],
    latest_version: "0.6.5",
  },
  {
    project_id: "P7dR8mSH",
    slug: "fabric-api",
    title: "Fabric API",
    description: "Lightweight and modular API providing common hooks for Fabric mods.",
    author: "modmuss50",
    project_type: "mod",
    downloads: 94_100_000,
    icon_url: null,
    categories: ["fabric", "library"],
    versions: ["1.21.4", "1.21.1", "1.20.1"],
    latest_version: "0.114.0",
  },
  {
    project_id: "YL57xq9U",
    slug: "iris",
    title: "Iris Shaders",
    description: "Modern shader pack loader for Minecraft paired seamlessly with Sodium.",
    author: "coderbot",
    project_type: "mod",
    downloads: 36_400_000,
    icon_url: null,
    categories: ["fabric", "neoforge", "quilt"],
    versions: ["1.21.4", "1.21.1", "1.20.1"],
    latest_version: "1.8.5",
  },
  {
    project_id: "1KVo5zza",
    slug: "fabulously-optimized",
    title: "Fabulously Optimized",
    description: "Performance and graphics enhancement modpack matching Vanilla feel.",
    author: "robotkoer",
    project_type: "modpack",
    downloads: 11_900_000,
    icon_url: null,
    categories: ["fabric", "optimization", "multiplayer"],
    versions: ["1.21.4", "1.21.1"],
    latest_version: "6.4.0",
  },
  {
    project_id: "HVnmMxH1",
    slug: "complementary-unbound",
    title: "Complementary Shaders - Unbound",
    description: "High-contrast atmospheric shaderpack with crisp lighting and water.",
    author: "EminGT",
    project_type: "shader",
    downloads: 29_500_000,
    icon_url: null,
    categories: ["iris", "optifine"],
    versions: ["1.21.4", "1.20.1"],
    latest_version: "r5.3",
  },
  {
    project_id: "w0TnApzs",
    slug: "bare-bones",
    title: "Bare Bones",
    description: "Clean, crisp minimalist texture pack stripping visual noise to essentials.",
    author: "RobotPants",
    project_type: "resourcepack",
    downloads: 6_800_000,
    icon_url: null,
    categories: ["simplistic", "16x"],
    versions: ["1.21.4", "1.20.1"],
    latest_version: "1.21.4",
  },
  {
    project_id: "8ooWzSQP",
    slug: "terralith",
    title: "Terralith",
    description: "Overworld world-generation datapack adding 95+ biomes using purely Vanilla blocks.",
    author: "StardustLabs",
    project_type: "datapack",
    downloads: 14_200_000,
    icon_url: null,
    categories: ["worldgen"],
    versions: ["1.21.4", "1.21.1", "1.20.1"],
    latest_version: "2.5.7",
  },
];
