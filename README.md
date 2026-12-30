# TwilightLauncher

A lightweight Minecraft: Java Edition launcher for Windows and Linux — vanilla, custom modded setups, and Modrinth modpacks, each in its own isolated profile.

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Build](https://img.shields.io/github/actions/workflow/status/vivaan6810/TwilightLauncher/build.yml)](https://github.com/vivaan6810/TwilightLauncher/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/vivaan6810/TwilightLauncher)](https://github.com/vivaan6810/TwilightLauncher/releases/latest)

> TwilightLauncher is published by TwilightLaunchr. It is not an official Minecraft product and is not approved by or associated with Mojang or Microsoft. Minecraft is a trademark of Mojang AB. See the [Minecraft Usage Guidelines](https://www.minecraft.net/usage-guidelines).

## Download

**[Download TwilightLauncher](https://github.com/vivaan6810/TwilightLauncher/releases/latest)** · [What's new](./CHANGELOG.md)

| Your system | File to download |
| --- | --- |
| Windows setup | [TwilightLauncher-x64-setup.exe](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-x64-setup.exe) |
| Windows MSI | [TwilightLauncher-x64.msi](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-x64.msi) |
| Windows portable | [TwilightLauncher-portable-x64.exe](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-portable-x64.exe) |
| Ubuntu or Debian | [TwilightLauncher-amd64.deb](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-amd64.deb) |
| Fedora | [TwilightLauncher-x86_64.rpm](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-x86_64.rpm) |
| [Other Linux distributions](./docs/player-guide.md#linux-appimage) | [TwilightLauncher-x86_64-Slim.AppImage](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightLauncher-x86_64-Slim.AppImage) |

## About

TwilightLauncher is a native desktop app built with Rust and Tauri. It keeps every setup — vanilla, hand-built modded, or a full Modrinth modpack — in its own profile with its own game folder by default (profiles can optionally share saves instead), while sharing downloaded assets and Java runtimes between profiles. It is built to stay out of your way: fast startup, verified downloads, and signed updates.

## Features

- **Profiles for everything** — vanilla, Fabric, Quilt, Forge, and NeoForge setups, each isolated by default, with optional shared saves across profiles; import existing instances from other launchers, too.
- **Modrinth built in** — browse and install modpacks, mods, resource packs, shaders, and data packs without leaving the launcher.
- **Accounts** — sign in with a Microsoft account, or use offline accounts; optionally link an offline account to the cloud backend for extras.
- **Wardrobe** — create and edit skins and capes with live 3D previews; save one skin and one cape to cloud slots and restore them on any device.
- **World management** — world snapshots and backups, plus rendered Java terrain maps for your saves.
- **Managed Java** — portable OpenJDK runtimes (8 / 17 / 21 / 25+) downloaded on demand, shared across profiles.
- **Linux gaming tweaks** — optional GameMode, MangoHud, NVIDIA Prime offload, and native Wayland GLFW toggles.
- **In-app announcements** — one-time notices about updates, maintenance, and events.
- **Verified updates** — downloads are checksum-checked, and Windows releases are signature-verified before install.

## Start playing

Sign in with a Microsoft account or add an offline account. Then choose how you want to play.

- **Custom** — Open **Profiles → New Profile**, choose a Minecraft version, select a loader, then choose **Create**.
- **Modpacks** — Open **Profiles → Modrinth**, pick a pack and choose the release you want.
- **Skins and capes** — Open **Wardrobe** to create or edit a skin or cape.
- **World maps** — Open a profile's **Worlds** tab, right-click a world, and choose **Open map**. TwilightLauncher renders Java terrain with [conic-worldmap](https://github.com/conic-apps/conic-worldmap) by Broken-Deer. See the [MIT license and attribution](./CREDITS.md#world-map).

See the [player guide](./docs/player-guide.md) for your first launch, troubleshooting, and [recovering a missing profile](./docs/player-guide.md#recover-an-unlisted-profile).

## Development

### Prerequisites

- **Rust** (stable, via `rustup`)
- **Node.js 20+** with `npm`
- **JDK 17 or 21** on `PATH` (compiles the Java session helper)
- **Windows:** Microsoft C++ Build Tools ("Desktop development with C++") and the WebView2 runtime
- **Linux (Ubuntu/Debian):**

```bash
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf rpm
```

### Run and build

```bash
npm install
npm run tauri dev     # full desktop app in development mode
npm run dev:cloud     # browser-only UI preview with simulated cloud accounts (port 1421)
npm run tauri build   # native installers (.exe/.msi/.AppImage/.deb/.rpm)
```

### Tests and checks

```bash
cargo test -p twilight-core   # Rust engine tests
npm run build                 # type-check + frontend build
npm run lint                  # frontend lint
node tests/preview_state.mjs  # frontend contract tests
```

CI runs the full suite (Rust tests, bridge contracts, lint, native builds on Windows + Linux, and Playwright smoke tests) on pull requests to `main` and on pushes to `main` (docs-only changes — `*.md` and `docs/**` — are skipped).

## Architecture

| Part | What it is |
| --- | --- |
| `crates/twilight-core` | Pure-Rust, UI-independent launcher engine: profiles, downloads, launching, wardrobe, cloud, announcements. |
| `src-tauri` | Tauri v2 desktop bridge: commands, capabilities, window and tray controls. |
| `src` | React + TypeScript + Tailwind CSS frontend (Framer Motion motion work). |

Deeper dives: [engineering notes](./docs/ENGINEERING.md) · [design system](./docs/DESIGN.md) · [cloud account preview](./docs/ACCOUNT_PREVIEW.md) · [development guide](./docs/development.md)

## Contributing

Issues and pull requests are welcome — see the [development guide](./docs/development.md) for setup, the checks to run before opening a PR, and how releases are published from `main`. Please run `cargo test -p twilight-core`, `npx tsc --noEmit`, and `npm run build` before submitting.

## Credits

Dependencies, artwork, and third-party attributions are listed in [CREDITS](./CREDITS.md).

## License

TwilightLauncher is licensed under the [Apache License 2.0](./LICENSE).
