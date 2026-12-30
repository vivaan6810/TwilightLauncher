# Changelog

User-facing release notes are generated from `src/release-history.json`. This file adds the engineering detail for each release.

## 2.1.0

- Require a verified, unexpired ticket before launching into a Twilight Cloud server. Ticket preparation failures now block the launch, and ticket freshness is checked immediately before Minecraft starts; ordinary direct-server launches are unchanged.

## 2.0.5

- Fix cloud linking discarding a website approval when the secure window or dialog closed before the exchange: window-close and explicit cancel are now distinct signals (`window_closed` vs `cancelled` in `cloud.rs`), dialog Esc detaches instead of aborting, and linked state re-checks on window focus and syncs across picker/Settings/wardrobe surfaces. Previously no credentials were saved in that flow, so secured accounts kept showing as unsecured.
- Review hardening: storage-lock heartbeat and deadline, PNG `IHDR` requirement, editor pre-decode pixel cap and palette import cap, client-side upload pre-cap, banner CSS-interpolation guard, signed-updater cleanup confined to `installer-*` directories, and core fixes (shared-saves export path, corrupt move-journal startup block, case-only folder rename, broken-symlink listing skip, Modrinth project-ID validation, timeout classification, unique download staging, Windows same-path compare, secrets startup timeout parity, dead loader branch removal).

## 2.0.4

- Link offline accounts in a dedicated in-launcher secure window (`WebviewWindowBuilder` in `link_account`) instead of the system browser: navigation confined to the validated approval origin, `twilight://auth-complete` intercepted in-process, and closing the window cancels the attempt via its Destroyed event plus a post-approval recheck. Settings → Accounts drops the cloud endpoint form and gains a Secure button for the active offline account.
- Fix terminal flashes at startup on Windows: `register_scheme` ran `reg.exe` bare, allocating a console window per spawn; it now uses `platform::background_command` (`CREATE_NO_WINDOW`), as does the Linux `xdg-mime` call.

## 2.0.3

- Add announcements: `twilight-core::announcements` types with HTTPS-only link sanitisation, expiry and seen-key filtering; Tauri commands `latest_announcement`/`mark_announcement_seen`; frontend polling center (`announcementCenter.ts`) with dialog/banner presentation that never demotes an opened dialog while a game is running.
- Fix imported profiles failing to launch with "Profile is in use": reserve profile and shared-game locks before snapshotting, repair shared markers, and read the canonical isolated flag under a blocking lock.
- Fix a stale shared marker on an isolated profile blocking its launch behind a running shared game: launch reservations now follow the flag only, with regression tests.
- Skills-guided review cleanups: remove dead cloud IPC commands and the cosmetic cache, replace reachable `unwrap()`s in folder/content paths with errors, drop unreferenced core wrappers, consolidate SettingsView rows, and compact `release-history.json` to one entry per line.

## 2.0.1

- Import OneClient and Modrinth instances with recorded playtime and last played dates.
- Move statistics into profiles and mod diagnostics into Repair. Filter vanilla content by compatibility.
- Show dependencies and version chips in project details. Improve Ctrl+K ranking and tab icons.
- Update skin layer visibility, live previews, seasonal ground depth and sweeper tools.
- Start fullscreen and support direct launch shortcuts on Windows.
- Defer startup work, bound log bursts, pause hidden rendering and compress profile icons losslessly.
- Retry transient release lookups once and surface failed update details. Keep signature and checksum verification.
- Document publisher, design and development standards.

## 2.0.0

- Open project details from Modrinth search, filter releases and install a specific version.
- Resolve required mod dependencies before committing verified downloads together.
- Share stable download names between releases while retaining architecture and package identifiers.
- Includes profile transfers, wardrobe deduplication, editor recovery and updater handoff checks from the V2 foundations work.

## 1.9.9

- **Every Debian, RPM and MSI update leaked its installer.** `install_update` staged the package in `updates/<version>/installer-*` and called `keep()` after a successful handoff, and nothing in the tree ever removes those directories: a Debian user accumulated a full ~11 MB installer per update. The MSI copy now drops when the awaited `msiexec` exits. The Debian/RPM copy is recorded in `updates/cleanup` and swept at startup once the file is an hour old, because `xdg-open` returns while the package manager is still showing its confirmation dialog and deleting the package then breaks the install.
- **The kept-installer record was written after setup started.** A run interrupted between the spawn and the record left an installer nothing knew about. It is recorded before the spawn now, and a failed record aborts the launch instead of leaking.
- **The cleanup sweep could not reclaim directories.** `sweep_kept` only unlinked files, and `path.exists()` is false for a broken symlink, so such a record entry was dropped while the link stayed. It now branches on `symlink_metadata` (a recorded symlink is unlinked, never followed), removes directories, and takes the empty `installer-*` wrapper with the package. Records written by earlier releases as `signed-cleanup` are still drained.
- **The missing-asset error named the wrong artifact.** When a release asset had no digest, every install type was told "The release lacks a verified portable launcher", which no NSIS, MSI, deb or RPM install has. It names the version and the real package now.
- **Three `unwrap()`s on fallible paths** in `twilight-updater`: two `path.parent().unwrap()` calls that panicked on a parentless path, and a progress serialisation that could not fail the update anyway.
- **Update prompt effect hazards.** The startup effect read `query.get("hold")` through a `URLSearchParams` rebuilt every render while declaring only `preview`; the hold flag is read once and named. The mount cleanup bumped `revision.current` directly, which the hooks linter cannot reason about; the bump moved into a stable callback. An unrecognised stage from Rust rendered an empty status line and now falls back to "Updating".
- Regression tests pin the real v1.9.8 asset list to exactly one package per install type (a renamed or added bundle would make selection ambiguous and break Linux updates), and cover the cleanup record: files, directories, symlinks, the one-hour grace period, and the legacy record name.
- Bump to 1.9.9.

## 1.9.8

- Share wardrobe selection and upload handling, preserve reconnect prompts after failed uploads, and avoid duplicate PNG encoding.
- Consolidate verified downloads, loader sorting and Java discovery. Add regression tests for preview storage, folder moves and wardrobe retries.

## 1.9.7

- **Versions 1.13 - 1.18.2 launched without native libraries.** `LibraryEntry` had no `natives` field and `LibraryDownloads` had only `artifact`, so Mojang's `"natives": {"linux": "natives-linux"}` plus `downloads.classifiers` was dropped by serde — `verify` reported a complete install and the game died on the first LWJGL call with `UnsatisfiedLinkError: liblwjgl.so`. The classifier jars are now downloaded (`${arch}` substituted), put on the classpath for LWJGL 3, and extracted for LWJGL 2 with `-Djava.library.path`. They are published into `shared/natives/<version>` through a staging folder and a `.complete` marker, and an existing file is never replaced, because a second profile on the same version can have those libraries mapped in a running game.
- **Unsaved editor pixels were lost on close.** The skin editor had no close guard: `TitleBar.handleClose` calls `getCurrentWindow().close()` and nothing else knew the editor was dirty. It now registers `beforeunload` and `onCloseRequested` (guarded by `isTauriDesktop`) and asks before dropping a dirty sheet.
- **The Wardrobe demanded a re-sign-in every 24 h.** `refresh_wardrobe` returned `sign_in_required` as soon as `access_expires_at` had passed, while `account_session` refreshes silently within 120 s of expiry. It now renews through `account_session` and continues; only a genuinely missing token asks the user to sign in.
- **Wardrobe imports validated only the 8-byte PNG magic.** Any size was accepted, stored and equipped, then rejected by the skin server or served broken by the offline texture proxy. `auth::ensure_png_dimensions` parses the IHDR and accepts 64×64 / 64×32 / 128×128 / 256×256 skins and 22×17 / 64×32 / 128×64 / 256×128 / 512×256 capes (22×17 because Mojang's CDN still serves legacy capes); it is called from the upload command, not from `import_png_to_wardrobe`, which also imports CDN textures. Files are capped at 1 MiB.
- **`-Xmx` could be zero.** A profile below 512 MB (a modpack default, or an edited state file) emitted `-Xmx0M` and the JVM refused to start. Both bounds are clamped together now.
- **Minus did not zoom out below 1×.** The shortcut stopped at 1 while the button stopped at 0.1; both share one floor and one rounding rule.
- **Images were decoded before any size check.** `readProfileImage` and the palette importer now refuse files over 24 MiB *and* read the PNG/JPEG/WebP header dimensions first, so a 20 000 × 20 000 PNG (1.6 GB of RGBA) is rejected before `decode()` allocates it.
- **Play history read every session file ever written.** An earlier change capped that at the newest 1 200 files, which silently turned "All time" into "newest 1 200 launches" and let the figure go down; that cap is reverted. The scan is a directory listing plus small JSON reads.
- **Dead code removed:** `resample()` and `repairSkin()` (the latter filled every transparent pixel with the part's colour), `paths::cache_dir()`, the live-toast patch path (`updateToast`, the `live` registry, `ToastStack::patch`, the closure `push()` returned, `ToastPatch`, and the `twilight-toasts-gone` event that only cleared it), the duplicate `ToastPatch`, the two unused icon imports, and the second `hexToRgb`/`rgbToHex` pair — the strict copy returned black for `#fff`.
- **Selection notice** only claims a selection when the mask it built holds pixels, so a two-point freehand no longer announces one.
- **CI and lint gates.** `cargo test -p twilight-launcher --lib` replaces four path filters, so the 18 Microsoft account tests, the 2 secret tests and the `errors` test run for the first time; `eslint` with `react-hooks` + `@typescript-eslint` (bug-level rules) runs before the build at 0 errors / 29 warnings.
- Bump to 1.9.7.

## 1.9.6

- **Elytra alignment.** Move each wing and its guides together relative to the shoulder, mirror the centre offset, and open the tips outward. The preview accounts for the width of the spread wings.

- **Notifications were never where they said they were.** `App.tsx` built the toast host as `React.createElement("twilight-toasts", { className: "launcher-toasts" })`. `twilight-toasts` is a custom element, and React writes `className` on one of those as a literal `className` attribute — verified with this repo's own React 18.3.1, `renderToStaticMarkup` gives `<twilight-toasts className="launcher-toasts">`, while `class` comes out as `class="…"`. No `.launcher-toasts` selector can match an attribute named `className`, so the stack kept its default static layout and, being the last child of the root, sat full width along the bottom of the window. The CSS in `src/index.css` was correct all along and did ship; it simply never applied. The class is now set on the node itself from the ref callback (`node?.classList.add("launcher-toasts")`), which no React version can rename, and `toastStack` is typed `ToastStack | null` so the callback can assign it.
- Bump to 1.9.6.

## 1.9.5

- **The elytra wings drew a squashed face instead of wings.** A cape sheet is 2:1 (64×32 / 128×64 / …), and `paintImage` stretched *any* oversized or differently shaped file into it — so a 64×64 player skin opened in the cape editor became a 64×32 sheet with the head squeezed into a wide face, exactly the pixels the wing boxes then showed. `paintImage` now checks the aspect ratio and refuses a file of the wrong shape with the reason in the status line ("That file is 64×64 — a player skin. A cape sheet is 64×32 (2:1).") instead of silently stretching it; a correctly shaped HD sheet is still scaled down as before.
- **HD cape and elytra artwork was sampled from the wrong place.** `applyBoxUv` was called with a hard-coded 64×32 sheet while `backPiece` used the real `textureSize`, so a 128×64 / 256×128 / 512×256 cape drew the wings from the top-left quarter of its sheet. `scaleRects` scales the box rects by `sheet.w / 64` so every face follows the sheet it is cut from.
- The checkerboard guide on a cape or wing is now translucent (0.55), so the shape of an empty sheet is still visible without the grid drowning the artwork in front of it.
- **An elytra with no wing artwork of its own now wears the cape**, the way the game shows a cape's design on the wings. `capeOnWings()` draws the loaded sheet into a display copy, checks the two wing faces (24,2) and (36,2) for any opaque pixel, and when both are empty stamps the cape's own 10×16 artwork from (1,1) onto them. It is a display copy only — the geometry keeps the wing UVs, so painting still writes wing pixels and the first one painted turns the fallback off. This is why the wings looked like empty checkered plates on a finished cape: the wing region of a normal cape sheet is blank.
- **The elytra was drawn half a unit below the cape.** The cape box is centred on the origin, so its top edge — the shoulder line — is at `+8/16`; the wings hung their full `20/16` from `y = 0`, and `stage.position.y = -0.1` pushed them lower still, so switching Cape → Elytra dropped the model and the wing artwork sat under where it belongs. Both now hang from the same shoulder line: `pivot.position.y = 8/16` and the stage offset is gone, so the wing's top edge meets the cape's top edge and the extra length goes downward, as in the game.
- **Mirror copied a chest pixel onto the arm.** `mirrorPoints` reflected across the middle of the whole 64×64 sheet (`w-1-x`, `h-1-y`), and the sheet is not symmetric: the chest's front face is `(32,20) 8×12`, so a stroke at its left edge landed in the right arm's rectangle `(40,16)…`. The two mirrors now work **inside the face under the pen**, using the vanilla box unwrap per part (`faceRects`/`faceAt` in `skinParts.ts`): left ↔ right through that face's vertical middle, and top ↔ bottom through its horizontal middle, each with the same "copies into Body / Outer layer / Both" test as before. Capes are untouched — they have no parts to mirror — and the panel hints say exactly that.
- Review follow-up on the new mirror:
  - **Slim arms** are three pixels wide, so `faceRects`/`faceAt` take the variant: a slim arm's faces sit two pixels left of a classic arm's, and mirroring `(44,20)` now gives `(46,20)` on the same face instead of `(47,20)` on the next one.
  - **Free draw keeps its mirrored marks.** `faceAt` follows the layer that actually contains the point (`partHere ? layer : other`) instead of insisting on the selected one, so a stroke on the outer head mirrors inside the outer head instead of producing an x of `-9` and vanishing.
  - **The whole brush footprint is reflected**, not its top-left pixel: `mirrorPoints` now takes the block size and reflects it (`face.x + face.w - size - (x - face.x)`), and paint, shade, noise and stamp pass their own size, so a two-pixel brush stays inside the face.
  - **Legacy 64×32 skins import again.** `paintImage` accepts 2:1 for a skin (the legacy layout, which the caller converts) as well as 1:1, and only a cape is required to be 2:1.
  - **A refused file no longer touches history.** `paintImage` returns a boolean; the open path, Upload, Restore draft, Import by username and the Steve template all bail out before `pushSnapshot`, and Import reports the refusal instead of claiming the texture loaded.
  - **The eyedropper reads what the wings show.** With the cape-on-empty-wings display active, a pick on a wing samples the cape pixel stamped there (`wingCapePixel`) instead of returning early on a transparent one.
  - The cape-on-wings eyedropper fallback is gated on `view === "model" && capeMode === "elytra"`: in the texture view those wing pixels really are blank, so picking one no longer selects artwork that is not drawn there.
- Bump to 1.9.5.

## 1.9.4

- Reported from screenshots, bug by bug:
  - **The cape view was colour-blind.** `CapeViewer3D` set the sheet's filters but never `texture.colorSpace = SRGBColorSpace`, so an sRGB PNG was read as linear and written back out as sRGB — a saturated red cape came out pale pink. The lights were also `AmbientLight 2.1` + key 1.5 + rim 0.75, which pushed past 1.0 and greyed the shadows; they are now 1.55 / 0.55 / 0.25 so the sheet's own colours are what you see.
  - **An empty cape was invisible.** `alphaTest: 0.02` throws away every pixel of a transparent sheet, so a new cape was a blank window. `backPiece()` now puts a 2-texel checkerboard on a copy of the same geometry a hair behind the artwork, plus an `EdgesGeometry` outline, so the shape and the whole 10 × 16 area are always visible and transparent pixels read as an image editor's grid.
  - **Elytra looked like scrap.** The wings were `DoubleSide`, so the two wings and their back faces overlapped through each other; a wing is a solid box and now draws front side only (the cape stays double-sided, its lining is the far face). The box was also centred on the shoulder rather than hanging from it, so the rotation opened it upward — it is now offset `(-10/32, -10/16)` inside its pivot, which is the game's own joint.
  - **Elytra had nothing on it.** The wings are a different part of the sheet, so a painted cape left them blank. The bottom bar gains **Copy cape here** (`copyCapeOntoWings`), which stamps the cape's outside face onto both wing faces (24,2 and 36,2), centred in the wing's 20-pixel height, scaled for HD sheets.
  - **The Parts switches did nothing.** `show` is now passed to `SkinViewer3D` as `showBase` / `showOuter` and applied to skinview3d's own `inner` / `outer` meshes, in both the big view and the small preview; Free draw explains itself ("Locked: only Body pixels take paint" / "Free draw: paint lands on both layers").
  - **The Parts diagram** was a 104 px stack where the body was 40 px against a 36 px head. It is now built on one unit (5 px per skin pixel): head 40 × 40, body 40 × 60, arms 20 × 60, legs 20 × 60. "All parts shown" is gone and Reset appears only when a part is hidden.
  - **Mirror was remade**: two `AxisSwitch` rows ("Left and right" / "Folds along the spine", "Top and bottom" / "Folds at the waist") on the accent colour, over a Body / Sleeves / Both scope that greys out when neither axis is on, with a line saying what the mirror is doing.
  - **The name lookup was silent**: every outcome went to the workspace footer, far from the button. `importByUsername` now reports through `lookup` state rendered inside the Import panel (busy spinner text, success, or the failure reason), and Get is disabled while it runs or when the field is empty.
  - A cape's bottom bar no longer claims "Layer: Body (locked)"; capes have one sheet and no layers.
- Greptile, round one on #95:
  - P1: `side: 1` is three.js's **BackSide**, not FrontSide, so elytra mode drew and picked the inward faces of each wing. It imports and uses `FrontSide`.
  - P1: `backPiece()` copied only the wing's geometry, not the offset and the mirrored scale, so both checkerboards and outlines stayed on the shoulder while the artwork hung below it — and because `unpick()` walks the whole stage, those misplaced guides took paint hits. Each wing now builds `pivot → piece(artwork + guides, mirrored)`, and `unpick()` skips any hit that is not a `Mesh` or is named `backing`.
  - P2: the mirror hints promised body folds ("spine", "waist") while `mirrorPoints()` reflects across the middle of the whole sheet; they now say "across the sheet's vertical middle" / "across its horizontal middle".
  - P2: the middle scope was labelled "Sleeves" but `symmetryAllows` checks the outer-layer bit, which covers the hat, jacket and trousers too — it is labelled "Outer layer".
  - P2: "Every stroke is drawn twice" was wrong with both axes on; the line now distinguishes one axis (two landings) from two (four).
  - P2: the disabled scope relied on `pointer-events-none`, so Tab still reached the buttons and Enter still changed the scope; they are `disabled={!mirrorOn}` now.
- "The outer layer takes no paint": strokes were landing in `overRef`, but that canvas is only composited when `show.overlay` is on — with "Show outer" (or the Layers panel's eye) off, the pen looked dead in the texture view while the model kept drawing the layer through `flatten()`. The paint layer is now always visible: `chooseLayer` reveals the layer it selects, and `toggleLayerVisible` hands the pen to the other layer when the one being painted is hidden, so "paint goes nowhere visible" cannot happen.
- The tool rail was a list of tools with one shared "Brush" panel: size, opacity and fill tolerance, whatever was selected. The panel is now the selected tool's own — `TOOLS` name as its title, and only the controls that tool uses: Size (pencil, eraser, stamp, shade, noise, mirror, select, move), Thickness (line, box, circle, fade), Opacity (the tools that lay down paint), Tolerance (fill), **Fill the shape** (box, circle), **Strength** (shade, 5–50 % instead of the hard-coded 0.86/1.14 factors), **Second colour** (noise, instead of a fixed 50/50), **Fade to** (fade depth instead of a fixed full ramp), and a one-line `TOOL_HINTS` sentence per tool. The colourse block only appears for the tools that take a colour.
- **The tool rail looked option-less**: the settings panel only ever followed the tool if it was already open. `chooseTool` now serves both the rail buttons and their keyboard shortcuts, and it opens *Tool settings & files* (the panel the brush settings live in) every time a tool is picked — so Size/Thickness/Opacity/Strength/etc. appear right where the brush's used to.
- **Hover tips on the editor's rails**: the tool column and the panel tabs relied on the browser's `title` tooltip, which takes a second and cannot show the shortcut or the description. A small `role="tooltip"` card (`showTip`/`hideTip`, one state, fixed position so the scrolling rail cannot clip it) now names the tool with its keyboard key and its `TOOL_HINTS` line the moment the pointer — or keyboard focus — arrives; the panel tabs get their name to the left, and `aria-label`/`aria-describedby` carry the same text for screen readers.
- Review follow-up on the per-tool panel: **Fade** now lists **Opacity** (it always multiplied by it), **Thickness** applies to Box (inset rings, capped at half the shape) and Circle (normalised ring width) instead of being decorative, it is no longer offered for Fade whose extent comes from the drag, and the picker hint says what Shift really does — sets the second colour — since `pickAt` reads the flattened image, not a hidden layer.
- The Circle tool's border measured its width with one ratio for both axes, so a 32 × 8 ellipse with Thickness 1 lost the middle of its flat top and bottom edges. The hollow test now compares against a second ellipse shrunk by `brush` pixels **on each radius separately** (`innerRx = rx - brush`, `innerRy = ry - brush`), which keeps wide and tall outlines continuous.- Bump to 1.9.4.

## 1.9.3

- Round 27, cape workspace: the cape is now previewed on its own. `CapeViewer3D` builds the cape as its real 10×16×1 box and the elytra as the 10×20×2 wing from `texOffs (22,0)`, unwrapped with the game's own box layout (`boxRects`), so a raycast hit reports the texture pixel under the pointer and the drawing surface and the preview cannot disagree about where a pixel lives.
- Cape and elytra are one sheet, so they are one editor screen: `capeMode` decides which half the workspace paints, and the switch sits in the workspace bottom bar beside the zoom, plus a Folded / Gliding button for the wings (rest 15°/−15°, gliding 20°/−90°, mirrored on the far wing exactly as the vanilla model does it).
- A cape save is always a new cape. `canReplace` is false for capes, the editor says "Save as a new cape", and `handleEditorSave` forces `shouldReplace = false` so the opened cape is never renamed or removed. Names come from `nextCapeName`, which keeps a typed name that is free and otherwise appends the next free number ("Cape 1", "Cape 2").
- Custom capes are no longer an offline-only feature: the `isMicrosoft` guards are gone from the cape upload input, the Create cape / Add buttons, the saved-cape grid, the None card's selected state, `handleEquipCape` and `activeCapeUrl`. Official capes still show for Microsoft accounts and a custom cape is preferred when it is the one equipped.
- A custom cape now reaches the game on a Microsoft account. `launch.rs` keeps the offline branch as it was and gains one for online accounts with `custom_cape_sha256`: the account's own signed profile is read first (`fetch_remote_textures`), and only if the skin came back is the local Yggdrasil endpoint injected — so a failed fetch launches the game exactly as before instead of turning the player into Steve. The endpoint serves the wardrobe cape as `CAPE` and proxies the account's real skin, and the launcher's real official cape when no custom one is set, through `/textures/remote/{skin,cape}` so every texture still comes from `127.0.0.1`.
- `yggdrasil_local.rs` now reads a whole request (`read_http_request`, headers then `Content-Length` bytes) and forwards everything it does not serve — `/sessionserver/*`, `/authserver/*`, the rest to `api.minecraftservices.com` — with the method, content type and body intact. Injecting a cape redirects the client's own account calls too, and a 404 there would have stopped a Microsoft account joining any online server. A profile lookup for another player's UUID is forwarded as well, so a world does not fill up with copies of the local cape.
- Greptile P1: a move on the model reports `button === -1` for the whole drag, so round 26's `event.button !== 0` guard let the first dot of a brush stroke through and nothing else. Only `down` is judged by `event.button`; a move is judged by `event.buttons & 1`, so pencil, eraser and shade drag again.
- Greptile P1: the forwarding branch sent `/sessionserver/session/minecraft/join` to `sessionserver.mojang.com/sessionserver/session/...`. Mojang does not repeat its routing prefix, so the prefix is stripped before forwarding; a Microsoft account wearing a custom cape can join an online server again.
- Greptile P1: choosing an official cape left `custom_cape_sha256` in place, and both `activeCapeUrl` and the in-game profile prefer the custom cape, so the official card said "Equipped" while nothing changed. `select_official_cape_cmd` now clears the custom cape in the *same* state write, after the Mojang call has already succeeded, so the switch is one ordered operation: a switch that fails leaves the account wearing the cape it had rather than stripping it. The page no longer pre-clears anything in either direction, and the "None" card asks Mojang first for the same reason. Both commands take `skin_sync_lock`, so overlapping clicks are serialized in the backend instead of interleaving their writes; `applyIfCurrent` keeps a slow snapshot from redrawing over a newer one.
- Greptile P2s: `CapeViewer3D` rebuilt its material on a Folded/Gliding switch while its texture effect watched only `[textureUrl, mode]`, so a pose change left both wings untextured — `pose` is now a dependency. The old stage's geometry, materials and maps are disposed when the stage is rebuilt and when the viewer unmounts (`disposeObject`), which removing the group and `renderer.dispose()` never did. `read_http_request` now refuses a header over 32 KiB or a body over 256 KiB instead of buffering whatever a local process asks for, and the whole exchange is bounded by a 10 s timeout. The folded panel column is `inert` while folded, with focus returned to the toggle, so Tab can no longer reach invisible controls.
- Greptile P1 follow-up: None sent a second command to clear the custom cape even when `select_official_cape_cmd` had already cleared it in the same write, so a custom cape picked while the first command was in flight could be wiped by the *older* one. The second clear now runs only when the snapshot that came back still has a custom cape, so an older None can no longer land on top of a newer choice.
- Greptile P1: the stroke joiner keyed a surface on `hit.object.name`, and every outer box is named `outer`, so two different parts facing the same way could join a stroke and paint the gap between them. The key is now the mesh instance (`uuid`) plus the face normal.
- Greptile P2: stripping `/sessionserver` without requiring the slash let `/sessionserver@attacker.example/x` become `https://sessionserver.mojang.com@attacker.example/x` — a different host. The prefix must now be followed by `/`, the remainder is put back as a path, and a request line that is not an absolute path is refused.
- Notification appearance (the card shape asked for in 1.8.9) now reaches the wardrobe as well. `App.tsx`'s `showToast` was `(msg) => notify(msg)`, so every wardrobe notification was a one-line card with no title, no second line and the same icon whatever had happened. It now forwards `ToastOptions` (and `ToastOptions` carries `tone`), and this round's messages use it: a save reads "Cape saved" over "Cape 2 is in the wardrobe.", an upload reads "Added to capes" over the file's name, and failures carry `tone: "error"` so the card shows the alert icon instead of looking like a note.
- Notifications moved to where they were asked for: the stack is `position: fixed; top: calc(2.75rem + .5rem); right: .75rem` — top right, just under the 44 px title bar — and shrunk from a 23rem full-width card to an 18rem box (1.35rem icon, .55rem padding, .78rem/0.72rem type). Cards stack newest-first and the column scrolls (`max-height: calc(100vh - 4.5rem)`) once there are more than fit. The close button is hidden until the pointer is over its own card (or something inside it has focus), with an `@media (hover: none)` fallback for touch; it keeps its space so the card cannot jump when it appears. Because the stack now grows downward, `ToastStack.dismiss` anchors the closing row to the stack's *top* edge and the entry/exit motion slides down from and back up into the title bar.
- Greptile P2: once the top-right column is height-limited, a card appended at the end could appear below the fold with its timer already running, so the message and its action button expired unseen. `push` now `prepend`s (newest on top, as the stack is documented) and calls `scrollIntoView({ block: "nearest" })` so a card that does not fit, or one that arrives while the column is scrolled down, is brought into view.
- Greptile P2: a dismissing card jumped upward after the column had been scrolled, because `drop` measured the visible offset while an absolutely positioned child scrolls with the content. The measure now adds `this.scrollTop`.
- Greptile follow-up on the same two: the reveal is now deterministic — `push` scrolls the column back to the top (`scrollTo({ top: 0 })`) before the card's clock starts, and only then asks `scrollIntoView` for a card taller than the column, instead of relying on `block: "nearest"` alone.
- Removed the stale "O turns the model" tip (already gone in the previous commit).

## 1.9.2

- Greptile P1: after the editor stopped being a `<dialog>`, Ctrl+K could open the command palette on top of unsaved paint and a palette command navigated straight through `setScreen`, dropping the edits; the editor's own guard only watched dock clicks and skipped inputs. Navigation now has one latch — `src/lib/navigationLock.ts` — raised by the editor while it is dirty, checked by a guarded `setScreen` in `App.tsx` that every route uses (dock, Home, palette commands, shortcuts), and by the palette's own Ctrl+K handler so it cannot even open. `leaveTo()` clears the latch before replaying the click it held back, so Discard and Save still land where the user pointed.
- Greptile P1: `handleModelPixel` joined hits by distance alone (`|dx| <= 24 && |dy| <= 24`), which a seam trivially satisfies — the head's own faces are 8 px apart in the texture. `SkinViewer3D`'s `unpick()` now returns the surface as `mesh:faceNormal` (`hit.face.normal`, rounded), `onPixel` carries it, and the editor joins only when `last.surface === surface`; anything else is a dot at the pixel under the pointer.
- Greptile P1: `handleEditorSave` used `activeAccount` at save time, so opening a skin under one account and switching the picker before saving equipped it on the other. The editor session now records `accountId` at every entry point, the save resolves `owner` from it (falling back to active only if that account is gone), and every `remote()` call in the save — import, rename, remove — uses `owner.id`. The toast names the wardrobe when it differs from the picker.
- Greptile P2s: Shift was dropped on the way through `onPixel`, so Shade could only darken and the eyedropper could only read the current layer on the model — `onPixel` now takes `shift` and both tools use it. `.toast-title`/`.toast-detail` gained `overflow-wrap: anywhere` (a long error escaped the fixed 23rem stack). The colour picker is `w-[min(224px,calc(100vw-2rem))] max-h-[70vh] overflow-auto` instead of a fixed 224 px hanging out of a narrow rail.
- Greptile P1 follow-up: `clearNavigationHolds()` released *every* hold, and `leaveTo()` called it before its `if (!pending) return`, so a slow save finishing in a replaced editor could drop the hold the newer editor had raised (its `[dirty]` effect never re-runs, so nothing raised it again) and Ctrl+K could then walk the new artwork out. The export is gone: each editor keeps its own release in `releaseHold`, releases only that, and only when it actually has a click to replay.
- Greptile P2 follow-up: `refreshLatestStateAfterSyncError` marked the retry on `isMicrosoft` — the *active* account — so a failed save opened under account A left "Retry sync" on B, and pressing it uploaded B's skin. `pendingSkinSyncRetry` is now `string | null` holding the account id, the retry state takes an `account` argument (the editor passes `owner`), the button only appears for that account, `handleRetrySkinSync` refuses to run for any other, and `handleEquipSkin` returns whether it landed so a good retry clears the notice.
- Editor round (reported from a screenshot):
  - The outer layer was hidden outright (`hideOuterLayer` set `object.visible = false` on the `outer` group) while the body layer was selected, so the model lost its hat and jacket. The prop is now `paintBaseOnly`: the group always renders, and `unpick()` skips outer hits (`inOuterLayer` walks the parents) so a drag still reaches the skin underneath.
  - Turning by drag: in `mode="paint"` the viewer sets `controls.mouseButtons = { LEFT: undefined, RIGHT: MOUSE.ROTATE }` and `touches = { ONE: undefined, TWO: DOLLY_ROTATE }`, `paintEvent` ignores any button but 0, and the canvas swallows `contextmenu`. The Turn tool, its `O` key and `mode="rotate"` at the call site are gone; the hint line says right-drag.
  - Resize scrambling: `resizeTexture` finished in a `requestAnimationFrame` with the callbacks captured at click time, so `composite`, `drawDecorations`, `refreshPreview` and `pushSnapshot` all ran against the *old* `tex` — the preview data URL was recomposed at the previous size and the model mapped it onto a new UV grid. A `latestPaint` ref holds the current four callbacks and the frame calls those.
  - Chrome: the header carries Back, title, Model/Texture, size, undo, redo, Save and a rail toggle; Compare/Names/Grid/Tips moved to a View panel and Clear part/Clear all to a Clear panel; Repair removed. Root is transparent (the launcher wallpaper shows), the drawing surface keeps `bg-bg` + the checkerboard, and the rail is `w-[300px]` ↔ `w-0` with `transition-[width,opacity]`, `aria-hidden` and `pointer-events-none` when folded. Actives use `bg-accent text-accent-fg` instead of `bg-fg text-bg`.
- Greptile P2 follow-up: the guard that keeps one account's notice off another account's button also blocked a legitimate retry — an account with its own `pending_skin_upload` was refused because `pendingSkinSyncRetry` named somebody else. The check is now "this account owes *something*": its own failed save, or the server's pending upload. The local notice is cleared only when it was this account's.
- Bump to 1.9.2.

## 1.9.1

- **Root cause of the update loop:** `latest()` compared the release tag against `env!("CARGO_PKG_VERSION")`, the version in the workspace `Cargo.toml`, while the launcher's visible version comes from `tauri.conf.json`. The 1.8.9 round bumped the two JSON files but not `Cargo.toml`, so every installed 1.8.9 binary believed it was 1.8.8: `check_update` kept reporting v1.8.9 as newer, the prompt asked to install the release the player was already running, the NSIS installer ran, and after the restart the same offer came back. From the outside that reads as the updater failing, over and over.
- `latest()` now takes the running version as an argument and both callers pass `app.package_info().version`, the version Tauri itself reports, so the updater can never disagree with the bundle it ships inside.
- `Cargo.toml` and `Cargo.lock` are bumped to 1.9.1 with the rest, and `.github/release-notes.mjs` (already run as "Validate the release changelog" in the build job) now fails when `Cargo.toml` or `Cargo.lock` disagrees with `package.json`/`tauri.conf.json`. The class of bug is caught at build time from now on, before a release is published.
- Anyone still on 1.8.9 will be offered 1.9.1, which is genuinely newer, so the loop ends with one ordinary update.
- The settings redesign below was prepared as 1.9.0, which was never published, so its notes are folded into this release.
- `SettingsKit.tsx` is the settings surface in one place: `SettingsCard` (one outline, one radius, an inset hairline instead of a border), `SettingsGroup` (label outside the card), `SettingsRow` (label, optional hint, control right or under it) and `SettingsValue` (the little pill for a read-only value). Spacing lives in the stylesheet as `--space-1…8`, so no screen invents its own padding.
- Profile settings is rebuilt on it: Artwork, General, Performance, Danger zone, then Instance tools. The bug behind the doubled line was structural — the two settings `<fieldset>`s were siblings of a wrapper with no gap, so their borders met; the tab now stacks with `space-y-6` and hairlines come from `box-shadow` between rows only.
- The global Settings screen, Appearance, accent and background cards, and the instance tools all use the same card and label classes, so the family matches.
- Motion: `--dur-1…3` (120/180/240ms) with the existing `--ease-out`; `.enter-rise` fades a card in with a 6px rise and staggers stacked cards 35ms apart; `.launcher-tab-content` finally has a definition, so switching tabs animates instead of snapping; `.pressable` gives controls a 3% press. All of it is switched off under `prefers-reduced-motion`.
- Review fix (Greptile): `ProfileArtwork` wrapped a `display:none` file input in a `<label>`, so the banner picker was unreachable by keyboard — the label cannot take focus and the input is out of the tab order. It is a `<button>` that clicks a ref to the hidden input now, and `SkinEditor`'s `FileButton` had the identical label-versus-hidden-input shape and got the same treatment.
- The memory slider is labelled by the row it sits in again (`htmlFor` on `SettingsRow` instead of a bare `aria-label`), so its accessible name is the full "Memory allocation · 4 GB" the UI smoke test asks for.
- Bump to 1.9.1.

## 1.8.9

- The editor edits the skin on the model. `SkinViewer3D` grew a `paint` mode: pointer events are raycast against the player, the hit is turned into a UV and then into a texture pixel (with a vertical flip, since three.js counts up from the bottom), and every tool that works on one pixel — pencil, eraser, fill, shade, noise, stamp, eyedropper, symmetry — runs through the same handler as the flat canvas.
- A `rotate` tool turns the model with the orbit controls instead of painting, so the back of the head and the cape are reachable. Line, box, circle, select, move and fade need a rectangle, so they switch back to the texture view rather than pretending to work in 3D.
- Drags are coalesced to one hit per frame and joined only while consecutive hits stay within 24 px, which keeps a stroke from smearing across a UV seam.
- The Body layer hides the outer meshes while it is selected, so the pointer reaches the skin underneath; painting either layer still writes to the right canvas.
- The colour picker gains a wheel: a hue ring plus a saturation/brightness square, with the hue kept in state so it survives a trip through grey. It sits behind a Wheel/Swatches switch inside the existing picker rather than replacing the palette.
- `PartDiagram` is a front-view player of clickable blocks; hiding a part sets `visible` on the matching skinview3d group (`head`, `leftArm`, …), which the editor and the model both honour.
- Layer wording follows the game: Body and Outer layer, with the real geometry in the hint — 0.5 px above the body, 1 px above the head, transparency allowed, and a body layer that Java draws opaque so a transparent pixel there is black.
- Toasts are cards now: icon square, bold title, muted detail, optional progress bar, dismiss button, stacked bottom-left, still pausing on hover and gliding when one closes. `notify()` takes `title`, `detail`, `progress` and `sticky`, and `updateToast(id, …)` moves a bar that is already on screen.
- `SkinEditor` is a page, not a `<dialog>`: `role="region"`, `h-full`, its own header with a back arrow, the asset line (name · size · model) and a primary Save button. The wardrobe swaps the editor in for its own content, so its WebGL canvas unmounts and only one 3D context is ever alive.
- Leaving is guarded. `close()` opens the prompt whenever the history cursor has moved or the texture was touched, and the prompt now offers Keep editing, Discard and Save and go back; the last one runs the same save path as the header button and only navigates when the save resolved.
- `save()` returns a boolean so the prompt can tell a failed save (error stays on screen) from a good one.
- Escape backs out of the editor when there is no selection to clear, and clears the selection first when there is.
- Dock clicks are captured in the capture phase while the editor is dirty: the click is stopped, the pending button is remembered, and it is replayed once after Discard or a successful save, which keeps a stray navigation from silently dropping the work.
- Publish again: `64573d4` added a workflow-level `permissions: contents: read` cap, and every publish since has stopped at the release call — 1.8.7 was the last release to appear. The cap is gone, each job now declares what it needs (read for the builds and the signing check, write for the publisher), and the publisher traps errors so a failure names the command that broke instead of leaving a bare exit code.
- Review fixes: the texture repaints when its canvases mount, Noise acts on a single click on the model, `O` switches to the model it turns, a second Escape (or Back) cancels the discard prompt instead of discarding, the dock guard replays the button rather than the dock, the palette is held back while there are unsaved edits, the wheel keeps its hue through grey, a patched toast can show its new detail line and shed `sticky`, and the toast registry drops handles for cards that are gone.
- Bump to 1.8.9.

## 1.8.8

- Rebuild `SkinEditor` as a two-layer pixel studio. Both layers are separate canvases that composite into one view, so hiding the overlay never changes what is saved.
- Tools: pencil, eraser, fill (with tolerance), eyedropper, line, box, circle, rectangular and free-hand select, move, shade (Shift lightens), noise, fade and stamp, plus a mirror tool that flips the part or the whole texture in place.
- Symmetry mirrors left-to-right and top-to-bottom, with a base/sleeves/both scope resolved against the per-pixel layer mask, and copy-arm/copy-leg moves the mirrored faces.
- Selection is a 1-bit mask, so fill, clear, invert and move all work on it; `Move` lifts the masked pixels, drags them and rewrites the mask on drop.
- Sizes: 64/128/256 skins, 64×32 to 512×256 capes, resampled nearest-neighbour; history resets with a labelled entry rather than silently reverting to the imported file.
- History is a snapshot list with jump-to-step; drafts and palettes live in `localStorage` (`twilight.skinDrafts.v1`, `twilight.skinPalettes.v1`).
- Legacy 64×32 skins are modernised through a 64×64 scratch canvas, so HD resizes keep the mirrored limbs.
- Capes are PNG only. Minecraft renders a cape from one still texture and the offline account's cape is served as a single PNG by the local Yggdrasil server, so there is no place for an animated cape to run; the wardrobe and the editor refuse GIFs rather than keeping frames that can never play.
- New command `fetch_player_textures` resolves a name to data URLs server-side, because a cross-origin texture would taint the editor canvas.
- Bump to 1.8.8.

## 1.8.7

- Add `SkinEditor`: a 64 × 64 skin / 64 × 32 cape canvas with pencil, eraser, fill and eyedropper, a 1–6 px brush, 40 steps of undo, UV part guides, texture-derived swatches and a live head preview. `P` / `E` / `B` / `I` pick a tool, `Ctrl+Z` and `Ctrl+Shift+Z` walk history, `Escape` asks before dropping unsaved work.
- Wardrobe gains Create skin, Create cape and a per-asset Edit button. Saving an existing texture offers *Save as new* and *Replace*; capes emphasise the copy.
- Guard replacement: a save only deletes the old hash when it differs from the new one, restores the edited name, leaves the original in place while another account still wears it, and only closes the editor session that started the save.
- Modernise a legacy 64 × 32 skin by mirroring the right limbs into the left ones, since a square texture gets no mirroring from the game.
- Refuse painting and replacing until the texture has loaded, and refuse replacement of a texture larger than the canvas.
- Re-measure the dropdown when options arrive while it is open; clamp the cape preview against Preflight's `max-width: 100%`.
- Bump to 1.8.7.

## 1.8.6

- Replace every native `<select>` with the portalled listbox in `src/components/Select.tsx`: `data-value` options, height capped to the room on the side it opens towards, scroll-to-current on open, Tab wrapped inside a modal dialog and no change event for a value that is already set.
- Composite the hat and hood overlay onto the six base head faces before the 64px cut, so wardrobe previews and account portraits keep them.
- Retune light mode: cap the seasonal art brightness, grey the snow and keep contrast on cards and controls.
- Custom background opens the file chooser from its own click and stays staged until Apply. Choosing a preset clears a staged Custom panel.
- Drop skeletons everywhere but the Modrinth browser. Each screen renders a one-line `role="status"` while it loads.
- Smoke tests drive the custom dropdowns through `tests/fixtures/select.py`, and follow the background flow with `expect_file_chooser`.
- Bump the release to 1.8.6 across `package.json`, `package-lock.json`, `src-tauri/tauri.conf.json`, `Cargo.toml`, `Cargo.lock` and `src/release-history.json`, so the next tag publishes a signed Windows installer.

## 1.8.5

- Stage verified NSIS installers in the background on unmetered Windows connections. Check Ed25519 signatures over the release version, filename and SHA-256 digest. Fall back to GitHub when signing is unavailable. Preserve portable, MSI and Linux update paths.
- Remove the startup network gate. Add loading placeholders, immediate button feedback, bottom-right notifications and modpack download estimates.
- Validate offline names and duplicates in the UI, preview storage lock and native account transaction. Keep existing accounts intact.
- Pin the profile dialog actions, reorganize profile settings and separate modpack discovery from regular browsing.
- Restore Light, add ink transitions and expand Ctrl+K with grouped results, typo matching, worlds and recent commands.
- Keep custom media in local webview storage, with preview, layout, brightness, blur, playback and low-power options. Codec availability depends on the host.

## 1.8.4

- Select a specific Modrinth modpack release before downloading. Verify the release belongs to the chosen project and install its exact archive.
- Report archive bytes and verified client files through the same progress channel in the dialog and Notifications.
- Cancel the selected request and discard its temporary files. Closing the dialog keeps the install running without switching screens on completion.
- Hide in-progress imports from profile recovery.

## 1.8.3

- Migrate a readable `state.json` to `state-v2.json` on first launch. Earlier versions use a separate index after migration. Avoid switching versions against the same game folders.
- Stop before resetting an unreadable library or initializing over existing instances without an index.
- Reconnect unlisted instance folders from Profiles. Choose the original game version and loader. Reconnection creates a new profile record and leaves game files in place. It cannot recover overwritten account credentials, settings or modpack links.

## 1.8.2

- Remove Crash Doctor, including the automated diagnosis, suggested fixes and analysis command.
- Keep launch failure details, log downloads and the profile logs shortcut. Saved logs retain username, home path and access-token redaction.

## 1.8.1

- Remove the hover rotation from the Profile settings icon for Java and Horizon Rust Edition.

## 1.8.0

- Add a folder shortcut beside Profile settings for Java and Horizon Rust Edition. It opens the selected profile’s directory in the desktop file manager.

## 1.7.9

- Enable the desktop world map and world actions menu for Horizon Rust Edition.
- Resolve maps and Reveal folder through the same checked saves directory as world backups, including nested Horizon instances.

## 1.7.8

- Import a world folder or single-world ZIP into Saves as a backup or directly into a profile as a playable copy.
- Stage imports before publishing them, skip session locks and number duplicate world names. Reject links, unsafe archive paths and imports exceeding 8 GiB or 100,000 entries.

## 1.7.7

- Resolve Java and Horizon saves against the verified profile directory before comparing paths. Windows extended path prefixes no longer trigger a false linked-folder warning.
- Use the same path checks for backups, restores, world deletion and profile transfers. Windows CI now covers ordinary saves, nested Horizon worlds and directory junctions.

## 1.7.6

- Read total physical memory for the profile RAM slider with GlobalMemoryStatusEx on Windows. This removes a PowerShell process each time the profile workspace opens.
- Start Java, Horizon, taskkill and the Windows uninstall helper with CREATE_NO_WINDOW. The uninstall action still uses PowerShell. Live log pipes, game windows and installer prompts are unchanged.

## 1.7.5

- Windows portable and NSIS installations use a separate native TwilightUpdater.exe. Twilight checks its release digest before launch. The helper verifies the matching portable executable before Twilight exits.
- The updater backs up the executable, replaces it in place and relaunches Twilight. A launch failure or exit within five seconds triggers rollback. Only the executable is restored.
- GitHub releases now include the standalone updater. The fallback prompt offers Download Updater, Retry and Later. MSI and Linux keep their package-specific update paths.

## 1.7.4

### Profile folders

- New, imported and duplicated profiles use their display names under `instances/`. Twilight replaces unsupported filename characters and adds numbered suffixes when names collide.
- Existing Java and Rust Edition folders move in place at startup. Renames keep the profile ID, playtime and settings links. Locked legacy folders keep their original path and retry on the next launch.
- Twilight records pending moves and rolls back a rename if saving fails. External shortcuts that reference the previous directory need updating.
- Only one launcher can use a data directory at a time. Interrupted moves that cannot roll back are retried on restart, while other profiles remain usable.
- For local integrations with the unpublished `twilight-core` crate, replace `LauncherPaths { root }` with `LauncherPaths::from_root(root)?`. Hold the guard from `paths.lock_data_dir()?` before loading state, exit on `None`, and clone the initialized paths for shared access.

## 1.7.3

- The sidebar and command palette now share the outlined Profiles cube and the Statistics chart. Profile artwork stays unchanged.

## 1.7.2

### Java Edition authentication

- Pass the Minecraft access token to the game through a private input pipe. Realms and player attributes can now use the same session as multiplayer. The previous local broker substituted the token only for server joins.
- Keep the Microsoft refresh token in the launcher. The Minecraft session is available to code running inside the game, including mods. Only install mods you trust.
- Building from source now requires JDK 17 or 21. The bundled helper targets Java 8 and later.

## 1.7.1

### Explore Java worlds in the desktop launcher

- Right-click a world in a profile’s Worlds tab or press Shift+F10 to open a map. The menu also offers Reveal folder, Back up to Saves and Delete. Deletion still requires confirmation.
- Conic renders saved terrain at block resolution in 512 × 512 tiles. The map prioritizes the visible area, supports cancellation and retry, and leaves save files untouched. Close Minecraft before opening the map so the launcher can read the world safely.
- Drag to pan, zoom at the pointer, jump to X/Z coordinates or press Home to return to spawn. Hover for surface height, biome, block and water depth where recorded. Twilight remembers the camera per world and dimension.
- Change water and shading settings or save a PNG of the visible area. Generated Nether, End and named dimensions are available alongside the Overworld. ZIP backups and Rust Edition worlds are outside this release.

## 1.7.0

### A Windows update no longer reinstalls the launcher

Updating an installed Windows build ran the `.exe` setup the release ships. That setup removes the old installation and puts a new one in its place: for as long as it runs there is no launcher, no shortcut and no uninstall entry, and it takes over the window you were using. The launcher is one executable, so it does not need any of that.

- **The update now replaces the executable after it exits**, exactly as the AppImage has always done: the download is verified, staged beside the executable, and a helper waits for the process to end, re-checks the SHA-256 of the staged file, and swaps it in. Nothing runs while you work. The dialog says so instead of closing the launcher: *"Update ready. Close Twilight and open it again to run the new version — you can keep working until then."*
- **It picks the portable executable from the release** for that swap — the same binary the installed build already contains — and only falls back to the setup when a release predates that asset.
- **If the folder cannot be written to, it says so** and does not half-install anything. Before downloading, the folder is probed; a copy installed somewhere an ordinary account cannot write keeps using the setup it has always used.
- **An MSI keeps its installer**, deliberately. Windows Installer tracks the files it installed and repairs a modified one back to the old version, which would turn a swap into an update loop.
- **A failed replacement is remembered, and the next attempt takes the other road.** The marker is written before the swap and deleted only when it succeeds, so a version that already failed to swap falls back to its setup instead of failing the same way twice — and the next launch says the previous update failed rather than pretending nothing happened. The pending marker and lock are now named for what they are — `replacement.lock`, `replacement-failed` — because they are no longer only about portable copies.
- **The helper waits for every window, not just the one that started it.** Any Twilight from the same installation holds the executable open, and the old helper watched only the process that spawned it: a second window left open — or the user reopening the launcher as the dialog asked — made the replacement fail after thirty seconds of retries. It now waits for all of them, up to ten minutes, and only then starts retrying the swap. A failed attempt also deletes the binary it staged, so retries no longer pile up full copies under the launcher's data directory.
- **An asset GitHub forgot to digest cannot win the choice.** Selection now only considers assets that carry a SHA-256, so a digest-less portable build no longer shadows a perfectly installable setup beside it.

Tests cover the asset preference (`a_windows_install_prefers_replacing_its_own_executable`), the fallback to a setup-only release, that nothing usable published is "no update" rather than an error, and that an asset without a usable digest cannot hide one that has it (`an_asset_without_a_digest_cannot_hide_the_usable_one`).

Known and accepted: because only the executable is replaced, Apps & Features keeps showing the version the last setup installed. That number is metadata the installer wrote; the launcher itself reports the version it is running.

## 1.6.9

Every bug this scan could find and verify, in one release — including the command palette work that had been planned for 1.7.0.

### The command palette (Ctrl+K)

Seven faults, five of them only visible to someone using the keyboard:

- **The highlight was invisible to a screen reader.** The list was a stack of `<button>`s inside a plain `<div>`: nothing said which command Enter would run, and the arrow keys changed a highlight assistive technology never heard about. The field is a `combobox` with `aria-controls`, `aria-expanded` and `aria-activedescendant`; the list is a `listbox` of `option`s with `aria-selected`; a `role="status"` region announces the result count.
- **Closing dropped the keyboard at the top of the window.** Opening remembered nothing, so a keyboard user who ran a command from a row had to tab in from the beginning again. The element that had focus is remembered and refocused once the closing frame has settled — a command changes the view, so the opener can be replaced or a newly mounted control can autofocus, and focusing during the cleanup loses that race to either.
- **The page scrolled behind the overlay.** `body` overflow was never touched. It is locked while open and restored on close.
- **Arrow keys stopped at the ends.** They wrap now, and they step from the highlight that is actually drawn rather than from an index a shorter list may have left behind — the two used to disagree, so a profile that vanished mid-list made the arrows jump and Enter run a different command than the one highlighted.
- **A dialog opening on top kept none of its keys.** The palette's window handler was still consuming Escape, the arrows, Enter and Tab for an overlay hidden under the top layer. It stands down while any `dialog[open]` exists.
- **An input method fought the palette.** With an IME composing, arrows and Enter belong to the candidate list; the palette now leaves them alone (`e.isComposing`).
- **Tab escaped the overlay.** The overlay covers the window but not its focus order, and every row was its own tab stop: Tab walked out of the palette onto controls hidden behind it, where Enter pressed a button nobody could see. The rows leave the tab order (the highlight is the selection) and Tab keeps focus in the field.
- **Ctrl+K opened a palette nobody could see.** A native `<dialog>` paints in the browser top layer, above anything a portal can draw, so with a confirmation dialog open the palette was invisible while still consuming Escape and the arrows. The shortcut stands down while `dialog[open]` exists. The sidebar trigger also gains `aria-haspopup` and `aria-keyshortcuts`.

`tests/palette_smoke.py` covers the keyboard path: open from the shortcut, focus in the field, `aria-activedescendant` following the highlight, wrap at both ends, filter resetting the highlight, Enter running a command and closing, focus and page scroll restored, Escape closing without running, and the modal guard.

### Archive extraction wrote through links (found by review on 1.6.8, deferred to here)

`extract_archive_inside_profile` joined each entry onto the resolved destination with `dest_root.join(enclosed)`. `enclosed_name` refuses `..`, but it does not look at what is already on disk: an entry `inner/evil.txt` written into a destination where `inner` is a link to somewhere outside the profile created its file out there.

- Each entry is now resolved again through `resolve_inside_profile_path` — a new `Path`-typed variant, because archive entries are paths and rebuilding a string to re-parse it is where non-UTF-8 names get mangled — so containment is re-checked after the join, and an entry that would leave the profile is refused with the entry's name in the error.
- **A hard link cannot be truncated from inside.** A hard link has no target to canonicalize away; it is the same file under a second name, so `File::create` on the inside name rewrote the file outside. Existing entries are removed and the file is created with `create_new`, which also turns a path swapped in at the last moment into a refusal rather than a write.
- **A refused archive takes back what it wrote.** Entries were written one by one, so a refusal halfway left a partial install that the retry tripped over. Extraction now records the files and folders it creates and removes them, newest first, before returning the error.
- **A destination with a leading separator works.** `resolve_inside_profile` strips a leading `/` and accepted such a destination; the per-entry join did not, so the destination resolved and every entry under it was refused.
- Test `extraction_does_not_write_through_a_link_in_the_destination` builds exactly that archive and link, asserts extraction fails, and asserts nothing appeared outside.

### Craft

- The boot screen used `100vh`, which is the taller of the two viewport heights on a phone browser and leaves the page scrolling by a few dozen pixels. It is `100dvh`.

### What the scan checked and found clean

Worth recording, because "fixed everything" is only meaningful next to what was looked at: every `JSON.parse` of stored state (both guarded, and `bridge.ts` drops removed themes), every `localStorage` reader, listener registration against its removal (`main.tsx`'s single global listener is the intended app-lifetime one), `unwrap`/`expect` outside `#[cfg(test)]` in `crates/` and `src-tauri/` (the playtime lock was the last one and went in 1.6.7), the updater's semver and prerelease gate, zip-slip and expansion budgets, the Horizon download digest and URL-prefix checks, and `save_state`'s tempfile-and-fsync path.

## 1.6.8

`resolve_inside_profile` answered two questions wrongly: whether a path stays inside the profile, and whether a lookup may create things.

- **Containment was lexical.** The function joined the profile root and the user's relative path, popped `..` textually, and checked `starts_with`. A symlink inside the profile defeated it completely: `mods/link -> /etc` made `mods/link/passwd` pass the check, and the caller then read, wrote or deleted `/etc/passwd` through the link. Some read paths had grown their own `canonicalize() == path` checks to defend themselves (`read_profile_text_file`, `config_write_text`); the writers had not.
  - Containment is now decided on real paths. `..` is still refused lexically first, because a path that climbs must be refused whatever the filesystem would do with it. Then `deepest_existing` walks up to the deepest part of the path that exists, that part is canonicalized, and it must sit inside the canonical profile; the part that does not exist yet is appended to it.
  - `deepest_existing` uses `symlink_metadata`, not `exists`: a broken link *is* there as a link, and treating it as absent would hand back a path that a write follows to a target outside the profile. A link that cannot be resolved is refused rather than guessed at.
  - A link that stays inside the profile is still usable, which is the case the old code also allowed and this keeps.
- **A lookup created the layout.** The function started with `ensure_profile_layout(profile_id)?.canonicalize()`, which creates `mods`, `config`, `resourcepacks`, `shaderpacks`, `saves`, `screenshots`, `datapacks_global` and `logs` — eight `mkdir` calls — before answering a question that is usually a read. Listing a directory created the directory tree being listed.
  - `resolve_inside_profile` now creates nothing. Every writer already calls `create_dir_all` on the result (`create_profile_subfolder`, `write_uploaded_bytes_into_profile`, `extract_archive_inside_profile`, `rename_or_move_profile_entry`, the pack installer), so nothing was relying on it.
  - `list_profile_directory` drops its own `ensure_profile_layout` call and returns an empty list for a profile that does not exist yet; `delete_profile_entry` compares against `real_profile_dir` instead of creating the layout in order to delete from it.
  - New `real_profile_dir` is the read-only counterpart of `ensure_profile_layout`: canonical path, created nothing.
- **Answered in review, before merge.** Sourcery's sharper note was that a resolver which follows links changes what *deleting* and *renaming* mean: returning the referent made `delete_profile_entry` delete the directory a link pointed at, and `rename_or_move_profile_entry` move it. The two needs are different, so there are now two resolvers.
  - `resolve_entry_inside_profile` joins lexically through the shared `join_without_climbing` and returns the entry, link and all. Deleting and renaming use it, which is also the safer direction: nothing is followed, so nothing outside can be touched.
  - `delete_profile_entry` asks `symlink_metadata` what the entry is. `is_dir()` follows the link, so a link to a folder used to be answered with `remove_dir_all` and failed; a link is a file for removal purposes.
  - Its root guard compares two lexical paths, so it no longer depends on the profile existing to be checked at all.
  - `list_profile_directory` treats only `NotFound` as an empty listing; a permission error is now an error instead of an empty folder.
  - The "creates nothing" test checks all eight layout folders, not four.
  - Three notes are declined and recorded rather than silently dropped: a profile folder that is itself a link (the profile simply lives where the link points), path swaps between check and use (a real TOCTOU class that needs `openat`-style plumbing, not a string check), and the first config write into a profile that does not exist yet — unchanged by this PR, and only reachable for a profile that is already being edited.
- **Tests.** `resolving_a_path_inside_a_profile_creates_nothing` asserts the resolved path and that none of the eight folders appeared, and that a profile which does not exist resolves without being created. `a_link_inside_a_profile_cannot_lead_out_of_it` builds a link out of the profile and asserts both the link itself and a path through it are refused, while a link that points inside the profile still resolves.

## 1.6.7

A latent failure in the playtime session: one panic in the wrong place and the session was gone.

- **What was wrong.** `crates/twilight-core/src/launch.rs` kept the session in a `std::sync::Mutex` and reached it with `lock().unwrap()` in three places, plus `let Ok(mut session) = activity.lock() else { … }` in `attribute_played_world`. A mutex is poisoned by any panic that happens while the lock is held, and every later `unwrap` on it panics too. In this function the consequences are: the 30-second checkpoint loop dies, the final checkpoint never runs (the session's minutes are never written), `attribute_played_world` silently returns `None` (a world played inside the game's own menus is never named), and `launch_destination` panics before returning the exit status, so the launcher never learns the game stopped.
- **What it does now.** `lock_activity` recovers the guard from a poisoned mutex (`Err(poisoned) => poisoned.into_inner()`) and continues with the session. The session is a plain value — a list of visits and a file path — so it is still readable and still worth saving. The first recovery prints one line saying that log lines which panicked may be missing from the session; it does not print per call.
- **A panic inside the session no longer ends the launch either.** `guarded` wraps every session step — the live log line, the replayed log line, the 30-second checkpoint and the final one — in `catch_unwind`, so a parser panic is reported once and the step is skipped instead of unwinding through `launch_destination` and taking the exit status with it. `writeln!(stderr)` replaces `eprintln!` in the recovery path, because `eprintln!` panics when stderr cannot be written and the guard is still inside the `PoisonError` at that point.
- **Why recover rather than abort.** The panic that poisoned the lock has already happened and has already been reported wherever it happened. Refusing to write the playtime afterwards adds a second, unrelated loss on top of it.
- **Tests.** `a_poisoned_playtime_lock_still_saves_the_session` poisons the mutex with a real panic inside `catch_unwind`, asserts `is_poisoned()`, then checkpoints through `lock_activity` and asserts the record holds the full 600 seconds. `a_panicking_session_step_does_not_leave_the_launch` proves `guarded` returns `None` for a panicking step and the value for a working one.

## 1.6.6

Two places where a read failed and the launcher carried on as if the data had never existed.

- **An unreadable `state.json` was a silent wipe.** `load_or_init_state` (`crates/twilight-core/src/lib.rs`) copied the unreadable file to `launcher-state-<uuid>.json`, wrote defaults, and returned them with no word to anyone: the user opened the launcher to no profiles, no accounts and default settings, and nothing said why. The copy was technically there, but nothing named it and nothing told them it existed.
  - New `load_or_init_state_reporting` returns `(snapshot, Option<PathBuf>)`, naming the file it replaced; `load_or_init_state` keeps its signature by discarding the second value, so the three callers in `microsoft.rs` and the tests are untouched.
  - The launcher binary stores that notice in `AppContext::state_recovery` and exposes `take_state_recovery`, which returns it once. `App.tsx` raises it as a persistent notification, so it lands in the notification history with the backup file's full path rather than timing out after a few seconds.
  - Test `a_recovered_state_names_the_file_it_replaced`: the backup exists, its contents are the unreadable text, and the second load of the file it wrote reports nothing.
- **An unreadable library layout was a silent reset.** `loadShelves` and `loadOps` (`src/components/InstanceLibrary.tsx`) answered `catch { return {}; }`. The next shelf write then persisted that empty object over the unreadable one, so a corrupt or hand-edited layout became "all groups, favourites and hidden instances gone", permanently.
  - The unreadable text is now copied to `<key>.unreadable.<timestamp>` before anything writes, and the empty result is cached against that raw text so a render loop reports once, not per keystroke.
  - `takeShelvesFault()` hands the message to `InstanceLibrary`, which shows it in place and as a persistent notification.
  - `tests/library_smoke.py` seeds `{oops`, reloads, and asserts both the message and the quarantined key with the original text.
  - `tests/library_smoke.py` seeds `{oops`, reloads, and asserts the fault is reported and the quarantined key holds the original text.
- **Answered in review, before merge.**
  - A state file that exists but is not readable text (not UTF-8, or unreadable) used to be fatal — `read_to_string` failed, `run` panicked on its `expect`, and the launcher did not start. It now recovers the same way an unparsable file does: keep a copy, start on defaults, say so. `a_state_file_that_is_not_text_still_recovers` covers it.
  - The recovery notice lived only in memory, so a process that exited before the window asked lost it. It is now written to `state-recovery.json` beside the state, taken and deleted on every start, so it survives the crash that caused it and is still said exactly once. `a_recovery_note_outlives_the_process_that_wrote_it` covers it.
  - If the unreadable layout could not be set aside (storage full), `reportUnreadable` now blocks the shelf and undo writes instead of letting them store the empty result over the original. `organize` reports the real reason instead of one generic sentence.
  - JSON that parses but is not a layout, and entries inside it that are not objects, are reported rather than silently dropped, and the raw text is kept.
  - The quarantine key carries a serial as well as a timestamp, so two corruptions in one millisecond cannot overwrite each other's evidence.
  - `App.tsx` takes a pending layout fault at startup too: the library page is not always opened, and the message should not wait for it.

## 1.6.5

Six pieces of code that nothing called, and a smoke test that could not see the museum come back.

- **`launch.rs`: `prepare_and_spawn_minecraft`.** An unused wrapper that forwarded to `launch_destination`, carrying a nine-line doc comment promising loader auto-update, portable Java, isolated loader JARs and an offline skin server — all of which `launch_destination` still does. The doc comment advertised a function nobody called, which is worse than no function: it described the launch path in a place the launch path does not live.
- **`files.rs`: `import_external_file_into_profile`.** Copied an arbitrary external path into a profile. Every caller uploads bytes instead (`write_uploaded_bytes_into_profile`), which is the only shape the webview can hand over; a path-based import cannot be reached from the frontend at all.
- **`files.rs`: `copy_profile_entry`.** Recursive copy of a directory, superseded by `rename_or_move_profile_entry` and used by nothing. It was also the last `walkdir` user in this file, but `walkdir` still has three other callers in the crate.
- **`auth.rs`: `import_png_path_to_wardrobe`.** Read a PNG from a filesystem path to add it to the wardrobe; callers pass bytes, so the path variant could never run. Its `use std::path::Path;` import went with it.
- **`horizon.rs`: `java_access_token`.** A `#[deprecated]` wrapper returning only the access token and discarding `reuse_until`, which is the entire point of `java_session`. Deprecated with no callers is just dead weight.
- **`types/launcher.ts`: `IslandActivity` and `ISLAND_SPRING`.** An interface for the old Dynamic Island activity shape, and a spring token next to `INDICATOR_SPRING` that no component used.

Net −150 lines, no behaviour change: nothing here is reachable from the frontend or from another Rust module.

**Test.** `library_smoke.py` asserted a world name was a heading, which stays true even if a button wraps the heading — so a museum-style entry point could return and the test would still pass. Both world-name assertions now also assert zero buttons with that name.

## 1.6.4

The World Museum is deleted, not repaired. 1.6.3 shipped a real map and it still read as flat coloured chunks next to a statistics page nobody opened twice, so the whole feature goes rather than getting a fourth release of polish.

- **Deleted, in full.** `crates/twilight-core/src/world_museum/` (11 files, 5,701 lines: `nbt`, `nbt_tree`, `chunks`, `surface`, `tiles`, `markers`, `stats`, `advancements`, `acceptance`, `single_file`, `mod`), `src/components/world-museum/WorldMuseum.tsx` (811 lines), `src/types/worldMuseum.ts` (140 lines), `docs/museum-acceptance.md`, `tests/museum_smoke.py`, and the `world_museum` line in `crates/twilight-core/src/lib.rs`.
- **Commands gone.** `world_museum_world_cmd`, `world_museum_backup_cmd`, `world_museum_marker_add_cmd` and `world_museum_marker_remove_cmd` leave the `invoke_handler` list and `src-tauri/src/lib.rs`. `reserve_profile` stays: eight other commands use it.
- **Bridge gone.** `worldMuseumWorld`, `worldMuseumBackup`, `worldMuseumMarkerAdd`, `worldMuseumMarkerRemove`, the `MuseumManualMarker`/`MuseumWorldFacts` import and the browser-preview marker store that backed `localStorage` keys `twilight.preview.markers.*`.
- **Rows are rows.** `ProfileWorlds` loses the museum state, `openMuseum`/`closeMuseum`, `openFromRow`, `museumAvailable`, `data-museum-row`/`data-museum-row-target`, the conditional `cursor-pointer`, and the sentence "Open a world to see it in the World Museum."; the world name is a plain `<h3>` again. `SavesView` loses the same wiring, `rustProfiles` and `museumAvailable(save)`, and its name is a plain `<h2>`. `formatRecordedDate` — which the rows still need for "Modified" and "Created" — moves to `src/lib/format.ts` rather than dying with its file.
- **Tests.** `tests/museum_smoke.py` is deleted and drops off the CI matrix. `tests/library_smoke.py` asserted that a world name was a *button*; it now asserts a *heading*, which is the behaviour the deletion restores, and keeps asserting that a directory named `level.dat` is not a world.
- **Leftovers are inert.** Marker files and sampled tiles an older install wrote under the launcher's app-data are no longer read or written. No migration deletes them, because nothing points at them any more.

## 1.6.3

The museum's map is a map now, and the museum stops classifying a world for you.

- **The vertical-line bug.** `spread_out` in `crates/twilight-core/src/world_museum/surface.rs` picked one sample slot per region by stepping through the chunk index list. Since an index is `z * 32 + x`, that walked one column of a region, so a fully populated region was drawn as a single strip — 6 × 223 px in the reproduction. It now takes one chunk near the centre of each cell of an 8 × 8 grid, so a region is sampled in both directions (64 samples per region, up from 32). `CACHE_VERSION` goes 2 → 3, so tiles sampled the old way are ignored rather than served.
- **No size cap.** The overworld window is drawn whatever its extent; a surface 640 chunks wide used to be refused with "Too wide to draw." and is now drawn at one pixel per chunk, with the map zooming and panning instead of the component giving up.
- **An interactive map.** One map panel on the right: dimension tabs, wheel zoom about the pointer, drag to pan, arrow keys and `+`/`-`/`0` when focused, zoom and fit buttons, centre-on-spawn and centre-on-player, and the chunk and block coordinates under the cursor.
- **Manual markers.** New `crates/twilight-core/src/world_museum/markers.rs` keeps points the user places in the launcher's cache folder — one hashed JSON file per entry, written through a temporary file and renamed, capped at 200 markers of 48 characters each. Two commands (`world_museum_marker_add_cmd`, `world_museum_marker_remove_cmd`) and the entry's `markers_key` are the whole surface. Worlds stay read-only.
- **Structure markers removed.** The recorded-structure reader, `MAX_MARKERS` and the window's `markers` field are gone. The surface window now draws the world's blocks only; the spawn and the last player position come from `level.dat`, and everything else on the map is a marker the user placed.
- **Advancements as a grid.** `AdvancementFacts` gains `completed_ids` (at most 300), so the museum draws completed advancements as an icon grid with the tab's colour and shape, hover and keyboard-focus tooltips, and the file it read.
- **Statistics in groups.** Activity, Travel, Mining and Combat containers in Settings' shape, each breakdown folded into a `<details>`; the facts list keeps only what the save records about itself.
- **Two players are named, never mixed.** When statistics and advancements come from different player files, the museum says which two files those are instead of showing them as one player.

## 1.6.2

The Linux toggles stop pretending, and a running game can be stopped without leaving the launcher.

- **Force stop.** A running instance shows a red control — a circle with a filled square in the middle, a shape used nowhere else — in the instance list, the profile header and the idle "Minecraft is running" screen. It sends the same stop the profile header always could, sets the phase to `stopping`, and returns to `running` only if the stop did not reach the process, so a second press cannot address a process that is already going away.
- **What the toggles can reach.** New `crates/twilight-core/src/linux_gaming.rs` reads the machine once (PATH for `mangohud`/`gamemoderun`, the libraries distributions install GLFW into, `/sys/module/nvidia`, `WAYLAND_DISPLAY`) and resolves one `Plan` per launch: wrapper order, environment, JVM arguments, and one line per toggle that was applied, could not be, or was overridden. Settings → LINUX shows the same facts before a launch.
- **MangoHud.** The `MANGOHUD=1` route the roadmap wanted is a Vulkan-layer switch, and Minecraft is an OpenGL program, so it cannot draw the overlay: the wrapper stays the only route, and a missing `mangohud` is named instead of silently skipped.
- **Native Wayland GLFW.** Was one JVM argument that pointed at a bare name, which resolves to the X11 build LWJGL already ships. It now needs a Wayland session, LWJGL 3 (1.13+, snapshots included) and a real Wayland-capable `libglfw` on the machine; each missing condition gets its own sentence.
- **GPU switches.** With both on, the loaded driver decides: the NVIDIA variables when `/sys/module/nvidia` exists, `DRI_PRIME=1` otherwise. Either way the log says which one was applied, and an NVIDIA switch with no NVIDIA driver is named.

## 1.6.1

The museum's rows are a tested contract now, not copy that happens to render.

- **Acceptance matrix.** `crates/twilight-core/src/world_museum/acceptance.rs` builds ten fixture worlds — a rich legacy save, the modern dimension layout, a nether-only world, a recovered `level.dat_old`, a bare world, two players, a window too wide to draw, a hardcore world with no game type, and a backup of the rich one — and asserts every fact row and every line below the grid, in the order the component draws them. `docs/museum-acceptance.md` is the same matrix as a table, with the rule for changing a row.
- **A backup draws the same museum as the world it came from.** The fixture asserts rows, text and icon are equal, so the ZIP path cannot drift away from the folder path.
- **Singular counts.** `1 chunk · 1 region` instead of `1 chunks · 1 regions`, and `1 of 1 chunk coloured.` The matrix would otherwise have frozen the bad English as expected output.
- **The entry rows stay in the browser test.** `Edition`/`Last modified` and `Kind`/`Backed up` belong to the list the museum was opened from, so `tests/museum_smoke.py` asserts them, that neither entry shows the other's rows, and that the retired narration does not come back.

## 1.6.0

The 1.5 museum line lands as one release. The surface window now works on worlds that moved their overworld, and the museum stops narrating itself.

- **Modern overworld layout.** Newer worlds keep the overworld at `dimensions/minecraft/overworld/region` instead of a top-level `region` folder. Surface sampling only ever captured a folder literally called `region`, so those worlds reported that no chunk could be coloured. The capture now keeps the nearest regions of every dimension and selects the overworld explicitly (`region` first, then the modern path), and backup scanning accepts the deeper path instead of ignoring it.
- **Less text.** Provenance moved out of paragraphs and into the fact grid as a `Read from` row; the chunk map is a totals line (`2,196 chunks · 6 regions`); the surface is `N of M chunks coloured`; a missing map or missing colours is one short sentence; and the closing "Twilight reads this world without changing it" is gone, because the header already says Read-only.
- **Dimension names.** Grids for the modern layout are labelled Overworld, Nether and The End rather than showing a path, and custom dimensions drop the `dimensions/<namespace>/` prefix.
- No duplicate `Minecraft version` row when the edition line already names that version.

## 1.5.8

Markers, so the coloured window says where things are as well as what the ground looks like. Every point comes from the save; Twilight names nothing itself.

- **Spawn and player.** `level.dat` already gave the museum the spawn; it now also reads `Data.Player.Pos`, when the save records one. Both are listed with their block coordinates and drawn on the window.
- **Structures.** Each sampled chunk is parsed once for colour and once for its `structures.starts`, in both layouts the game has used: the 1.18+ compound keyed by name, and the 1.13-1.17 list of entries carrying their own `id`. That yields names like `minecraft:village` at the chunk the world recorded, so a marker is a fact rather than a classifier.
- **Inside the window or beside it.** A marker is drawn only when its chunk falls inside the coloured window; otherwise it stays in the list with its coordinates, because a point off the map is still a fact.
- Bounded: at most 64 structure markers per window, and the list names eight before counting the rest.
- A position that is not a real number, or a `Pos` list of the wrong shape, is not reported — no marker rather than a wrong one. Markers are cached with the window; spawn and player are read from `level.dat` on every open, so they never go stale.

## 1.5.7

Tiles and cache. The coloured window is now captured from the same read the counts come from, read out of backup ZIPs as well as save folders, and recorded so the next open does not inflate a single chunk.

- **One capture, two views.** The counting pass keeps the 4 KiB location table of the nine regions nearest the world's origin; the surface window is sampled from those exact tables. The grid and the window can no longer describe different moments of a world that is being played, which was the one deferred finding from 1.5.6.
- **Backup colours.** A backup stores the same `region/*.mca` entries, so `backup_chunks` now reads the nine nearest out of the archive (16 MiB per region, 64 MiB per pass) and samples them from memory. A Saves museum shows a coloured window too, and the chunks it could not read are named in a warning rather than narrowing the map silently.
- **Cache.** `cache/world-museum/<fingerprint>.json`, under the launcher's own root, holds the window keyed by the source and by each region file's name, length and modification time. A matching fingerprint skips sampling entirely; any touched region file misses the cache. Nothing is ever written into a world or a backup — the world stays exactly as the game left it.
- **Absence explains itself.** No readable region files now says so, and a map whose chunks cannot be coloured says that instead of looking half-drawn.
- `SurfaceWindow` is plain serializable JSON, so the cache can be inspected or deleted by hand; a version field means a future change to sampling ignores old entries instead of serving them.

## 1.5.6

The uNmINeD slice: real surface colours instead of a presence map. Still read-only, still no block-entity or entity data, and still nothing guessed.

- New `crates/twilight-core/src/world_museum/nbt_tree.rs`: a bounded NBT reader for chunk payloads — 48 levels of nesting, 1 MiB byte arrays, 1,048,576 collection entries, 64 KiB strings. It builds a tree, unlike the `level.dat` reader that only keeps the fields the museum shows.
- New `crates/twilight-core/src/world_museum/surface.rs`: reads region headers, inflates the chunks (gzip, zlib or stored; 4 MiB cap), and finds the topmost non-air block of all 256 columns from `sections[].block_states.palette` plus its packed `data`, including the one-entry palette that stores no data at all.
- Every chunk becomes one colour: the average of its columns, shaded lighter high up and darker deep down. Sure **bounded**: the 9 regions nearest the world's origin, at most 32 chunks each, 64 sections, 4,096 palette entries.
- Colours come from Twilight's own palette — forty named blocks plus rules for leaves, logs, terracotta, concrete, wool, ores, water and lava — and anything unrecognised is drawn neutral grey rather than invented. The note under the map says the palette is Twilight's and the blocks are the world's.
- A chunk that cannot be inflated, or that uses a compression or layout Twilight does not read (LZ4, or a pre-1.13 chunk), is counted in one warning instead of leaving a silent hole; the window also states how many of the available chunks it coloured.
- The museum draws the coloured window as a chunk grid above the existing region grid, so coverage and colour sit side by side.
- Read from the world folder in this release; a backup still shows the presence map, and reading surface colours out of a ZIP arrives with the tiles/cache slice.

## 1.5.5

One release for the two slices that follow the totals: **advancements** and the **chunk map**. Folding them here keeps the roadmap's original numbering, so the next release is 1.5.6 (uNmINeD) as planned.

- New `crates/twilight-core/src/world_museum/advancements.rs`: reads the single `advancements/<player>.json` (4 MiB cap, 20,000-entry cap) and counts what the file records — entries flagged `done: true` are completed, every entry carrying criteria or a done flag is recorded. The `DataVersion` key is not progress. Twilight does not download the game's advancement list, so the museum says "N of M recorded" and never a fraction of the whole game.
- New `crates/twilight-core/src/world_museum/chunks.rs`: a map built from **region headers only**. A region file starts with a 4 KiB location table where a zero entry means the chunk was never written, so the table alone says where a world has been without reading a single block. The museum draws one square per region, darker where more of its 1024 chunks were written, and reports the generated-chunk and region totals. Block colours are the uNmINeD slice, not this one.
- Caps: 2,048 regions per world (8 MiB of header reads), counted while scanning so an enormous world is refused early; a region file shorter than its header, or a ZIP entry that is not one, is named in a warning instead of being drawn.
- Dimensions stay apart: `region`, `DIM-1/region`, `DIM1/region` and `dimensions/<namespace>/<path>/region` are read as separate maps, so the nether cannot be drawn on top of the overworld or counted into its total.
- A location entry only counts when its sector pointer is past the header and its length is non-zero, so a damaged table cannot inflate the totals; region names must be exactly `r.<x>.<z>.mca`.
- ZIP entries are read by index and de-duplicated by region, so a backup that lists the same path twice counts it once.
- Grids wider than 64 × 64 regions show the totals and say the map is too wide to draw, rather than pretending to be complete at a postage-stamp size.
- New `crates/twilight-core/src/world_museum/single_file.rs`: the `stats` and `advancements` folders now share one picker, so both follow the same rules — a linked folder or file is not this world's own record, more than one player file means no single set is shown, and an unreadable folder is reported instead of looking empty.
- The museum adds an Advancements row and the chunk map below the statistics, and names `advancements/<player>.json` next to the statistics line.
- Rust tests: completed versus recorded counts, the `DataVersion` exclusion, a non-object document, an oversized file, the two-player refusal, an absent folder, occupied-chunk counting and bounds, region-name parsing, a broken region file, and both new facts coming out of a real backup ZIP.

## 1.5.4

- The two statistics totals that the file also breaks down by entry now show their five busiest entries: **Most mined** from `minecraft:mined` (or `stat.mineBlock.<block>` in the older flat layout) and **Most killed** from `minecraft:killed` (or `stat.killEntity.<mob>`).
- Ordering is by recorded count, ties by identifier, so the same file always reads the same. Entries recorded as zero, negative or absent are left out rather than padding the list, and only five are shown — the rest are still recorded, just not displayed.
- Identifiers are printed as the file words them, minus the `minecraft:` namespace: `stone`, `oak_log`, `diamond_ore`. No translation table, no renamed blocks, nothing invented. The older layout's `Zombie` stays `Zombie`.
- Both lists are compact, two columns, and only appear when the file actually lists entries; a world with totals but no per-entry map shows neither.
- Caps unchanged: the 4 MiB file cap still bounds the work, and a per-entry map over 100,000 entries still yields no total and no breakdown instead of a truncated one.
- Rust tests: busiest blocks with a tie, the older `stat.killEntity.*` layout, and entries without a usable count being dropped. The world facts test now also covers a mined map.

## 1.5.3

- Fixed: the World Museum often seemed not to open at all. Only the world's name text was the control, so a click on the icon, the `Modified …` line or the space beside them did nothing, and the name itself was disabled while the profile was running or the world list was still loading.
- The whole row body now opens the museum on both entry points. The name stays the accessible control and keeps the heading semantics; the row is a pointer shortcut to the same action, and it ignores clicks on Save, Delete and Restore.
- Opening no longer waits on the lock that guards saving and deleting: reading a world needs no lock, the reader already copes with a file the game is rewriting (falling back to `level.dat_old` with a warning), and `world_museum_world_cmd` still reports "profile is in use" when it has to.
- Backups behave the same: the whole row opens the museum and it no longer waits for a restore or delete to finish.
- `tests/museum_smoke.py` now clicks the row body on both entry points instead of only the name, so this cannot regress silently.

## 1.5.2

- New `crates/twilight-core/src/world_museum/stats.rs`: reads the single `stats/<player>.json` a world keeps beside its level data (4 MiB cap, parsed with the same bounded JSON reader the launcher already uses) and reports play time in ticks, deaths, centimetres walked, blocks mined, mob kills and jumps.
- Blocks mined are the sum of the recorded per-block counts: the `minecraft:mined` map in current files, or `stat.mineBlock.<block>` keys in the older flat layout. The older layout's `stat.playOneMinute`, `stat.deaths`, `stat.walkOneCm`, `stat.mobKills` and `stat.jump` are understood too.
- Only recorded values are shown. A missing total is left out, a negative or non-numeric one is ignored, and nothing is rounded up to look better.
- No guessing between players: if the folder or the backup holds statistics for more than one player, the museum shows no totals and says how many it found. A `minecraft:mined` map with more than 100,000 entries is likewise not counted instead of truncated, and says so.
- Backups read the `stats/<player>.json` entry straight out of the ZIP with the same cap and the same rules.
- The museum adds Play time, Deaths, Distance walked, Blocks mined, Mobs killed and Jumps, plus a line naming the file they came from. Formatting is locale-independent: `3d 4h`, `1,234`, `1.2 km`.
- Read-only as before: nothing is written, and the seed, chunk data and player inventories are not read.

## 1.5.1

- New `crates/twilight-core/src/world_museum/`: a bounded NBT reader for `level.dat` (`nbt.rs`) and the facts it feeds (`mod.rs`). Only `Data`-level fields are recorded — `LevelName`, `Version/Name`, `GameType`, `hardcore`, `SpawnX/Y/Z`, `Icon` — while every other tag is read and discarded. The seed is deliberately not read.
- Limits: 8 MiB compressed and inflated, 64 levels of nesting, 1,048,576 entries per list, 1 MiB per string, 128 KiB per icon. A truncated, oversized or non-compound file is an error, never a partial guess.
- Recovery: when `level.dat` is missing or unreadable, the older `level.dat_old` copy is read and the answer says so (`read_from`, `recovered`, plus a warning naming the original failure). If neither reads, the error names both reasons.
- Provenance: every answer states which file it came from; the museum prints it next to the facts.
- IPC: `world_museum_world_cmd` / `world_museum_backup_cmd` (`profile_id` + `world`, or the backup id), read-only, no storage lock needed because nothing is written.
- Backups: `level.dat` (or `level.dat_old`) and `icon.png` are read straight out of the ZIP with the same caps, so a backup finally shows the world's own icon.
- The museum adds Minecraft version, level name when it differs from the folder, game mode with Hardcore, and the spawn point; the icon falls back from the save folder to the one recorded in `level.dat`.
- Browser preview returns no facts at all (there is no NBT reader there) and the museum shows nothing extra rather than inventing values.
- Rust tests cover: recorded fields, partial spawn data, corrupt/truncated trees, non-compound roots, 66-level nesting, oversized files, fallback to `level.dat_old` with both failure reasons, path traversal, a real backup ZIP, and a missing backup.

## 1.5.0

- New `src/components/world-museum/WorldMuseum.tsx` renders one world read-only: name, icon when the save has one, source (`Instance world · <profile>` or `Backup · <profile>`), the recorded date, and the edition for instance worlds only — a backup's ZIP metadata does not record which edition produced it, so no edition is claimed for a backup. It focuses `Back` on open, closes on `Escape`, and hands focus back to the row that opened it.
- Exactly two entry points, no new button or screen: the row body of a Java world in an instance's Worlds tab (`ProfileWorlds`) and the row body of a backup in `SavesView`. Row actions (Save/Delete/Restore) are unchanged siblings of that body.
- Rust Edition profiles (`profile.horizon`) keep a plain, non-clickable row: the museum is Minecraft Java only.
- `MuseumPlaceholder` and both “Coming soon” rows were deleted.
- `tests/museum_smoke.py` drives both entry points, the Back/Escape behaviour and focus return in the preview build, and runs in the Linux CI job.
- Not in this release, on purpose: backup icons and world metadata read from `level.dat` (bounded NBT arrives in 1.5.1), statistics, advancements, map and timeline. Nothing is fabricated to fill those panels.

## 1.4.9

- `HorizonPanel` tags each run with a token and tracks in-flight work, so a setup check started by a tab switch can no longer clear the busy state or overwrite the result of an install that is still queued. The setup check also skips while an operation is running.
- `SettingsView` reloads `listPortableJavas()` after a failed portable Java install, so a partial download no longer leaves the runtime list stale.

## 1.4.8

- Rust Edition’s Content view shows mod type, version, source, status and file details. Enable, disable and confirmed uninstall actions use Horizon’s instance commands and refresh the installed list.

## 1.4.7

- Desktop builds now verify that Cargo resolves GLib to the reviewed [GTK 3 backport](https://github.com/gtk-rs/gtk-rs-core/commit/ea720152f28e293ef4362ee844ee5cc499f32d2a) of [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html). This revision already fixes the iterator while retaining the 0.18.5 version required by the GTK 3 dependency chain.

## 1.4.6

- Rust Edition reads project icons, categories and GitHub stars from Horizon’s local registry index after checking its size and SHA-256 digest.
- Content previews the local mod manifest while Horizon refreshes installed status. Add Content displays search results before checking installations and updates.
- The mod browser now has compact rows, a responsive details panel, and sorting and category filters for the current results. Recent lists and update checks are reused within the current profile.

## 1.4.5

- Winter snow builds up in three overlapping layers with uneven ridges. Their outlines use the daily weather seed and follow the existing plough cycle.

## 1.4.4

- Rust Edition now checks which native mods are enabled before asking for build permission. Disabled mods no longer trigger a build.
- If Horizon returns a regular release after a native mod build, Twilight stops and explains the problem.

## 1.4.3

- Rust Edition settings show the release saved for each profile, even after refreshing the catalogue.
- Play reuses the installed release and restores a missing installation by its exact tag.

## 1.4.2

- Add a “Coming soon” placeholder for World Museum in the Worlds tab and Saves page.

## 1.4.1

- Give each seasonal sweeper a distinct body, wheels or tracks, and a hinged cleaning tool.
- Replace waving with a tool lift on hover. Keep the existing collision and repair animations.
- Test all four tools lifting and lowering in the weather smoke test.

## 1.4.0

- Simulate petal and leaf collisions in a bounded ground strip, with a shallow parabolic profile ahead of the brush.
- Render a low wave, ripples and spray in front of the rain squeegee. Keep the existing winter snowplough.
- Drive the ground effects from the robot animation so they follow the same sweep, collision and repair timing. Respect reduced motion, window visibility and game mode.
- Pause collision checks for settled foliage and share in-flight skin head renders.
- Restore the previous theme after removing a custom image and preserve account switch feedback when the picker closes.
- Match server shutdown messages more precisely so chat cannot end a playtime session early.

## 1.3.9

- Use sidebar navigation for Rust Edition Content and Add Content.
- Check Horizon project IDs and available updates for mods, resource packs and shaders. Refresh the catalogue after installation or update.
- Track newly installed data pack filenames per profile and world. Horizon does not report updates for world data packs.
- Allow 15 minutes for data pack downloads, recover interrupted install records and stop automatic update checks after a service failure.

## 1.3.8

- Group accent colour, backgrounds and all six seasonal controls under Settings → Appearance. Restore keyboard focus when returning to Settings.
- Add confirmation before deleting a single backup from Saves. Validate the archive ID on desktop and lock the backup list during deletion in the browser preview.
- Suppress the embedded browser context menu across the launcher.
- Cover settings persistence, cancellation, deletion, restoration of a remaining copy and context menu suppression in regression tests.

## 1.3.7

- Lock the preview backup list during each read and prepend, after compression.
- Serialize preview state writes across tabs so stale snapshots cannot restore deleted accounts.
- Scroll the highlighted command into view when the list changes and ignore hover changes caused by scrolling under a stationary pointer.
- Commit offline account creation to memory only after the state file is saved.
- Reject stale account selection and removal in the preview before writing browser storage.
- Use getRandomValues for preview UUIDs when plain HTTP lacks randomUUID, including library locks and undo notifications.

## 1.3.6

- Name the destination of a Rust Edition session from Horizon's own `latest.log` and the save the
  game touched, so menu-launched worlds and servers reach Jump back in and Statistics.
- A world found after periodic checkpoints replaces the unidentified placeholder instead of being
  appended, keeping the whole session on the world that was played.
- Resolve the saves folder once per launch, prefer a folder that holds worlds, and never read
  another profile's worlds from `horizon-runtime/shared`.
- Run the "All Worlds" datapack sync before the Horizon launch path returns.
- `transfer_worlds` follows `saves_dir`, so version switches carry Rust Edition worlds.
- Attribute playtime only to a save touched during the session, and replay only a `latest.log`
  written during it; attribution failures are reported instead of dropped.
- Refuse a world whose `datapacks` folder resolves outside the world.
- Serialize library shelf edits across tabs when Web Locks are unavailable, and pause animations
  while the window is hidden.
- Commit a profile deletion to the library before its instance folder is removed, and answer
  refused session lookups with real reason phrases.
- Verify the portable JRE archive against its published checksum and unpack it through a temporary
  directory, and replace a corrupt Mojang download instead of failing the launch.
- Verify the authlib-injector digest, install it atomically, and bound vanilla file preparation.
- Stream SHA-1 while hashing, validate library artifact paths, and fix the asset hash slice and its
  path-escape check.
- Bound file-explorer uploads (base64 ceiling) and archive extraction by entry count, expanded size
  and per-entry copy length; keep the copy non-destructive with `entry.take(size + 1)`.
- Keep ` (restored)` on a restored world folder and fall back to `World` when the sanitised name is
  empty.
- Fix the profile workspace: one RAM write per slider drag, keep the chosen release selectable,
  shrink banners to 1600 px, and clamp the palette highlight.
- Clamp `-Xms` to the allocated maximum, apply the window launch action once per start, and only
  proxy the session lookups the game actually makes.
- Ask before removing an account, treat a release note with a missing section as empty, and return
  to the selected theme when a custom background is removed.
- Share one storage lock between the preview state and the VFS, never run a storage task without the
  lock, and surface a failed profile icon save.
- Give a browser opener that exits non-zero a grace period before reporting it, and reap the opener.
- Remove the unused `Profile::total_playtime_secs`; playtime comes from the activity history.

## 1.3.5

- Version bump.

## 1.3.4

- Added a Seasonal background, a 144 px cottage and trees for all four seasons.
- Added weather accumulation, an interactive sweeper and six saved appearance switches.

## 1.3.3

### Added
- Seasonal weather layer on Home, the start screen and the sign-in screen. Each effect is a port of a published CSS animation: jquery-sakura by Timo Schäfer (MIT) for spring petals, the "make it rain" pen for summer rain, and the falling-leaves pen for autumn; winter snow is generated per day from a seeded RNG.
- Seasons are derived from the local month and the user's IANA time zone, so the southern hemisphere gets the same effects six months out of phase.

### Changed
- Weather particles now keep their own layout maths: rain tracks are sized to the weather layer instead of the viewport, so drops reach the bottom of the window on long pages.
- Reduced-motion users still get no particles at all; the layer remains `aria-hidden` and ignores pointer events.
- Sign-in and Offline buttons share one height scale.

### Removed
- The light theme, along with its palette, palette entries and background buttons. State files that still contain `"theme": "light"` deserialize to `dark` through a serde alias, so existing installs load without a migration step.

## 1.2.6 (unreleased)

### Fixed
- Downloaded Minecraft cape textures now use large portrait previews in the Wardrobe, and the equipped cape is labeled.

## 1.2.5

### Added
- Settings offers uninstall options to retain launcher data or delete it along with saved sign-ins.

### Fixed
- Cape texture URLs from Mojang are normalized to HTTPS before caching in the local Wardrobe.
- Uninstall is blocked while a game, sign-in, account, profile/file, Wardrobe, or update operation is active.
- Hardened uninstall safety checks, keychain cleanup rollback, and Windows uninstall script handling.
- Improved keyboard focus handling in the uninstall dialog.

## 1.2.4

### Added
- Microsoft cape artwork is saved to the local Wardrobe for manual use on offline accounts.

### Fixed
- Offline cape and skin launches always use TwilightLauncher’s embedded Yggdrasil server.
- Fixed striped rendering of saved profile banners on Home.

## 1.2.3

### Changed
- The previous AppImage restore action appears in Settings only when a backup is available; clicking it revalidates the backup.
- Release notes are available from Settings instead of the navigation sidebar.

## 1.2.2

### Added
- Home profile cards show saved banners, Minecraft versions and loaders.
- Minecraft crashes open a dialog with a downloadable log, the profile log folder, and backend-generated possible causes.

### Changed
- Existing profile settings show the current loader without allowing the loader family to be switched.
- Profile logs no longer contain the manual Crash Analyzer; analysis runs automatically when a launch fails.

### Fixed
- Restored older Globe, Mountain and Pickaxe profile icons; imported and Modrinth-created profiles use valid built-in artwork.
- Corrected the Fabric and Quilt launcher icon masks.

## 1.2.0

### Added
- Added built-in profile icon choices and recognizable launcher icons from the SVG collection.

## 1.1.9

### Added
- Wardrobe shows a "Reconnect account" button when Minecraft or Horizon needs the account signed in again.
- Ctrl+K offers Dark, Light and OLED theme commands; Toggle Theme cycles through all three.
- Microsoft tokens of Java-only accounts are stored in the system keychain (Secret Service on Linux, Credential Manager on Windows) instead of `state.json`. Existing tokens move there at startup. Without a keychain they stay in `state.json`, and a locked or missing keychain entry reports `keychain_unavailable` or `sign_in_required`.

### Changed
- Account and wardrobe commands return `{ code, message }` errors (`sign_in_required`, `retry`, `session_rejected`, `rate_limited`, `forbidden`, `timeout`, `offline`, ...), so the UI acts on the code instead of the wording.
- Opening the wardrobe reuses the saved skin when Minecraft's texture URL is unchanged instead of downloading and re-importing it.
- Motion follows the review-animations bar: the command palette opens instantly; modals use a 200 ms no-bounce ease-out from 0.96; presses scale to 0.97; sliding indicators have a subtle spring; hover effects apply only to real pointers; shared CSS easing is `cubic-bezier(0.23, 1, 0.32, 1)`; the Modrinth profile list no longer uses `transition-all`.
- Account and wardrobe commands moved from `src-tauri/src/lib.rs` into `accounts.rs` and `wardrobe.rs`.

### Fixed
- World saves check the result of writing their metadata comment.
- Pack downloads no longer use the deprecated `AtomicU64::fetch_update`.
- Playtime tracking no longer panics if its visit list or activity folder is ever missing.
- Back buttons, search fields, version pickers, editors and the command palette have accessible names.
- Review fixes (Sourcery, CodeRabbit) for the keychain and errors:
  - Keychain writes, loads and deletions run under one lock and always use the current tokens, so an older write never replaces a newer sign-in; removing an account mid-write still deletes its entry.
  - A rotated Microsoft refresh token is saved before the Minecraft exchange that can fail.
  - A sign-in that neither the keychain nor `state.json` could store fails instead of reporting success; a keychain save whose settings update failed is reported as a notice.
  - Failed keychain deletions are recorded in `keychain-cleanup` and retried at startup; an invalidated sign-in is never loaded back.
  - Startup migration no longer holds the account lock and stops after the first keychain timeout.
  - Windows: tokens are written as a new generation of pieces and published by one head entry, so an interrupted write keeps the previous token; tokens over 64 pieces fall back to `state.json`; at most one Credential Manager call runs at a time.
  - Skin sync is attempted for keychain-backed accounts even before their tokens are loaded.
  - The remaining account and wardrobe commands (offline account, switch, remove, rename, remove item) return `{ code, message }`.
  - Restoring the previous AppImage warns that Java-only accounts moved to the keychain must sign in again there.

## 1.1.8

### Added
- Wardrobe shows "Applying to Minecraft…" while a skin or cape change is in progress.

### Changed
- Linked (Horizon) accounts reuse their Java session in memory instead of asking Horizon for a forced renewal on every wardrobe open, change, and Java launch. Measured on a live linked account: the Horizon session call took 6.5 s cold and 6.0 s warm; a Minecraft profile request with the reused token took 0.3–0.7 s.
- A Mojang 401 on a reused session fetches one fresh Horizon session and retries once.
- Wardrobe errors distinguish a required Horizon sign-in, missing Java ownership, a temporary Horizon renewal failure, a Horizon helper failure, and Minecraft HTTP failures (401, 429, 400, timeout, offline).
- Official cape states are updated locally after equipping or hiding a cape, so the equipped marker stays correct until the next refresh.

### Fixed
- A temporary Horizon renewal failure after a skin or cape change was reported as "Sign in again in Twilight Accounts", which made the linked session look invalid.
- Review fixes (Sourcery, CodeRabbit): Horizon helper stderr is never shown in errors; unknown Horizon sign-in states are no longer reported as "retry"; a 401 renews only a reused token and always evicts the rejected one (never a newer session); 403 has its own message; every session stage is timed, including reuse and "not reusable"; a rejected session-file entry is removed without touching its target; the cape selection is saved before it is shown; "Applying to Minecraft…" is tracked per account.

## 1.1.7

### Added
- Profile icons: choose a built-in icon or upload an image when creating a profile, and change it in Profile Settings → Profile icon.
- Backgrounds: Dark, Light, OLED (pure black), and Custom with image upload and blur. A thin top line follows the accent color.

### Changed
- Clicking a recent profile card on Home opens that profile's Content tab; Play still launches directly.
- Official cape thumbnails crop the texture to the cape's back panel and outline the equipped cape.
