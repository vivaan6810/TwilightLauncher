# TwilightLauncher — Architecture & Product Specification

## 1. Core Identity & Tech Stack
- **Name:** TwilightLauncher
- **Repository:** `https://github.com/vivo6810/minecraftlauncher`
- **Stack:** Rust (`crates/twilight-core`) + Tauri v2 (`src-tauri`) + React / TypeScript / Tailwind CSS / Framer Motion (`src`).
- **Platforms:** Windows (`.exe` portable, NSIS `-setup.exe`, `.msi`) & Linux (`.AppImage`, `.deb`, `.rpm`) built automatically via GitHub Actions (`.github/workflows/build.yml`).
- **Visual Style:** Strict Monotone palette (Pure Obsidian Dark default + Crisp Paper Light toggle), GPU-accelerated stretch/bounce spring animations, dedicated Start Screen, Dynamic Island activity pill, and `Ctrl + K` Command Palette.

## 2. Window & Launch Defaults
- **On-Launch Action:** Default = **Minimize on Launch** (user-configurable: Keep Open, Minimize, Minimize to System Tray, Close Launcher + Restore on Game Exit).
- **Auto-Enable Fullscreen:** Default = **OFF** (user-configurable toggle passing `--fullscreen`).

## 3. Home
- Recent worlds and servers with cached destination icons where available.
- Recent profiles with Play buttons, and a separate page for the full profile library.

## 4. Accounts, Skins, Capes & Wardrobe History
- Multiple accounts saved simultaneously with 1-click switching.
- **Java Premium (Microsoft):** User-provided `.png` skin upload + official Mojang Cape selector.
- **Offline (`authlib-injector`):** Built-in localhost Yggdrasil server in Rust (plus optional external Yggdrasil URL) serving user-provided `.png` skins and `.png` capes in-game.
- **Persistent Wardrobe:** Automatically saves previously used skins & capes (deduplicated by SHA-256) for instant reuse.
- **Linked (Horizon) Java sessions:** `horizon-launcher account session --json` forces a full Microsoft → Xbox → Minecraft renewal on every call (measured ~6 s cold and warm). Twilight keeps the returned Java token in memory only, keyed by account ID and Minecraft UUID, and reuses it until one hour before the expiry Horizon reports in `account list` (Horizon's own renewal margin). It is dropped on Horizon sign-in, sign-out, account removal, and after a Mojang 401, which triggers exactly one fresh session.
- **Session errors are classified:** Horizon's `{"authentication": {state}}` reply maps to sign-in required, ownership required, or a temporary retry; helper failures and Mojang HTTP failures (401/429/400/timeout) have separate messages. Wardrobe stage timings go to stderr as `[wardrobe] <stage>: <outcome> in <ms> ms` with no tokens or response bodies.

## 5. Multi-Profile, Live Version Switcher & Mod Loaders
- Live Mojang `version_manifest_v2.json` Version Switcher (new releases & snapshots appear automatically).
- Mod Loaders: `None (Vanilla)` *(default)*, `Fabric`, `Quilt`, `NeoForge`, `Forge`.
- Configurable loader version (**defaults to `Latest`**) + **Auto-Update Mod Loader** toggle.

## 6. Dual-Mode Modrinth Integration
- Supports **Mods, Modpacks (`.mrpack`), Resource Packs, Shader Packs, Data Packs**.
- **Profile-Scoped Mode:** Locked to that profile's MC version & loader; Data Packs prompt for specific worlds or **All Worlds** (staged in `datapacks_global/`).
- **Universal Home Screen Mode:** Prompts for Target Profile on install (2-step Profile -> Worlds/All-Worlds for Data Packs); Modpacks create a brand-new standalone profile.

## 7. In-Profile File Explorer, Config Editor, Screenshots & Diagnostics
- **Built-in File Explorer:** Add `.jar`s/files, extract `.zip` archives, create folders, rename, delete, and edit config files in the **Monotone Config Editor**.
- **Screenshots Lightbox:** Gallery from `/screenshots`, zoom Lightbox, 1-click **Copy Image to Clipboard**, **Set as Profile Banner**.
- **Automatic Portable Java Manager:** Managed Eclipse Temurin OpenJDK 8 / 17 / 21 in `shared/java/`.
- **Human-Readable Crash Doctor** + privacy-scrubbed `mclo.gs` sharing.
- **Linux Gaming Tools:** `DRI_PRIME=1`, NVIDIA Prime, Native Wayland GLFW, `gamemoderun`, `mangohud`.

## 8. Strict Storage Isolation (No Hardlink Cache)
- Shared globally ONLY when 100% common across all loaders: `shared/assets/`, `shared/java/`, `shared/vanilla/`.
- Mod loaders isolated in `loaders/<loader>/`.
- Profiles 100% standalone in `instances/<profile>/`.
- Deferred to Phase 2: Quick-Play straight into world/server.

## 9. Release Status
- **v1.1.7:** profile icons (presets + upload), Home card → profile Content tab, Dark/Light/OLED/Custom backgrounds with accent top line, cropped official cape thumbnails.
- **v1.1.8 (in progress):** linked Java session reuse, classified wardrobe errors, and an "Applying to Minecraft…" status.
- **Root cause (confirmed in code):** every wardrobe open, skin/cape change, and Java launch for a linked account asked Horizon for a new session, which forces a full renewal (~6 s each). Any temporary Horizon `retry` reply (network, rate limit, busy lock) was shown as "Sign in again", which looked like an invalidated session even though Horizon still reported the account as ready.
- **Still needs a live check:** with a linked account, apply a skin, equip and hide a cape, then launch Java and Rust Edition; confirm the `[wardrobe]` timings and that no "sign in again" appears while Horizon reports `ready`.
