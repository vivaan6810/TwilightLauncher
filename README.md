# TwilightLauncher

**A lightweight, open-source Minecraft launcher for Windows and Linux**, built with Rust and Tauri v2. It manages Java Edition profiles, mods, modpacks, resource packs, shaders, worlds and accounts — with Modrinth browsing, automatic mod updates, world backups, live launch logs and Horizon Rust Edition support.

[![Build & Release](https://github.com/vivaan6810/TwilightLauncher/actions/workflows/build.yml/badge.svg)](https://github.com/vivaan6810/TwilightLauncher/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/vivaan6810/TwilightLauncher)](https://github.com/vivaan6810/TwilightLauncher/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/vivaan6810/TwilightLauncher/total)](https://github.com/vivaan6810/TwilightLauncher/releases)
[![License](https://img.shields.io/github/license/vivaan6810/TwilightLauncher)](./LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue)

**[Download the latest release →](https://github.com/vivaan6810/TwilightLauncher/releases/latest)**

<!-- Add a real screenshot here once captured, for example:
<img src="docs/screenshot-profiles.png" width="820" alt="TwilightLauncher profile screen showing Minecraft Java Edition profiles with banners, loaders and versions">
-->

## Installation

Download the asset for your system from the [latest release](https://github.com/vivaan6810/TwilightLauncher/releases/latest). Every release ships a `SHA256SUMS.txt` for verification.

| Platform | Files | Notes |
| --- | --- | --- |
| Windows | `TwilightLauncher-portable-x64.exe`, `TwilightUpdater.exe`, `*-setup.exe` (NSIS), `*.msi` | Portable build runs without installing. |
| Linux | `*-Slim.AppImage`, `*.deb`, `*.rpm` | AppImage for distros that ship WebKitGTK 4.1 and GTK 3; DEB/RPM for package managers. |

The Slim AppImage stays under 30 MB by using your system's WebKitGTK 4.1 and GTK 3 libraries, so it needs those installed. It checks them at startup and exits with the install command for your distro if either is missing — Arch and CachyOS want `webkit2gtk-4.1`, Ubuntu wants `libwebkit2gtk-4.1-0`, Fedora wants `webkit2gtk4.1`. The DEB and RPM pull those in through the package manager.

A browser download usually drops the executable bit, so mark the AppImage executable before the first run:

```bash
chmod +x TwilightLauncher_*_amd64-Slim.AppImage
./TwilightLauncher_*_amd64-Slim.AppImage
```

If you install the DEB or RPM, launch **TwilightLauncher** from your application menu.

TwilightLauncher downloads its own portable Java runtimes, so a separate JDK is not required to play.

### Windows updates

From v1.8.5, Windows setup (NSIS) installations check GitHub in the background. A signed release can download automatically when Windows reports an unrestricted connection. Choose **Restart to update** or close Twilight normally to install without relaunching. Close Minecraft first. Metered or unknown connections require you to start the download.

A signed Windows release ships `TwilightLauncher_<version>_x64-setup.exe.sig` beside the installer. Before anything is staged, the launcher verifies that Ed25519 signature over the release name, version, file name and SHA-256 digest against the public key compiled into the build. A release without a matching signature is never installed automatically, and the download never replaces a running launcher by itself.

If signing is unavailable, open the [latest release](https://github.com/vivaan6810/TwilightLauncher/releases/latest) and run its matching setup executable. Portable copies still use [TwilightUpdater.exe](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightUpdater.exe): close Twilight, place the downloaded file beside the portable launcher, then run it. MSI installations use Windows Installer.

**Maintainers** can [configure Windows update signing](docs/windows-update-signing.md). This is separate from Authenticode.

## Features

- **Ultra-lightweight footprint:** native **Rust (`twilight-core`) + Tauri v2** desktop architecture (~80–120 MB RAM) with concurrent async SHA-1 asset and library verification.
- **Monotone UI and spring physics:** frameless custom window (`decorations: false`), obsidian/paper monotone chrome that preserves full color on mods, skins, capes and screenshots, plus a **`Ctrl + K` command palette**.
- **Window and launch controls:** configurable on-launch behavior (defaults to **Minimize on Launch**, with *Keep Open*, *Minimize to System Tray* and *Close Launcher*) and an **Auto-Enable Fullscreen** toggle (off by default).
- **Multi-account with skins, capes and a persistent wardrobe:**
  - **Java Premium (Microsoft OAuth):** upload `.png` skins (`Classic` / `Slim`) and switch official Mojang capes.
  - **Offline mode (`authlib-injector`):** a built-in zero-config localhost Yggdrasil skin and cape server in Rust (plus an optional external Yggdrasil URL) so your own skins and capes render in-game offline.
  - **Previously used wardrobe:** deduplicates every skin and cape by SHA-256 for one-click re-equipping.
- **Multi-profile with a live version switcher:** new Minecraft releases and snapshots sync automatically from Mojang's `version_manifest_v2.json`.
- **Built-in directory explorer, config editor and screenshot lightbox:** add `.jar`s, extract `.zip` archives, create folders, rename, delete and edit `.toml` / `.json` / `.properties` / `.txt` files in the monotone config editor. Each profile gets a screenshot gallery with zoom lightbox, one-click copy to clipboard and set-as-banner.
- **Portable Java manager, launch logs and Linux gaming tools:**
  - Auto-downloads isolated portable Eclipse Temurin OpenJDK **8 / 17 / 21 / 25+** runtimes that match Mojang's `javaVersion` metadata per release.
  - If the game crashes or fails to start, the error dialog lets you download the local failure log or open the profile’s logs folder.
  - First-class **Linux gaming toggles:** `DRI_PRIME=1` dGPU, NVIDIA Prime Offload, native Wayland GLFW, Feral `gamemoderun` and `mangohud`.

### World maps

In **Profiles → Worlds**, right-click a Java or Horizon Rust Edition world and choose **Open map**. Keyboard users can focus the world and press **Shift+F10**. Close the game first. Maps read generated Anvil terrain locally and support dimension switching, coordinates and PNG export.

### Importing worlds

Close the world in Minecraft first. In **Saves**, choose **Import world** to keep a backup even before creating a profile. In **Profiles → Worlds**, the same button adds a playable copy to that profile. Duplicate names get a number such as `Island (2)`.

Choose the folder containing `level.dat` or a ZIP containing one world, up to 8 GiB unpacked and 100,000 entries. Imports leave the original in place and do not convert between game versions.

## Supported Mod Loaders

TwilightLauncher supports **`None (Vanilla)`** (default), **Fabric**, **Quilt**, **NeoForge** and **Forge**, including newer Minecraft versions as Mojang publishes them. Each profile pins its own loader version (defaults to `Latest`) and can **auto-update the mod loader** on launch.

Mod, resource pack, shader pack and data pack files can be pending-off using the `.disabled` suffix, and Twilight keeps disabled files in sync when you switch a modpack.

## Modrinth Integration

Browse and install content from Modrinth in two places:

- **Inside a profile:** the catalogue is pre-locked to that profile's Minecraft version and mod loader. Data packs let you pick individual worlds or **All Worlds**, staged automatically even before any world exists.
- **From the home screen (universal):** pick a compatible target profile first, with a two-step profile → world/all-worlds picker for data packs. **Modpacks (`.mrpack`)** create a brand-new standalone profile.

Installed mods, resource packs, shaders and data packs show their Modrinth title, icon, installed version and available updates directly in **Content**, so you can change versions, enable or disable files, delete files and **Update All** for the current category or world. Required dependencies are installed automatically, and updates always ask for confirmation first.

## Horizon Rust Edition

Choose **Sign in with Microsoft** in Twilight's account picker or Accounts settings. The official Horizon helper verifies ownership and supplies the account session for Java and Rust Edition. Sign in through Twilight again if you previously used an individual Rust profile sign-in.

From **Profiles → New Profile → Rust Edition**, open the profile gear to select and prepare a release. **Content** shows installed content and **Add content** opens the catalogue. Native mods require explicit permission. Game output appears under Live Logs.

Twilight verifies the helper archive against GitHub's SHA-256 release digest. Profiles keep separate game directories and prepared releases, while the Horizon helper shares its account and release cache across profiles. See the [Horizon requirements](https://github.com/horizon-rust/horizon/tree/main/launcher).

## Storage Isolation

TwilightLauncher avoids cross-profile config and mod collisions by only sharing files that are **100% identical across all mod loaders**:

```text
TwilightLauncherData/
├── shared/
│   ├── assets/          # Common Mojang sound/lang objects (identical across all loaders)
│   ├── java/            # Portable OpenJDK 8 / 17 / 21 / 25+ runtimes (identical across all loaders)
│   └── vanilla/         # Untouched Mojang client.jar & pure Vanilla libraries
├── loaders/
│   ├── fabric/          # Isolated Fabric loader JARs (never touches shared/vanilla)
│   ├── quilt/           # Isolated Quilt loader JARs
│   ├── neoforge/        # Isolated NeoForge JARs & installer outputs
│   └── forge/           # Isolated Forge JARs & installer outputs
├── instances/
│   └── <profile-name>/  # 100% standalone mods/, config/, resourcepacks/, shaderpacks/, saves/, screenshots/
└── wardrobe/
    ├── skins/           # SHA-256 history of user-provided .png skins
    └── capes/           # SHA-256 history of user-provided .png capes
```

Twilight names instance folders after their profiles. On first launch after upgrading, it moves existing ID-based folders in place. Duplicate names get suffixes such as `Survival (2)`. Renaming a profile in Twilight moves its folder too. Update any external shortcuts or backup scripts that use the old path. Close Minecraft before upgrading or renaming profiles.

### Recover an unlisted profile

Close older launchers and Minecraft before upgrading. Back up the entire Twilight data folder first. Starting with 1.8.3, Twilight moves a readable `state.json` to `state-v2.json` once. Older builds cannot see this index and still share the game folders. Avoid switching back and forth.

If the original folders still exist, open **Profiles → Unlisted profile folders → Reconnect**. Choose the original game version and loader for each trusted folder. Check loader settings before playing. This creates a new profile entry without moving game files. You may need to sign in again and restore custom settings or modpack links separately.

If Twilight reports an unreadable index, close the launcher and keep a copy of the whole data directory. Restore a known-good index from your private backup before restarting. Index files can contain account credentials. Do not share them.

## Repository Structure

```text
.
├── .github/workflows/build.yml   # CI/CD compiling Windows (.exe, NSIS, .msi) & Linux (.AppImage, .deb, .rpm)
├── crates/twilight-core/         # Pure Rust UI-independent launcher engine & unit tests
├── src-tauri/                    # Tauri v2 desktop bridge, capabilities & window controls
└── src/                          # React + TypeScript + Tailwind CSS + Framer Motion monotone UI
```

## Development

### Prerequisites

- **Rust** (stable via `rustup`)
- **JDK 17 or 21** with `java` on PATH to compile the Java session helper. Players still use the launcher-managed runtime.
- **Node.js** 20+ and `npm`
- **Windows:** the **Microsoft C++ Build Tools** with the "Desktop development with C++" workload, plus the **WebView2** runtime (preinstalled on Windows 10/11; otherwise install the Evergreen runtime). Without the build tools the MSVC target fails to compile on the first `npm run tauri dev`.
- **Linux system packages** (Ubuntu/Debian):

```bash
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf rpm
```

### Run in development

```bash
npm install
cargo test -p twilight-core
npm run tauri dev
```

### Build native installers (`.exe`, `.msi`, `.AppImage`, `.deb`, `.rpm`)

```bash
npm run tauri build
```

## Releases and CI

The CI/CD workflow (`.github/workflows/build.yml`) builds Windows and Linux installers in parallel with Rust and npm caching, and runs the Rust test suites and a browser smoke test.

- **Pull requests into `main`** and **manual runs from any branch** build and upload the installers as workflow artifacts only. They never publish.
- **Pushes and merges to `main`** additionally publish the GitHub Release that matches `src-tauri/tauri.conf.json`, so the version bump in `package.json`, `src-tauri/tauri.conf.json` and `src/release-history.json` ships together.
- A manual run can republish assets for an existing tag when **Run workflow** is started on that tag with `repair_release` enabled.

Published assets per release:

- **Windows (`windows-latest`):** portable `TwilightLauncher-portable-x64.exe`, `TwilightUpdater.exe`, NSIS `*-setup.exe` and WiX `*.msi`
- **Linux (`ubuntu-22.04`):** `*-Slim.AppImage`, `*.deb` and `*.rpm`
- **Checksums:** `SHA256SUMS.txt` is attached to every release

Release notes come from `src/release-history.json` and are shown inside the app's changelog.

## Minecraft account sign-in

Twilight starts Minecraft sign-in through Xbox SISU and opens the returned Microsoft page in the default browser with PKCE. Configure the decimal Xbox title ID for the same registration in `TWILIGHT_XBOX_TITLE_ID` at build time or runtime. Register a public client for personal Microsoft accounts, register `http://localhost` as a Mobile and desktop redirect URI, and obtain Minecraft Java API approval for the application's client ID. Set `TWILIGHT_MICROSOFT_CLIENT_ID` when building the desktop launcher, or in its environment when running it. For example, on Linux:

```sh
TWILIGHT_MICROSOFT_CLIENT_ID="your-public-client-id" ./TwilightLauncher_<version>_amd64-Slim.AppImage
```

The launcher opens Microsoft's account chooser in the default browser and receives the result on a temporary loopback port. Sign in with the account that has Java Edition access. Twilight renews the session before launching or syncing wardrobe changes. Accounts added before renewal support need one new sign-in to enable it. The client ID is public, and a client secret is unnecessary for this flow.

## Contributing

Issues and pull requests are welcome. Run `cargo test -p twilight-core`, `npx tsc --noEmit` and `npm run build` before opening a pull request. CI then builds both platforms on your pull request and uploads installers as artifacts; releases are only published from `main`.

## Credits

The seasonal weather effects are ports of animations published by other people — jquery-sakura for spring petals, "CSS Rain Effect" by Aaron Rickard for summer rain and "CSS falling leaves" by uurrnn for autumn leaves. Authors, source links, licence status and exactly what was reused are listed in [CREDITS.md](./CREDITS.md).

## License

Licensed under the [Apache License, Version 2.0](./LICENSE).
