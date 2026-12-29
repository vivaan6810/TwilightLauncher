export type WindowLaunchAction =
  | "keep_open"
  | "minimize"
  | "minimize_to_tray"
  | "close";

export type MonotoneTheme = "light" | "dark" | "oled" | "seasonal";

export type ModLoaderKind = "none" | "fabric" | "quilt" | "neoforge" | "forge";

export type SkinVariant = "classic" | "slim";

export type WardrobeAssetKind = "skin" | "cape";

export type AccountType = "microsoft" | "offline";

export type ModrinthContentKind =
  | "mod"
  | "modpack"
  | "resourcepack"
  | "shader"
  | "datapack";

export interface LinuxGamingConfig {
  discrete_gpu_dri_prime: boolean;
  nvidia_prime_offload: boolean;
  wayland_native_glfw: boolean;
  feral_gamemode: boolean;
  mangohud: boolean;
}

export interface LauncherSettings {
  microsoft_client_id?: string | null;
  cloud_api_base_url?: string | null;
  /** Show one-time launcher announcements. Missing on old state = on. */
  announcements_enabled?: boolean;
  /** Seen announcement keys, oldest first (see lib/announcements). */
  seen_announcements?: string[];
  window_launch_action: WindowLaunchAction;
  auto_fullscreen: boolean;
  restore_on_game_close: boolean;
  theme: MonotoneTheme;
  map_options?: { water: boolean; shading: boolean; altitude_shading: boolean };
  weather_particles?: boolean;
  weather_ground?: boolean;
  weather_robot?: boolean;
  weather_interactions?: boolean;
  weather_cottage?: boolean;
  weather_tree?: boolean;
  accent_color?: string | null;
  background_image?: string | null;
  background_blur?: number;
  background_fit?: "cover" | "contain" | "fill" | "none";
  background_brightness?: number;
  background_paused?: boolean;
  background_economy?: boolean;
  custom_background_enabled?: boolean | null;
  default_memory_mb: number;
  concurrent_downloads: number;
  global_jvm_args: string[];
  linux_gaming: LinuxGamingConfig;
}

export type AnnouncementLevel = "info" | "warning" | "critical";

export interface Announcement {
  id: string;
  title: string;
  body: string;
  level: AnnouncementLevel;
  created_at: string;
  updated_at: string;
  expires_at: string | null;
  url: string | null;
}

export interface Profile {
  id: string;
  name: string;
  icon: string;
  banner_screenshot: string | null;
  mc_version: string;
  loader: ModLoaderKind;
  loader_version: string;
  auto_update_loader: boolean;
  allocated_ram_mb: number;
  fullscreen_override: boolean | null;
  custom_jvm_args: string[];
  created_at: string;
  last_played: string | null;
  imported_seconds?: number;
  horizon?: boolean;
  horizon_native?: boolean;
  linked_modpack_id: string | null;
  linked_version_id?: string | null;
  settings_source?: string | null;
  /** True: launches in its own folder. False: launches in the shared game
      folder (saves shared; mods/config mirrored in per launch). */
  isolated_game_dir: boolean;
}

export interface WardrobeItem {
  cape_url?: string;
  sha256: string;
  name: string;
  kind: WardrobeAssetKind;
  variant: SkinVariant;
  file_name: string;
  added_at: string;
  preview_data_url: string;
}

export interface OfficialMojangCape {
  id: string;
  alias: string;
  url: string;
  state: string;
}

export interface Account {
  id: string;
  username: string;
  uuid: string;
  account_type: AccountType;
  active: boolean;
  access_token?: string | null;
  pending_skin_upload?: boolean;
  /** Sign-in tokens are in the OS keychain (Java-only Microsoft accounts, 1.1.9+). */
  secrets_in_keychain?: boolean;
  secrets_in_file?: boolean;
  skin_sha256: string | null;
  skin_variant: SkinVariant;
  custom_cape_sha256: string | null;
  official_cape_id: string | null;
  official_capes: OfficialMojangCape[];
  external_yggdrasil_url: string | null;
}

export interface LauncherStateSnapshot {
  settings: LauncherSettings;
  profiles: Profile[];
  accounts: Account[];
  wardrobe: WardrobeItem[];
}

export interface MinecraftVersionEntry {
  id: string;
  type: "release" | "snapshot" | "old_beta" | "old_alpha" | string;
  url: string;
  time: string;
  releaseTime: string;
}

export interface VersionManifest {
  latest: {
    release: string;
    snapshot: string;
  };
  versions: MinecraftVersionEntry[];
}

export interface LoaderVersionOption {
  version: string;
  stable: boolean;
  loader: ModLoaderKind;
}

export type DatapackInstallTarget =
  | { mode: "all_worlds" }
  | { mode: "specific_worlds"; worlds: string[] };

export interface ModrinthSearchHit {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  project_type: string;
  downloads: number;
  icon_url: string | null;
  categories: string[];
  versions: string[];
  latest_version: string | null;
}

export interface FileNode {
  name: string;
  relative_path: string;
  is_dir: boolean;
  size_bytes: number;
  modified_at: string;
  editable_config: boolean;
  readable_log?: boolean;
  is_archive: boolean;
}

export interface ScreenshotItem {
  file_name: string;
  relative_path: string;
  size_bytes: number;
  captured_at: string;
  data_url: string;
}

export interface JavaRuntimeInfo {
  major_version: number;
  vendor: string;
  version_string: string;
  executable_path: string;
  managed_portable: boolean;
}

/** A server entry from the cloud API's approved server list. */
export interface CloudServer {
  id: string;
  name: string;
  platform?: unknown;
  maintenance?: boolean;
  status?: unknown;
  online_mode?: unknown;
  port?: unknown;
  supported_protocol_versions?: unknown;
  /** Join address when the backend provides one (string or {host, port}). */
  address?: unknown;
}

/** Shared motion tokens (review-animations standards). */
/** Strong ease-out for UI that enters or responds (Emil Kowalski's --ease-out). */
export const EASE_OUT = [0.23, 1, 0.32, 1] as const;

/** Press feedback: subtle and quick, interruptible because it is a transition. */
export const PRESS_TAP = { scale: 0.97 };
export const PRESS_TRANSITION = { duration: 0.16, ease: EASE_OUT };

/** Modals open without overshoot from just below full size and close a little faster. */
export const MODAL_IN = { opacity: 0, scale: 0.96 };
export const MODAL_SHOWN = { opacity: 1, scale: 1 };
export const MODAL_OUT = { opacity: 0, scale: 0.97, transition: { duration: 0.15, ease: EASE_OUT } };
export const MODAL_TRANSITION = { duration: 0.2, ease: EASE_OUT };

/** Panels that resize settle without overshoot. */
export const PANEL_TRANSITION = { duration: 0.25, ease: EASE_OUT };

/** Sliding active indicators keep a little spring without visible wobble. */
export const INDICATOR_SPRING = { type: "spring" as const, duration: 0.3, bounce: 0.15 };
