# Engineering and verification

React screens call the desktop bridge. Tauri owns state, permissions and IPC in src-tauri/src. Game, import and storage logic belongs in crates/twilight-core. Keep updater handoff in crates/twilight-updater. Mirror IPC in tests/fixtures/desktop.js and serialized types in src/types. Default new persisted fields so old libraries still load.

Use disposable data. Treat paths, imported metadata and network data as untrusted. Limit reads, refuse links and keep originals intact. Never log tokens or weaken installer checks. Recheck the current session after awaits and cancel timers on unmount.

Run npm ci, npm run lint, npm run build and node .github/release-notes.mjs. With Playwright and CHROME_BIN configured, run each tests/*.mjs with node and each tests/*_smoke.py with Python. Run cargo test --workspace --locked and cargo clippy --workspace --all-targets --locked. See development.md for native prerequisites.

Exercise empty, migrated and corrupt libraries, profile isolation, editor undo and export, offline and Microsoft launch, duplicate Play, stop, crash, retry, interrupted updates and invalid signatures. Verify upgrade and relaunch on packaged Windows and Linux builds. Identify mocked cases and blocked checks explicitly.

Compare entry, preload, full dist and installer bytes separately. Record five cold and warm starts on the same machine. Sample process-tree memory, CPU and GPU for a minute on Home, minimized and during play, excluding Java. Record OS, hardware, WebView, theme and network conditions. Check a 4 GB machine before making low-memory claims.
