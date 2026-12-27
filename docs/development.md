# Contributing to TwilightLauncher

[Back to the README](../README.md) · [Player guide](./player-guide.md) · [Windows signing](./windows-update-signing.md)

Run the commands below from the repository root.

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

## Contributing

Issues and pull requests are welcome. Run `cargo test -p twilight-core`, `npx tsc --noEmit` and `npm run build` before opening a pull request. CI then builds both platforms on your pull request and uploads installers as artifacts. Normal releases are published from `main`.

## Repository Structure

```text
.
├── .github/workflows/build.yml   # CI/CD compiling Windows (.exe, NSIS, .msi) & Linux (.AppImage, .deb, .rpm)
├── crates/twilight-core/         # Pure Rust UI-independent launcher engine & unit tests
├── src-tauri/                    # Tauri v2 desktop bridge, capabilities & window controls
└── src/                          # React + TypeScript + Tailwind CSS + Framer Motion monotone UI
```

## Storage Isolation

Game assets and Java runtimes are shared. Each profile has a separate instance folder.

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

## Releases and CI

The CI/CD workflow (`.github/workflows/build.yml`) builds Windows and Linux installers in parallel with Rust and npm caching, and runs the Rust test suites and a browser smoke test.

- **Pull requests into `main`** and **manual runs from any branch** build and upload the installers as workflow artifacts only. They never publish.
- **Pushes and merges to `main`** additionally publish the GitHub Release that matches `src-tauri/tauri.conf.json`, so the version bump in `package.json`, `src-tauri/tauri.conf.json` and `src/release-history.json` ships together.
- A manual run can republish assets for an existing tag when **Run workflow** is started on that tag with `repair_release` enabled.

Published assets per release:

- **Windows (`windows-latest`):** portable `TwilightLauncher-portable-x64.exe`, `TwilightUpdater.exe`, NSIS `TwilightLauncher-x64-setup.exe` and WiX `TwilightLauncher-x64.msi`
- **Linux (`ubuntu-22.04`):** `TwilightLauncher-x86_64-Slim.AppImage`, `TwilightLauncher-amd64.deb` and `TwilightLauncher-x86_64.rpm`
- **Checksums:** `SHA256SUMS.txt` is attached to every release

Release notes come from `src/release-history.json` and are shown inside the app's changelog. The newest version must be the first key in that file, and patch numbers stay single digit: after `1.8.9` the next release is `1.9.0`, never `1.8.10`. `release-notes.mjs` refuses to publish otherwise.

## Minecraft account sign-in

Twilight starts Minecraft sign-in through Xbox SISU and opens the returned Microsoft page in the default browser with PKCE. Configure the decimal Xbox title ID for the same registration in `TWILIGHT_XBOX_TITLE_ID` at build time or runtime. Register a public client for personal Microsoft accounts, register `http://localhost` as a Mobile and desktop redirect URI, and obtain Minecraft Java API approval for the application's client ID. Set `TWILIGHT_MICROSOFT_CLIENT_ID` when building the desktop launcher, or in its environment when running it. For example, on Linux:

```sh
TWILIGHT_MICROSOFT_CLIENT_ID="your-public-client-id" ./TwilightLauncher-x86_64-Slim.AppImage
```

The launcher opens Microsoft's account chooser in the default browser and receives the result on a temporary loopback port. Sign in with the account that has Java Edition access. Twilight renews the session before launching or syncing wardrobe changes. Accounts added before renewal support need one new sign-in to enable it. The client ID is public, and a client secret is unnecessary for this flow.

## Windows update verification

A signed Windows release ships `TwilightLauncher-x64-setup.exe.sig` beside the installer. Before anything is staged, the launcher verifies that Ed25519 signature over the release name, version, file name and SHA-256 digest against the public key compiled into the build. A release without a matching signature is never installed automatically, and the download never replaces a running launcher by itself.
