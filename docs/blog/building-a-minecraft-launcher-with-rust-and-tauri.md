# Building a Minecraft launcher with Rust and Tauri

*A draft for Dev.to / Hashnode / a personal blog. Replace the placeholders in angle brackets before publishing.*

---

Most Minecraft launchers today are Electron apps. They work, but they ship a whole Chromium runtime and behave like a browser that happens to launch games. I wanted a launcher that starts quickly, uses a normal amount of memory, and stays out of the way — so I built [TwilightLauncher](https://github.com/vivaan6810/TwilightLauncher) with Rust and [Tauri v2](https://tauri.app).

This post covers the architecture, the parts that were harder than expected, and what I would do differently.

## Why Rust + Tauri

Tauri uses the operating system's own webview instead of bundling one. On Windows that is WebView2, on Linux it is WebKitGTK 4.1. The result is a launcher that sits in the 80–120 MB RAM range while idle and starts in about a second, and a download that stays under 30 MB for the AppImage.

The more important win is that the launcher's real work — resolving versions, verifying assets, downloading libraries, running Java — happens in Rust rather than in JavaScript. That code lives in a separate crate, `twilight-core`, with no UI dependency at all, so it can be unit tested with plain `cargo test` and reused by a future CLI.

## Splitting the app into three layers

```
crates/twilight-core/   pure Rust engine, no Tauri types
src-tauri/              Tauri commands, window control, OS integration
src/                    React + TypeScript UI
```

`twilight-core` owns the launcher model: profiles, Mojang's `version_manifest_v2.json`, asset and library resolution, SHA-1 verification, Forge/NeoForge/Fabric/Quilt installation, Modrinth, world backups and the portable Java runtimes.

`src-tauri` is a thin bridge. Most commands are async functions that take identifiers rather than addresses and return serializable data — the launcher resolves the actual download URLs from Mojang and Modrinth metadata itself, so the UI cannot ask the backend to fetch an arbitrary address.

There are deliberate exceptions. `launcher_platform` is a synchronous command that only returns the OS name, and two commands do accept URLs because their whole purpose is opening a user-supplied destination: `open_horizon_sign_in_page` opens an external sign-in page, and `create_offline_account_cmd` stores an optional `external_yggdrasil_url` for the custom auth server. Both are validation points rather than free-form fetches, but they do mean the bridge contract is "IDs by default, URLs only where the feature is genuinely a URL", not an absolute rule.

## Things that were harder than expected

**Concurrent downloads with verification.** Assets and libraries are downloaded, then hashed against Mojang's metadata before anything is written into place. Doing this with bounded concurrency and a total byte budget took more care than the download itself.

**Storage isolation.** Launchers that share one `.minecraft` directory produce the classic "works on Fabric, breaks on NeoForge" bug. Twilight only shares files that are byte-identical across every loader — assets, the vanilla client and the portable JDKs — and gives every profile its own isolated `mods/`, `config/`, `saves/` and `screenshots/`.

**Knowing when a cached answer is still true.** The Content tab shows Modrinth titles, icons and available updates for installed files, and caches that per profile. The catch: a file can be replaced while keeping its name, size and even its modification time. Comparing metadata was not enough, so the backend now returns a fingerprint (SHA-256 over the sorted file name and hash pairs) with every check, and the UI only reuses a cached answer when a fresh fingerprint still matches. Rows are also discarded if the folder changed while the network lookup ran.

**Making failure visible.** Every background lookup used to end in `.catch(() => {})`, which is how you get a UI that silently shows nothing for months. Now a failed lookup shows a message in the Content view while the local file list keeps working, because being offline should never block managing files.

## The updater

Twilight downloads its own updates: it streams the release asset, re-checks the size and SHA-256, then hands off to an installer or replaces the AppImage. Progress is streamed to the UI with size, speed, ETA, stall detection, verification and install stages, and the transfer can be cancelled or moved to the background.

The lesson: an updater is the one feature that can brick your install. Verify twice, keep a backup of the previous version, and make every failure recoverable.

## Building locally

```bash
npm install
cargo test -p twilight-core
npm run tauri dev
```

## What's next

Better modpack update handling, per-profile launch arguments and a Linux packaging story that does not depend on a 30 MB AppImage limit.

The source is at [github.com/vivaan6810/TwilightLauncher](https://github.com/vivaan6810/TwilightLauncher) under Apache-2.0. Stars, issues and pull requests are all welcome — and if you try it on a distro I have not tested, I would like to hear about it.

---

*Tags: rust, tauri, minecraft, opensource, showdev*
