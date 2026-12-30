use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLaunchAction {
    KeepOpen,
    #[default]
    Minimize,
    MinimizeToTray,
    Close,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonotoneTheme {
    Light,
    #[default]
    Dark,
    Oled,
    Seasonal,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LinuxGamingConfig {
    pub discrete_gpu_dri_prime: bool,
    pub nvidia_prime_offload: bool,
    pub wayland_native_glfw: bool,
    pub feral_gamemode: bool,
    pub mangohud: bool,
}

fn default_announcements_enabled() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub microsoft_client_id: Option<String>,
    /// Base URL of the optional cloud account API (e.g. a self-hosted deployment).
    /// Production cloud backend origin; requests append `/api/v1/...` to it.
    /// The Settings UI no longer edits it, but a saved value is still honoured.
    /// Offline play, Microsoft sign-in and the local wardrobe never depend on it.
    pub cloud_api_base_url: Option<String>,
    /// Show one-time launcher announcements from the backend. Opted in by
    /// default, including for state files written before this field existed.
    #[serde(default = "default_announcements_enabled")]
    pub announcements_enabled: bool,
    /// Seen announcement keys (`id` + version, see `announcements`), oldest
    /// first. Announcements are shown once per key.
    #[serde(default)]
    pub seen_announcements: Vec<String>,
    /// Configurable window action when Minecraft starts. Defaults to Minimize.
    pub window_launch_action: WindowLaunchAction,
    /// Automatically pass --fullscreen to Minecraft on launch. Defaults to false (OFF).
    pub auto_fullscreen: bool,
    /// Restore launcher window when the Minecraft process exits.
    pub restore_on_game_close: bool,
    /// Palette used by the launcher.
    pub theme: MonotoneTheme,
    pub weather_particles: bool,
    pub map_options: crate::worldmap::Options,
    pub weather_ground: bool,
    pub weather_robot: bool,
    pub weather_interactions: bool,
    pub weather_cottage: bool,
    pub weather_tree: bool,
    pub accent_color: Option<String>,
    pub background_image: Option<String>,
    pub custom_background_enabled: Option<bool>,
    pub background_blur: u8,
    pub background_fit: String,
    pub background_brightness: u8,
    pub background_paused: bool,
    pub background_economy: bool,
    /// Default memory allocation for newly created profiles (MB).
    pub default_memory_mb: u32,
    /// Concurrent HTTP download workers.
    pub concurrent_downloads: usize,
    /// Global extra JVM arguments.
    pub global_jvm_args: Vec<String>,
    /// Linux-specific gaming performance & GPU toggles.
    pub linux_gaming: LinuxGamingConfig,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            microsoft_client_id: None,
            cloud_api_base_url: Some("https://twilightbackend.vercel.app".to_owned()),
            announcements_enabled: true,
            seen_announcements: Vec::new(),
            window_launch_action: WindowLaunchAction::Minimize,
            auto_fullscreen: false,
            restore_on_game_close: true,
            theme: MonotoneTheme::Dark,
            weather_particles: true,
            map_options: Default::default(),
            weather_ground: true,
            weather_robot: true,
            weather_interactions: true,
            weather_cottage: true,
            weather_tree: true,
            accent_color: None,
            background_image: None,
            custom_background_enabled: None,
            background_blur: 0,
            background_fit: "cover".into(),
            background_brightness: 45,
            background_paused: false,
            background_economy: false,
            default_memory_mb: 4096,
            concurrent_downloads: 24,
            global_jvm_args: vec![
                "-XX:+UnlockExperimentalVMOptions".to_string(),
                "-XX:+UseG1GC".to_string(),
                "-XX:G1NewSizePercent=20".to_string(),
                "-XX:G1ReservePercent=20".to_string(),
                "-XX:MaxGCPauseMillis=50".to_string(),
                "-XX:G1HeapRegionSize=32M".to_string(),
            ],
            linux_gaming: LinuxGamingConfig::default(),
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModLoaderKind {
    #[default]
    None,
    Fabric,
    Quilt,
    Neoforge,
    Forge,
}

impl ModLoaderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Neoforge => "neoforge",
            Self::Forge => "forge",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Assigned by the launcher. A missing value denotes an old ID-based folder.
    pub folder: Option<String>,
    pub id: String,
    pub name: String,
    pub icon: String,
    pub banner_screenshot: Option<String>,
    pub mc_version: String,
    /// Defaults to ModLoaderKind::None
    pub loader: ModLoaderKind,
    /// Defaults to "latest" when a mod loader is active; None when loader == ModLoaderKind::None
    pub loader_version: String,
    /// Automatically keep the selected mod loader updated to the latest compatible build
    pub auto_update_loader: bool,
    pub allocated_ram_mb: u32,
    pub fullscreen_override: Option<bool>,
    pub custom_jvm_args: Vec<String>,
    pub created_at: String,
    pub last_played: Option<String>,
    #[serde(default)]
    pub imported_seconds: u64,
    pub horizon: bool,
    pub horizon_native: bool,
    pub linked_modpack_id: Option<String>,
    pub linked_version_id: Option<String>,
    pub settings_source: Option<String>,
    /// True: the profile launches in its own folder. False (what newly
    /// created profiles get): it launches in the single shared game folder,
    /// mirroring OneClient's default shared clusters — saves live in the
    /// shared folder while mods/config stay per-profile and are mirrored in
    /// at launch. Profiles saved before this field existed keep their
    /// private folder (see `legacy_isolated_game_dir`).
    #[serde(default = "legacy_isolated_game_dir")]
    pub isolated_game_dir: bool,
}

/// Profiles from state files that predate `isolated_game_dir` have their
/// worlds in their own folder; flipping them to shared would hide them.
fn legacy_isolated_game_dir() -> bool {
    true
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: "New Profile".to_string(),
            folder: None,
            icon: "cube".to_string(),
            banner_screenshot: None,
            mc_version: "26.3".to_string(),
            loader: ModLoaderKind::None,
            loader_version: "latest".to_string(),
            auto_update_loader: true,
            allocated_ram_mb: 4096,
            fullscreen_override: None,
            custom_jvm_args: Vec::new(),
            created_at: chrono::Utc::now().to_rfc3339(),
            last_played: None,
            imported_seconds: 0,
            horizon: false,
            horizon_native: false,
            linked_modpack_id: None,
            linked_version_id: None,
            settings_source: None,
            isolated_game_dir: false,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinVariant {
    #[default]
    Classic,
    Slim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WardrobeAssetKind {
    Skin,
    Cape,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WardrobeItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_url: Option<String>,
    pub sha256: String,
    pub name: String,
    pub kind: WardrobeAssetKind,
    pub variant: SkinVariant,
    pub file_name: String,
    pub added_at: String,
    pub preview_data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfficialMojangCape {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    Microsoft,
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub uuid: String,
    pub account_type: AccountType,
    pub active: bool,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    /// The tokens above are kept in the OS keychain, so `save_state` leaves them out of the file.
    #[serde(default)]
    pub secrets_in_keychain: bool,
    /// Computed only when redacting a snapshot for the UI.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub secrets_in_file: Option<bool>,
    #[serde(default)]
    pub microsoft_token_client_id: Option<String>,
    #[serde(default)]
    pub sisu_redirect_uri: Option<String>,
    pub access_expires_at: Option<i64>,
    pub skin_sha256: Option<String>,
    /// Minecraft texture URL that `skin_sha256` was imported from. Texture URLs are
    /// content-addressed, so an unchanged URL means the saved skin is still current.
    #[serde(default)]
    pub skin_texture_url: Option<String>,
    #[serde(default)]
    pub pending_skin_upload: bool,
    pub skin_variant: SkinVariant,
    /// For Offline accounts via authlib-injector: SHA-256 of user-provided cape in Wardrobe
    pub custom_cape_sha256: Option<String>,
    /// For Microsoft Premium accounts: selected official Mojang cape ID
    pub official_cape_id: Option<String>,
    pub official_capes: Vec<OfficialMojangCape>,
    /// Retained for settings compatibility; offline texture launches always use the embedded server.
    pub external_yggdrasil_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModrinthContentKind {
    Mod,
    Modpack,
    Resourcepack,
    Shader,
    Datapack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", content = "worlds", rename_all = "snake_case")]
pub enum DatapackInstallTarget {
    /// Copies into all existing worlds AND stages in `<profile>/datapacks_global/` for future worlds
    AllWorlds,
    /// Copies into specific world folder names under `<profile>/saves/<world>/datapacks/`
    SpecificWorlds(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthSearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub project_type: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub categories: Vec<String>,
    pub versions: Vec<String>,
    pub latest_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    pub name: String,
    pub relative_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: String,
    pub editable_config: bool,
    #[serde(default)]
    pub readable_log: bool,
    pub is_archive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotItem {
    pub file_name: String,
    pub relative_path: String,
    pub size_bytes: u64,
    pub captured_at: String,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaRuntimeInfo {
    pub major_version: u32,
    pub vendor: String,
    pub version_string: String,
    pub executable_path: String,
    pub managed_portable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherStateSnapshot {
    pub settings: LauncherSettings,
    pub profiles: Vec<Profile>,
    pub accounts: Vec<Account>,
    pub wardrobe: Vec<WardrobeItem>,
}
