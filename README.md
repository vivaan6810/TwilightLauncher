# TwilightLauncher

> **Ultra-lightweight, strict monotone Minecraft: Java Edition launcher built from scratch with Rust, Tauri v2, and React.**

[![Build & Release TwilightLauncher](https://github.com/vivaan6810/TwilightLauncher/actions/workflows/build.yml/badge.svg)](https://github.com/vivaan6810/TwilightLauncher/actions/workflows/build.yml)

---

## Horizon Rust Edition

Choose **Sign in with Microsoft** in Twilight’s account picker or Accounts settings. The official Horizon helper verifies ownership and supplies the account session for Java and Rust Edition. Sign in through Twilight again if you previously used an individual Rust profile sign-in.

From **Profiles → New Profile → Rust Edition**, open the profile gear to select and prepare a release. **Content** shows installed content and **Add content** opens the catalogue. Native mods require explicit permission. Game output appears under Live Logs.

Twilight verifies the helper archive against GitHub’s SHA-256 release digest. Profiles keep separate game directories and prepared releases. The Horizon helper shares its account and release cache across profiles. [Horizon requirements](https://github.com/horizon-rust/horizon/tree/main/launcher)

## Highlights

- **Ultra-Lightweight Footprint:** Native **Rust (`twilight-core`) + Tauri v2** desktop architecture (~80–120 MB RAM) with concurrent async SHA-1 asset & library verification.
- **Monotone UI & Spring Physics:** Frameless custom window (`decorations: false`), obsidian/paper monotone chrome while preserving full original colors on all mods, skins, capes, and screenshots, plus a **`Ctrl + K` Command Palette**.
- **Window & Launch Controls:** User-configurable on-launch window behavior (**defaults to Minimize on Launch**, with options for *Keep Open*, *Minimize to System Tray*, and *Close Launcher*) + **Auto-Enable Fullscreen** toggle (**OFF** by default).
- **Multi-Account + Skins, Capes & Persistent Wardrobe:**
  - **Java Premium (Microsoft OAuth):** Upload user-provided `.png` skins (`Classic` / `Slim`) and switch official Mojang Capes.
  - **Offline Mode (`authlib-injector`):** Built-in zero-config **localhost Yggdrasil skin & cape server** in Rust (plus optional external Yggdrasil URL) so user-provided `.png` skins and custom `.png` capes render in-game offline.
  - **Previously Used Wardrobe:** Deduplicates and stores every skin and cape by SHA-256 for 1-click re-equipping anytime.
- **Multi-Profile, Live Version Switcher & All Mod Loaders:**
  - Automatically syncs new Minecraft releases & snapshots from Mojang's live `version_manifest_v2.json`.
  - Supports **`None (Vanilla)`** *(default)*, **Fabric**, **Quilt**, **NeoForge**, and **Forge**.
  - Configurable loader version (**defaults to `Latest`**) with per-profile **Auto-Update Mod Loader**.
- **Dual-Entry Modrinth Suite (`Mods` • `Modpacks` • `Resource Packs` • `Shader Packs` • `Data Packs`):**
  - **From Inside a Profile:** Pre-locked to that profile's Minecraft version & mod loader; Data Packs let you pick specific worlds or **All Worlds** (staged automatically even if 0 worlds exist yet).
  - **From the Home Screen (Universal):** Prompts for a compatible Target Profile (plus 2-step Profile → World/All-Worlds picker for Data Packs), while **Modpacks (`.mrpack`)** automatically create a brand-new standalone profile.
- **Built-In Directory Explorer, Config Editor & Screenshots Lightbox:**
  - Manage profile files directly inside TwilightLauncher: add `.jar`s, extract `.zip` archives, create folders, rename, delete, and edit `.toml` / `.json` / `.properties` / `.txt` files in the built-in **Monotone Config Editor**.
  - Dedicated **Screenshots** gallery per profile with zoom Lightbox, **1-click Copy Image to Clipboard**, and **Set as Profile Banner**.
- **Automatic Portable Java Manager, Crash Doctor & Linux Gaming Tools:**
  - Auto-downloads isolated portable Eclipse Temurin OpenJDK **8 / 17 / 21 / 25+** runtimes matching Mojang's `javaVersion` metadata per Minecraft release.
  - **Human-Readable Crash Doctor** translates JVM stack traces into plain English with 1-click fixes and privacy-scrubbed `mclo.gs` sharing.
  - First-class **Linux Gaming Toggles**: `DRI_PRIME=1` dGPU, NVIDIA Prime Offload, Native Wayland GLFW, Feral `gamemoderun`, and `mangohud`.

---

## Strict Storage Isolation Architecture

TwilightLauncher avoids cross-profile config/mod collisions by only sharing files that are **100% identical across all mod loaders**:

```text
TwilightLauncherData/
├── shared/
│   ├── assets/          # Common Mojang sound/lang objects (identical across all loaders)
│   ├── java/            # Portable OpenJDK 8 / 17 / 21 runtimes (identical across all loaders)
│   └── vanilla/         # Untouched Mojang client.jar & pure Vanilla libraries
├── loaders/
│   ├── fabric/          # Isolated Fabric loader JARs (never touches shared/vanilla)
│   ├── quilt/           # Isolated Quilt loader JARs
│   ├── neoforge/        # Isolated NeoForge JARs & installer outputs
│   └── forge/           # Isolated Forge JARs & installer outputs
├── instances/
│   └── <profile-id>/    # 100% standalone mods/, config/, resourcepacks/, shaderpacks/, saves/, screenshots/
└── wardrobe/
    ├── skins/           # SHA-256 history of user-provided .png skins
    └── capes/           # SHA-256 history of user-provided .png capes
```

---

## Repository Structure

```text
.
├── .github/workflows/build.yml   # CI/CD compiling Windows (.exe, NSIS, .msi) & Linux (.AppImage, .deb, .rpm)
├── crates/twilight-core/         # Pure Rust UI-independent launcher engine & unit tests
├── src-tauri/                    # Tauri v2 desktop bridge, capabilities & window controls
└── src/                          # React + TypeScript + Tailwind CSS + Framer Motion monotone UI
```

---

## Development & Building Locally

### Prerequisites
- **Rust** (stable via `rustup`)
- **Node.js** 20+ & `npm`
- **Linux system packages** (Ubuntu/Debian):
  ```bash
  sudo apt-get update
  sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf rpm
  ```

### Run in Development
```bash
npm install
cargo test -p twilight-core
npm run tauri dev
```

### Build Native Installers (`.exe`, `.msi`, `.AppImage`, `.deb`, `.rpm`)
```bash
npm run tauri build
```

---

## Automated GitHub Actions Builds & Releases

The CI/CD workflow (`.github/workflows/build.yml`) runs **exclusively on `main`** (on every push/merge to `main` or manual **Run workflow** dispatch on `main`), building Windows and Linux installers in parallel with Rust/npm/Tauri caching and automatically publishing the GitHub Release matching `src-tauri/tauri.conf.json` (currently **`v1.0.1`**):
- **Windows (`windows-latest`):** Portable `TwilightLauncher-portable-x64.exe`, NSIS `*-setup.exe`, and WiX `*.msi`
- **Linux (`ubuntu-22.04`):** `*-Slim.AppImage`, `*.deb`, and `*.rpm`

The Slim AppImage has a 30 MB build limit and uses the Linux system's WebKitGTK 4.1 and GTK 3 libraries. On Arch or CachyOS, install `webkit2gtk-4.1` if it is missing. On Ubuntu, the runtime package is `libwebkit2gtk-4.1-0`. The DEB and RPM remain available for package-manager installs.
- **Checksums:** `SHA256SUMS.txt` attached automatically to the GitHub Release

---

## License

Licensed under the [Apache License, Version 2.0](./LICENSE).

### Microsoft Java account sign-in

Twilight starts Minecraft sign-in through Xbox SISU and opens the returned Microsoft page in the default browser with PKCE. Configure the decimal Xbox title ID for the same registration in `TWILIGHT_XBOX_TITLE_ID` at build time or runtime. Register a public client for personal
Microsoft accounts, register http://localhost as a Mobile and desktop redirect URI, and obtain Minecraft Java API
approval for the application's client ID. Set `TWILIGHT_MICROSOFT_CLIENT_ID`
when building the desktop launcher or in its environment when running it.
For example, on Linux:

```sh
TWILIGHT_MICROSOFT_CLIENT_ID="your-public-client-id" ./TwilightLauncher_1.1.6_amd64-Slim.AppImage
```

The launcher opens Microsoft's account chooser in the default browser and receives the result on a temporary loopback port.
Sign in with the account that has Java Edition access. Twilight renews the session before launching or syncing wardrobe changes.
Accounts added before renewal support need one new sign-in to enable it. The client ID is public. A
client secret is unnecessary for this flow.
