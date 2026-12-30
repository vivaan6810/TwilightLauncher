use std::io::Write;
use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::java_manager::{ensure_portable_java, required_java_major_for_mc};
use crate::loaders::{prepare_isolated_loader, resolve_and_auto_update_loader_version};
use crate::models::{Account, AccountType, LauncherSettings, Profile};
use crate::modrinth::sync_global_datapacks_to_worlds;
use crate::mojang::prepare_shared_vanilla_engine;
use crate::paths::LauncherPaths;
use crate::yggdrasil_local::{
    ensure_authlib_injector_jar, fetch_remote_textures, spawn_local_yggdrasil_skin_server,
    RemoteTextures,
};

pub async fn launch_destination<F, L, B>(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    settings: &LauncherSettings,
    profile: &mut Profile,
    account: Option<&Account>,
    world: Option<&str>,
    server: Option<&str>,
    stop: tokio::sync::oneshot::Receiver<()>,
    before_spawn: B,
    mut on_progress: F,
    on_log_line: L,
) -> Result<Option<i32>>
where
    F: FnMut(String, f32) + Send,
    L: Fn(String) + Send + Sync + 'static,
    B: FnOnce() -> Result<()> + Send,
{
    let profile_dir = paths.ensure_profile_layout(&profile.id)?;
    // The flag is canonical; sync the marker first so saves resolution
    // below already sees the shared folder for shared profiles.
    paths.sync_shared_marker(profile)?;
    let shared_game_dir = if profile.isolated_game_dir || profile.horizon {
        None
    } else {
        Some(paths.ensure_shared_layout()?)
    };
    let game_dir = shared_game_dir.clone().unwrap_or_else(|| profile_dir.clone());
    let saves = paths.checked_saves_dir(&profile.id);

    if let Some(world) = world {
        anyhow::ensure!(
            saves.as_ref().is_ok_and(|dir| crate::library::world_timestamp(dir, world).is_some()),
            "World is no longer available"
        );
    }

    if let Some(address) = server {
        anyhow::ensure!(world.is_none() && crate::recent::valid_address(address), "Invalid server address");
    }

    // 2. Sync global "All Worlds" datapacks into any newly created world folders.
    //    Both editions need it: a world created after the pack was staged — even
    //    one opened from Horizon's own menus — must still receive the pack.
    // A linked folder should not prevent launching the title screen or a server.
    if let Ok(saves) = saves {
        let _ = sync_global_datapacks_to_worlds(&profile_dir, &saves);
    }

    if profile.horizon {
        crate::horizon::ensure_helper(client, paths, &on_log_line).await?;
        let linked = account.filter(|account| account.id.starts_with(crate::horizon::LINKED_ACCOUNT_PREFIX));
        return crate::horizon::play_destination(paths, profile, world, server,
            linked.map(|account| account.uuid.as_str()), stop, on_progress, on_log_line).await;
    }
    let account = account.context("No active Minecraft account")?;

    // 3. Auto-update / resolve Mod Loader version if configured
    on_progress("Checking Mod Loader metadata...".to_string(), 0.12);
    let resolved_loader_ver = resolve_and_auto_update_loader_version(client, profile).await?;

    // 4. Verify Shared Pure Vanilla Engine (`shared/vanilla/` + `shared/assets/`) first
    // so we read Mojang's exact `javaVersion.majorVersion` (e.g. Java 25 for MC 26.x+)
    let (vanilla_detail, vanilla_cp) = prepare_shared_vanilla_engine(
        client,
        paths,
        &profile.mc_version,
        settings.concurrent_downloads,
        |done, total, label| {
            let pct = 0.15 + 0.55 * (done as f32 / total.max(1) as f32);
            on_progress(format!("Verifying {label} ({done}/{total})"), pct);
        },
    )
    .await?;

    if world.is_some() || server.is_some() {
        let flag = if server.is_some() { "--quickPlayMultiplayer" } else { "--quickPlaySingleplayer" };
        anyhow::ensure!(vanilla_detail.arguments.get("game").and_then(|a| a.as_array()).is_some_and(|args|
            args.iter().any(|arg| arg.get("value").is_some_and(|v| v.as_str() == Some(flag) ||
                v.as_array().is_some_and(|values| values.iter().any(|v| v.as_str() == Some(flag)))))),
            "This Minecraft version does not support direct launch. Open the profile and choose the destination in Minecraft.");
    }

    // 5. Ensure Automatic Portable Java Runtime matching Mojang's `javaVersion.majorVersion` (8 / 17 / 21 / 25+),
    // falling back to `required_java_major_for_mc` if an older metadata runtime (e.g. Java 16 on macOS/aarch64 for 1.17.1) is unavailable
    let fallback_java = required_java_major_for_mc(&profile.mc_version);
    let primary_java = vanilla_detail
        .java_version
        .as_ref()
        .map(|jv| jv.major_version)
        .unwrap_or(fallback_java);
    on_progress(
        format!("Verifying Portable OpenJDK {primary_java}..."),
        0.74,
    );
    let java_rt = match ensure_portable_java(client, paths, primary_java).await {
        Ok(rt) => rt,
        Err(_) if fallback_java != primary_java => {
            on_progress(
                format!("Falling back to Portable OpenJDK {fallback_java}..."),
                0.76,
            );
            ensure_portable_java(client, paths, fallback_java).await?
        }
        Err(err) => return Err(err),
    };

    // 6. Prepare Isolated Mod Loader JARs (`loaders/<loader>/...`)
    let mut main_class = vanilla_detail.main_class.clone();
    let mut full_classpath: Vec<PathBuf> = Vec::new();

    if let Some(ref lver) = resolved_loader_ver {
        on_progress(
            format!("Preparing {} {lver}...", profile.loader.as_str()),
            0.82,
        );
        if let Some((loader_main, loader_jars)) = prepare_isolated_loader(
            client,
            paths,
            profile.loader,
            &profile.mc_version,
            lver,
            settings.concurrent_downloads,
        )
        .await?
        {
            main_class = loader_main;
            full_classpath.extend(loader_jars);
        }
    }
    full_classpath.extend(vanilla_cp);

    let cp_sep = if cfg!(target_os = "windows") { ";" } else { ":" };
    let classpath_str = full_classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(cp_sep);

    // 7. Build JVM arguments and offline texture overrides
    let mut jvm_args: Vec<String> = Vec::new();
    // A profile below 512 MB (a modpack default, or an edited state file) made
    // `-Xmx0M`, which the JVM refuses to start with; nothing needs more than 64 GiB.
    let ram_mb = profile.allocated_ram_mb.clamp(512, 65_536);
    jvm_args.push(format!("-Xmx{ram_mb}M"));
    jvm_args.push(format!("-Xms{}M", ram_mb.min(512)));
    // LWJGL 2 (<= 1.12.2) looks for its natives on a library path, not the classpath.
    let natives = paths.shared_dir().join("natives").join(&profile.mc_version);
    if natives.is_dir() {
        jvm_args.push(format!("-Djava.library.path={}", natives.display()));
    }
    jvm_args.extend(settings.global_jvm_args.clone());
    jvm_args.extend(profile.custom_jvm_args.clone());

    if account.account_type == AccountType::Offline {
        if account.skin_sha256.is_some()
            || account.custom_cape_sha256.is_some()
            || account.external_yggdrasil_url.is_some()
        {
            on_progress("Starting local Yggdrasil skin/cape server...".to_string(), 0.90);
            let injector_jar = ensure_authlib_injector_jar(client, paths).await?;
            // Offline texture overrides are served by TwilightLauncher's local Yggdrasil
            // endpoint so the selected wardrobe cape is the profile texture used by the client.
            let ygg_url = spawn_local_yggdrasil_skin_server(
                paths.clone(),
                account.clone(),
                RemoteTextures::default(),
                client.clone(),
            )
            .await?;
            jvm_args.push(format!(
                "-javaagent:{}={}",
                injector_jar.display(),
                ygg_url
            ));
        }
    } else if account.custom_cape_sha256.is_some() {
        // A cape is not part of a Microsoft account's own profile, so the only way
        // it appears in-game is the same local endpoint an offline account uses.
        // The account's real skin and official cape are carried across, so nothing
        // about the account changes but the cape. Every step here is best effort:
        // a failure leaves the launch exactly as it would have been.
        on_progress(
            "Adding your custom cape to the game's profile...".to_string(),
            0.90,
        );
        let remote =
            fetch_remote_textures(client, &account.uuid, account.access_token.as_deref())
                .await
                .unwrap_or_default();
        if remote.skin.is_some() {
            let injected = match ensure_authlib_injector_jar(client, paths).await {
                Ok(injector_jar) => spawn_local_yggdrasil_skin_server(
                    paths.clone(),
                    account.clone(),
                    remote,
                    client.clone(),
                )
                .await
                .ok()
                .map(|ygg_url| {
                    format!("-javaagent:{}={}", injector_jar.display(), ygg_url)
                }),
                Err(_) => None,
            };
            match injected {
                Some(arg) => jvm_args.push(arg),
                None => on_progress(
                    "The custom cape could not be added this launch; the account's own cape is used."
                        .to_string(),
                    0.91,
                ),
            }
        } else {
            on_progress(
                "The custom cape was skipped: this account's skin could not be read.".to_string(),
                0.91,
            );
        }
    }

    // The Linux toggles are resolved once. What this machine offers decides what is
    // applied, and every toggle that cannot work says so in the log instead of
    // looking switched on.
    let gaming = if cfg!(target_os = "linux") {
        crate::linux_gaming::plan(
            &settings.linux_gaming,
            &crate::linux_gaming::Toolchain::detect(),
            &profile.mc_version,
        )
    } else {
        crate::linux_gaming::Plan::default()
    };
    jvm_args.extend(gaming.jvm_args.iter().cloned());

    let session = minecraft_session(&account.account_type, account.access_token.as_deref())?;
    let _bootstrap = prepare_entry_point(&mut jvm_args, classpath_str, session.is_some())?;
    jvm_args.push(main_class);

    // 8. Game Arguments
    let mut game_args = vec![
        "--username".to_string(),
        account.username.clone(),
        "--version".to_string(),
        profile.mc_version.clone(),
        "--gameDir".to_string(),
        game_dir.to_string_lossy().to_string(),
        "--assetsDir".to_string(),
        paths.shared_assets_dir().to_string_lossy().to_string(),
        "--assetIndex".to_string(),
        vanilla_detail.asset_index.id,
        "--uuid".to_string(),
        account.uuid.clone(),
        "--userType".to_string(),
        if account.account_type == AccountType::Microsoft {
            "msa".to_string()
        } else {
            "legacy".to_string()
        },
    ];

    if session.is_none() {
        game_args.extend(["--accessToken".into(), "0".into()]);
    }
    if let Some(world) = world {
        game_args.push(format!("--quickPlaySingleplayer={world}"));
    }
    if let Some(address) = server { game_args.push(format!("--quickPlayMultiplayer={address}")); }
    let enable_fullscreen = profile
        .fullscreen_override
        .unwrap_or(settings.auto_fullscreen);
    if enable_fullscreen {
        game_args.push("--fullscreen".to_string());
    }

    let mut combined_args = jvm_args;
    combined_args.extend(game_args);

    // 9. Apply Linux Gaming wrappers
    let mut program = java_rt.executable_path.clone();
    let mut final_args = combined_args;

    // Outermost first: `gamemoderun mangohud java …`.
    for wrapper in gaming.wrappers.iter().rev() {
        final_args.insert(0, program);
        program = wrapper.to_string_lossy().into_owned();
    }

    let mut cmd = Command::from(crate::platform::background_command(&program));
    #[cfg(unix)]
    cmd.process_group(0);
    if session.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    }
    cmd.args(&final_args)
        .current_dir(&game_dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    for (key, value) in &gaming.env {
        cmd.env(key, value);
    }
    for key in &gaming.unset {
        cmd.env_remove(key);
    }
    for note in &gaming.notes {
        on_log_line(note.clone());
    }

    // Shared profiles launch in the common game folder: mirror this
    // profile's content into it last, right before the process starts, so
    // the previous shared profile's mods/config cannot leak into this run.
    // Saves/screenshots/options the game writes stay in the shared folder.
    if shared_game_dir.is_some() {
        on_progress("Preparing shared game folder...".to_string(), 0.99);
        sync_shared_content(paths, profile)?;
    }

    before_spawn()?;
    let mut child = cmd
        .spawn()
        .map_err(|err| anyhow::anyhow!("Failed spawning game command `{program}`: {err}"))?;

    on_progress("Launching Minecraft...".to_string(), 1.0);
    let destination = world.map(|name| ("world", name))
        .or_else(|| server.map(|address| ("server", address)));
    track_game(paths, &profile.id, &mut child, stop, destination, GameOutput::Java(session), &on_log_line).await
}

fn minecraft_session<'a>(kind: &AccountType, token: Option<&'a str>) -> Result<Option<&'a str>> {
    if *kind == AccountType::Offline {
        return Ok(None);
    }
    let token = token.filter(|s| !s.is_empty() && *s != "0" && !s.starts_with("TWILIGHT_VAULTED_")
        && s.bytes().all(|b| b.is_ascii_graphic()))
        .context("Missing or invalid Minecraft session. Sign in again.")?;
    Ok(Some(token))
}

fn prepare_entry_point(args: &mut Vec<String>, cp: String, online: bool) -> Result<Option<tempfile::TempDir>> {
    args.push("-cp".into());
    if !online {
        args.push(cp);
        return Ok(None);
    }
    // Only public bytecode goes on disk. The loader's main class follows ours.
    let mut builder = tempfile::Builder::new();
    builder.prefix("twilight-session-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let dir = builder.tempdir()?;
    std::fs::write(dir.path().join("TwilightSession.class"),
        include_bytes!(concat!(env!("OUT_DIR"), "/TwilightSession.class")))?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    args.push(format!("{}{sep}{cp}", dir.path().display()));
    args.push("TwilightSession".into());
    Ok(Some(dir))
}

async fn send_session(mut input: tokio::process::ChildStdin, token: &str) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    input.write_all(token.as_bytes()).await?;
    input.write_all(b"\n").await
}

pub(crate) enum GameOutput<'a> {
    Java(Option<&'a str>),
    Horizon,
}

// Each pipe keeps its own position. A wrapped line may repeat a timestamp or
// log level before the next token fragment. The session is validated as ASCII.
struct SessionFilter<'a> {
    token: &'a str,
    matched: usize,
    pending: Option<String>,
    fragments: std::collections::HashSet<&'a [u8]>,
}

impl<'a> SessionFilter<'a> {
    // Also catch interior fragments when other output interrupts a wrapped token.
    const WINDOW: usize = 8;

    fn new(token: &'a str) -> Self {
        Self {
            token,
            matched: 0,
            pending: None,
            fragments: token.as_bytes().windows(Self::WINDOW).collect(),
        }
    }

    fn emit(&mut self, line: String, log: &impl Fn(String)) {
        let continuation = if self.matched == 0 {
            0
        } else {
            fragment_len(&line, &self.token[self.matched..])
        };
        if let Some(previous) = self.pending.take() {
            log(if continuation > 0 { "<REDACTED>".into() } else { previous });
        }
        if continuation > 0 {
            self.matched += continuation;
            if self.matched == self.token.len() {
                self.matched = 0;
            }
            log("<REDACTED>".into());
            return;
        }

        self.matched = fragment_len(&line, self.token);
        if self.matched == self.token.len() {
            self.matched = 0;
            log("<REDACTED>".into());
        } else if self.matched >= 4 || line.as_bytes().windows(Self::WINDOW).any(|w| self.fragments.contains(w)) {
            log("<REDACTED>".into());
        } else if self.matched > 0 {
            // Hold at most one ambiguous line, e.g. an ordinary word ending in "e".
            self.pending = Some(line);
        } else {
            log(line);
        }
    }
}

fn fragment_len(line: &str, expected: &str) -> usize {
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ']' | ')'));
    line.match_indices(&expected[..1]).map(|(pos, _)| {
        let tail = &line[pos..];
        let n = tail.bytes().zip(expected.bytes()).take_while(|(a,b)| a == b).count();
        if n == expected.len() || n == tail.len() || (n >= 4 && !tail.as_bytes()[n].is_ascii_alphanumeric()) {
            n
        } else {
            0
        }
    }).max().unwrap_or(0)
}

pub(crate) async fn track_game(
    paths: &LauncherPaths,
    profile_id: &str,
    child: &mut tokio::process::Child,
    stop: tokio::sync::oneshot::Receiver<()>,
    destination: Option<(&str, &str)>,
    output: GameOutput<'_>,
    on_log_line: &impl Fn(String),
) -> Result<Option<i32>> {
    let token = match output {
        GameOutput::Java(token) => token,
        GameOutput::Horizon => None,
    };
    let input = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let started = std::time::Instant::now();
    let wall_start = chrono::Utc::now().timestamp();
    let now = || wall_start + started.elapsed().as_secs() as i64;
    let activity = std::sync::Mutex::new({
        let mut session = crate::activity::Session::new(paths.root_path(), profile_id, now());
        // The launcher knows the world or server it is opening; a Rust Edition
        // session never prints a line `observe` could read.
        if let Some((kind, name)) = destination {
            let address = if kind == "server" { crate::recent::logged_address(name) } else { None };
            session.entered(kind, address.as_deref().unwrap_or(name), now());
        }
        session
    });
    let track_log = |line: String| {
        guarded("a log line", || lock_activity(&activity).observe(&line, now()));
        on_log_line(line);
    };
    let wait_game = async {
        let Some(token) = token else { return wait_for_game(child, stop).await.map_err(anyhow::Error::from) };
        let input = input.context("Missing Minecraft session pipe")?;
        let (sent, result) = tokio::join!(send_session(input, token), wait_for_game(child, stop));
        sent.context("Could not deliver the Minecraft session")?;
        result.map_err(anyhow::Error::from)
    };
    let wait = drain_pipes_with_exit(stdout, stderr, wait_game, POST_EXIT_PIPE_DRAIN_TIMEOUT, token, &track_log);
    tokio::pin!(wait);
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let status = loop {
        tokio::select! {
            result = &mut wait => break result,
            _ = timer.tick() => {
                let saved = guarded("a checkpoint", || lock_activity(&activity).checkpoint(now()));
                if let Some(Err(error)) = saved {
                    eprintln!("Could not save playtime: {error}");
                }
            },
        }
    };
    // A Rust Edition session streams Horizon's own output, not the game's, so the
    // worlds and servers the player picked inside the game's menus were never
    // recorded. The game still writes a Minecraft-format `latest.log`; replay it
    // before the final checkpoint. Then, if the session still has no destination
    // (no log, or a world chosen before the log began), attribute it to the world
    // whose save was actually touched.
    if matches!(output, GameOutput::Horizon) {
        if let Some(path) = game_log(paths, profile_id, wall_start) {
            replay_log(&path, wall_start, |line, at| {
                guarded("a replayed log line", || lock_activity(&activity).observe(line, at));
            });
        }
    }
    if let Err(error) = attribute_played_world(paths, profile_id, wall_start, &activity, now()) {
        // The playtime is already recorded; only the world name is missing. Say so
        // instead of leaving the session silently unattributed.
        let line = format!("Could not tell which world was played: {error}");
        eprintln!("{line}");
        on_log_line(line);
    }
    let saved = guarded("the final checkpoint", || lock_activity(&activity).checkpoint(now()));
    if let Some(Err(error)) = saved {
        eprintln!("Could not save final playtime: {error}");
    }
    Ok(status?.map(|exit| exit.code().unwrap_or(-1)))
}

/// Prepare the shared game folder for this profile's launch. First
/// harvest back anything the previous session created or changed in the
/// shared folder (new config files, replaced files, options written
/// in-game), so rebuilding the mirror cannot silently delete game-side
/// changes; then mirror this profile's content in (hardlinked where
/// possible, so in-place edits keep landing in the profile copy).
/// Saves, screenshots and logs are never touched: they belong to the
/// shared folder.
fn sync_shared_content(paths: &LauncherPaths, profile: &Profile) -> Result<()> {
    let instance_dir = paths.profile_dir(&profile.id)?;
    let game_dir = paths.shared_game_dir();
    // The manifest records which profile's session last populated the
    // shared folder and the stamp of every file mirroring placed there.
    // Anything that changed since belongs to that session: harvest it
    // back to its owner before rebuilding, so the next profile starts
    // clean without adopting (or deleting) the previous one's files.
    let previous = read_shared_manifest(&game_dir);
    let owner_dir = previous.as_ref()
        .and_then(|m| paths.profile_dir(&m.owner).ok());
    if let (Some(manifest), Some(owner_dir)) = (&previous, &owner_dir) {
        for name in SHARED_CONTENT_DIRS {
            harvest_shared_dir(&game_dir.join(name), owner_dir, manifest, name)
                .with_context(|| format!("Could not save back the shared {name} folder"))?;
        }
        let shared_options = game_dir.join("options.txt");
        if shared_options.is_file()
            && should_harvest(
                manifest.files.get("options.txt").copied(),
                file_stamp(&shared_options.symlink_metadata()?),
                owner_stamp(&owner_dir.join("options.txt")),
            ) {
            std::fs::copy(&shared_options, owner_dir.join("options.txt"))
                .context("Could not save options.txt from the shared game folder")?;
        }
    }
    for name in SHARED_CONTENT_DIRS {
        mirror_shared_dir(&instance_dir.join(name), &game_dir.join(name))
            .with_context(|| format!("Could not prepare the shared {name} folder"))?;
    }
    let own_options = instance_dir.join("options.txt");
    if own_options.is_file() {
        std::fs::copy(&own_options, game_dir.join("options.txt"))
            .context("Could not copy options.txt into the shared game folder")?;
    }
    write_shared_manifest(&game_dir, &profile.id)
        .context("Could not record the shared game folder state")?;
    Ok(())
}

const SHARED_CONTENT_DIRS: [&str; 7] = ["mods", "config", "resourcepacks", "shaderpacks", "defaultconfigs", "kubejs", "scripts"];
const SHARED_MANIFEST: &str = ".twilight-shared-manifest.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct SharedManifest {
    owner: String,
    /// "folder/relative/path" -> (len, modified secs, modified nanos) as
    /// mirroring left it.
    files: std::collections::HashMap<String, (u64, u64, u32)>,
}

fn file_stamp(meta: &std::fs::Metadata) -> (u64, u64, u32) {
    let (secs, nanos) = meta.modified().ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0));
    (meta.len(), secs, nanos)
}

/// Decide whether a session-changed shared file should be harvested
/// back over the owner's profile copy. The profile copy wins when it
/// moved after mirroring and is at least as new as the game copy (the
/// user edited it, or launch-time settings sync rewrote it), and a
/// profile-side deletion of a mirrored file is never undone.
fn should_harvest(
    manifest: Option<(u64, u64, u32)>,
    game: (u64, u64, u32),
    owner: Option<(u64, u64, u32)>,
) -> bool {
    if manifest == Some(game) {
        return false; // untouched by the session
    }
    match owner {
        None => manifest.is_none(),
        Some(owner) => manifest == Some(owner) || (owner.1, owner.2) < (game.1, game.2),
    }
}

fn owner_stamp(dest: &Path) -> Option<(u64, u64, u32)> {
    // Follow a supported file link: mirroring copies its contents into
    // the shared folder, so a linked profile file still counts as
    // present. A dangling link (or a link to a directory) does not.
    let meta = match dest.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => dest.metadata().ok()?,
        Ok(meta) => meta,
        Err(_) => return None,
    };
    if meta.is_file() { Some(file_stamp(&meta)) } else { None }
}

fn read_shared_manifest(game_dir: &Path) -> Option<SharedManifest> {
    let raw = std::fs::read_to_string(game_dir.join(SHARED_MANIFEST)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_shared_manifest(game_dir: &Path, owner: &str) -> Result<()> {
    let mut files = std::collections::HashMap::new();
    let mut record = |root: &Path, key_root: &str| -> Result<()> {
        if !root.is_dir() {
            return Ok(());
        }
        for entry in walkdir::WalkDir::new(root).follow_links(false) {
            let entry = entry?;
            let path = entry.path();
            let relative = path.strip_prefix(root)?;
            if relative.as_os_str().is_empty() {
                continue;
            }
            let meta = path.symlink_metadata()?;
            if !meta.is_file() {
                continue;
            }
            let key = format!("{key_root}/{}", relative.to_string_lossy().replace('\\', "/"));
            files.insert(key, file_stamp(&meta));
        }
        Ok(())
    };
    for name in SHARED_CONTENT_DIRS {
        record(&game_dir.join(name), name)?;
    }
    let options = game_dir.join("options.txt");
    if options.is_file() {
        files.insert("options.txt".to_owned(), file_stamp(&options.symlink_metadata()?));
    }
    let manifest = SharedManifest { owner: owner.to_owned(), files };
    let tmp = game_dir.join(format!(".twilight-shared-manifest.tmp-{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string(&manifest)?)?;
    std::fs::rename(&tmp, game_dir.join(SHARED_MANIFEST))?;
    Ok(())
}

/// Copy files the game created or replaced in the shared folder during
/// the manifest owner's session back into the owner's profile folder,
/// unless the profile copy is newer (see `should_harvest`). Files whose
/// stamp still matches the manifest were left untouched by the session
/// and already match the owner's copy. Harvested files are
/// written via a sibling temp file + rename so a crash mid-copy cannot
/// leave a torn profile file behind.
fn harvest_shared_dir(shared: &Path, instance: &Path, manifest: &SharedManifest, key_root: &str) -> Result<()> {
    if !shared.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(shared).follow_links(false) {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(shared)?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let dest = instance.join(key_root).join(relative);
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        let source = if meta.file_type().is_symlink() {
            let target = path.canonicalize()?;
            anyhow::ensure!(target.is_file(), "Linked folder in shared content: {}", path.display());
            target
        } else {
            anyhow::ensure!(meta.is_file(), "Special file in shared content: {}", path.display());
            path.to_path_buf()
        };
        let key = format!("{key_root}/{}", relative.to_string_lossy().replace('\\', "/"));
        if !should_harvest(manifest.files.get(&key).copied(), file_stamp(&meta), owner_stamp(&dest)) {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = dest.with_extension(format!("twilight-harvest-{}", std::process::id()));
        std::fs::copy(&source, &tmp)
            .with_context(|| format!("Could not save back {}", path.display()))?;
        std::fs::rename(&tmp, &dest)
            .with_context(|| format!("Could not save back {}", path.display()))?;
    }
    Ok(())
}

fn mirror_shared_dir(src: &Path, dst: &Path) -> Result<()> {
    match dst.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => remove_link_path(dst)?,
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(dst)?,
        Ok(_) => std::fs::remove_file(dst)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    std::fs::create_dir_all(dst)?;
    if !src.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(src).follow_links(false) {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(src)?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let dest = dst.join(relative);
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if meta.file_type().is_symlink() {
            // A linked file (e.g. a mod from a package cache) is copied as a
            // real file; a linked folder stays unsupported, as everywhere.
            let target = path.canonicalize()?;
            anyhow::ensure!(target.is_file(), "Linked folder in shared content: {}", path.display());
            std::fs::copy(&target, &dest)
                .with_context(|| format!("Could not copy {}", path.display()))?;
        } else {
            anyhow::ensure!(meta.is_file(), "Special file in shared content: {}", path.display());
            if std::fs::hard_link(path, &dest).is_err() {
                std::fs::copy(path, &dest)
                    .with_context(|| format!("Could not copy {}", path.display()))?;
            }
        }
    }
    Ok(())
}

fn remove_link_path(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))?;
    }
    #[cfg(not(windows))]
    {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// The game's own log for a profile: `latest.log` next to the saves in Horizon's
/// instance folder, or in the profile's `logs/` when the game home is the profile.
fn game_log(paths: &LauncherPaths, profile_id: &str, since: i64) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(saves) = paths.checked_saves_dir(profile_id) {
        if let Some(game_dir) = saves.parent() {
            candidates.push(game_dir.join("logs").join("latest.log"));
        }
    }
    if let Ok(home) = paths.profile_dir(profile_id) {
        candidates.push(home.join("logs").join("latest.log"));
    }
    // A log the previous run left behind is not this session's: replaying it would
    // report worlds and servers the player never opened now.
    candidates.into_iter().find(|path| written_since(path, since))
}

/// True when `path` was written at or after `since` (a unix second), so a stale
/// file from an earlier run cannot be mistaken for this session's.
fn written_since(path: &Path, since: i64) -> bool {
    path.is_file()
        && path
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|age| age.as_secs() as i64 >= since)
}

/// The second of a Minecraft log line, from its `[HH:MM:SS]` prefix.
fn line_second(line: &str) -> Option<i64> {
    let clock = line.strip_prefix('[')?.split_once(']')?.0;
    let mut parts = clock.split(':');
    let hour: i64 = parts.next()?.trim().parse().ok()?;
    let minute: i64 = parts.next()?.trim().parse().ok()?;
    let second: i64 = parts.next()?.trim().parse().ok()?;
    (hour < 24 && minute < 60 && second < 60).then_some(hour * 3600 + minute * 60 + second)
}

/// Replay a log the launcher could not read on stdout, using each line's own
/// clock so the visits keep their real length. Only the last 8 MiB are read, and
/// a line cut in half by that window is dropped.
fn replay_log(path: &Path, wall_start: i64, mut observe: impl FnMut(&str, i64)) {
    use chrono::{TimeZone, Timelike};
    use std::io::{Read, Seek, SeekFrom};
    const LIMIT: u64 = 8 << 20;
    let Ok(length) = std::fs::metadata(path).map(|meta| meta.len()) else { return };
    let Ok(mut file) = std::fs::File::open(path) else { return };
    let start = length.saturating_sub(LIMIT);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return;
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return;
    }
    let Some(local) = chrono::Local.timestamp_opt(wall_start, 0).single() else { return };
    let start_of_day = wall_start - i64::from(local.hour() * 3600 + local.minute() * 60 + local.second());
    let text = String::from_utf8_lossy(&bytes);
    let skip_partial_line = if start > 0 { 1 } else { 0 };
    for line in text.lines().skip(skip_partial_line) {
        let Some(second) = line_second(line) else { continue };
        let mut at = start_of_day + second;
        // The log can cross midnight; keep it within half a day of the session.
        if at < wall_start - 43_200 {
            at += 86_400;
        } else if at > wall_start + 43_200 {
            at -= 86_400;
        }
        observe(line, at);
    }
}

/// Runs one step of playtime tracking, and keeps the launch alive if it panics.
///
/// A panic inside the session would otherwise unwind through the launch task: the
/// checkpoints after it never run and the exit status never returns, which is how a
/// single bad log line used to cost a whole session. The panic is still reported by
/// the panic hook; what it must not do is take the exit code with it.
fn guarded<T>(step: &str, task: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)) {
        Ok(value) => Some(value),
        Err(_) => {
            let _ = writeln!(
                std::io::stderr(),
                "Playtime tracking skipped {step} after a panic; the session continues."
            );
            None
        }
    }
}

/// The playtime session, behind a lock that survives a panic.
///
/// If anything panics while holding this mutex, the mutex is poisoned and every
/// later `lock().unwrap()` panics as well. In this function that means the final
/// checkpoint never runs (the whole session's minutes are dropped) and the exit
/// status is never returned (the launcher never learns the game stopped). The
/// session is a plain value — a list of visits and a path — so it is still readable
/// and still worth finishing; losing a played session is worse than the panic that
/// came before it. The poisoning itself is worth knowing about, so it is said once.
fn lock_activity(
    activity: &std::sync::Mutex<crate::activity::Session>,
) -> std::sync::MutexGuard<'_, crate::activity::Session> {
    match activity.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            static REPORTED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !REPORTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                // `eprintln!` panics when stderr cannot be written, and this is the
                // one place that must not panic: the guard is still inside `poisoned`.
                let _ = writeln!(
                    std::io::stderr(),
                    "Playtime tracking recovered from an earlier panic and continues; \
                     the log lines that panicked may be missing from this session."
                );
            }
            poisoned.into_inner()
        }
    }
}

/// Name the world the player was in, from the save that was written during the
/// session. Used when nothing named the destination: a Rust Edition world opened
/// from Horizon's own title screen leaves no line the launcher can read, but the
/// game does save `level.dat`.
fn attribute_played_world(
    paths: &LauncherPaths,
    profile_id: &str,
    since: i64,
    activity: &std::sync::Mutex<crate::activity::Session>,
    now: i64,
) -> anyhow::Result<Option<String>> {
    let saves = paths.checked_saves_dir(profile_id)?;
    let entries = std::fs::read_dir(&saves).with_context(|| {
        format!("Could not read the worlds in {}", saves.display())
    })?;
    let mut newest: Option<(String, i64)> = None;
    for entry in entries.flatten() {
        if !entry.metadata().is_ok_and(|meta| crate::paths::is_plain_dir(&meta)) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else { continue };
        // Only a save the game touched *during* this session counts. A world
        // played yesterday — even one second before launch — did not gain this
        // playtime, so it must not take the session's minutes.
        let Ok(meta) = entry.path().join("level.dat").metadata() else { continue };
        let Ok(modified) = meta.modified() else { continue };
        let Ok(age) = modified.duration_since(std::time::UNIX_EPOCH) else { continue };
        let stamp = age.as_secs() as i64;
        if stamp < since {
            continue;
        }
        if newest.as_ref().is_none_or(|(_, best)| stamp > *best) {
            newest = Some((name, stamp));
        }
    }
    let Some((name, _)) = newest else { return Ok(None) };
    let mut session = lock_activity(activity);
    if !session.unidentified() {
        return Ok(None);
    }
    session.entered("world", &name, now);
    Ok(Some(name))
}

pub(crate) async fn wait_for_game(
    child: &mut tokio::process::Child,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    tokio::select! {
        biased;
        result = child.wait() => result.map(Some),
        Ok(()) = &mut stop => {
            if let Some(pid) = child.id() {
                // Give the JVM time to run its shutdown hooks before forcing exit.
                #[cfg(unix)]
                let mut request = {
                    let mut cmd = Command::new("/bin/kill");
                    cmd.args(["-TERM", "--", &format!("-{pid}")]);
                    cmd
                };
                #[cfg(windows)]
                let mut request = {
                    let mut cmd = Command::from(crate::platform::background_command("taskkill.exe"));
                    cmd.args(["/T", "/PID", &pid.to_string()]);
                    cmd
                };
                request.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
                let grace = async {
                    if request.status().await?.success() { child.wait().await?; }
                    Ok::<_, std::io::Error>(())
                };
                let _ = tokio::time::timeout(std::time::Duration::from_secs(15), grace).await;
            }
            if child.try_wait()?.is_none() { child.kill().await?; }
            Ok(None)
        }
    }
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn stop_reaps_only_the_selected_child_and_preserves_real_exit_codes() -> Result<()> {
    let mut selected = Command::new("sleep").arg("60").process_group(0).kill_on_drop(true).spawn()?;
    let mut other = Command::new("sleep").arg("60").process_group(0).kill_on_drop(true).spawn()?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    tx.send(()).unwrap();
    assert!(tokio::time::timeout(std::time::Duration::from_secs(5), wait_for_game(&mut selected, rx)).await??.is_none());
    assert!(selected.try_wait()?.is_some());
    assert!(other.try_wait()?.is_none());
    other.kill().await?;
    let mut crashed = Command::new("sh").args(["-c", "exit 7"]).spawn()?;
    let (_tx, rx) = tokio::sync::oneshot::channel();
    assert_eq!(wait_for_game(&mut crashed, rx).await?.and_then(|s| s.code()), Some(7));
    Ok(())
}

const MAX_LOG_LINE_BYTES: usize = 8192;
const POST_EXIT_PIPE_DRAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

pub(crate) async fn drain_pipes_with_exit<Out, Err, WaitFut, T>(
    stdout: Option<Out>,
    stderr: Option<Err>,
    wait_fut: WaitFut,
    drain_timeout: std::time::Duration,
    token: Option<&str>,
    on_log_line: &impl Fn(String),
) -> T
where
    Out: tokio::io::AsyncRead + Unpin,
    Err: tokio::io::AsyncRead + Unpin,
    WaitFut: std::future::Future<Output = T>,
{
    let drain = async {
        tokio::join!(
            stream_game_output(stdout, token, on_log_line),
            stream_game_output(stderr, token, on_log_line),
        );
    };
    tokio::pin!(drain);
    tokio::pin!(wait_fut);

    let mut drain_finished = false;
    let exit_out = tokio::select! {
        res = &mut wait_fut => res,
        () = &mut drain => {
            drain_finished = true;
            wait_fut.await
        }
    };

    if !drain_finished {
        let _ = tokio::time::timeout(drain_timeout, &mut drain).await;
    }
    exit_out
}

fn trailing_incomplete_utf8_len(buf: &[u8]) -> usize {
    let mut check = &buf[buf.len().saturating_sub(4)..];
    while let Err(err) = std::str::from_utf8(check) {
        match err.error_len() {
            None => return check.len() - err.valid_up_to(),
            Some(bad_len) => check = &check[err.valid_up_to() + bad_len..],
        }
    }
    0
}

async fn stream_game_output(
    stream: Option<impl tokio::io::AsyncRead + Unpin>,
    token: Option<&str>,
    log: &impl Fn(String),
) {
    let mut filter = token.map(SessionFilter::new);
    let mut on_line = |line: String| match filter.as_mut() {
        Some(filter) => filter.emit(line, log),
        None => log(line),
    };
    let Some(stream) = stream else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut bytes = Vec::with_capacity(1024);
    let mut skip_leading_lf = false;

    loop {
        let available = match reader.fill_buf().await {
            Ok(buf) if !buf.is_empty() => buf,
            _ => {
                if !bytes.is_empty() {
                    on_line(
                        String::from_utf8_lossy(&bytes)
                            .trim_end_matches(['\r', '\n'])
                            .to_owned(),
                    );
                }
                break;
            }
        };

        let mut start = 0;
        if skip_leading_lf {
            skip_leading_lf = false;
            if available[0] == b'\n' {
                start = 1;
            }
        }
        if start >= available.len() {
            let len = available.len();
            reader.consume(len);
            continue;
        }

        let slice = &available[start..];
        let room = MAX_LOG_LINE_BYTES - bytes.len();
        if let Some(nl_offset) = slice[..slice.len().min(room)]
            .iter()
            .position(|&b| b == b'\n')
        {
            bytes.extend_from_slice(&slice[..nl_offset]);
            reader.consume(start + nl_offset + 1);
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            on_line(String::from_utf8_lossy(&bytes).into_owned());
            bytes.clear();
        } else if slice.len() >= room {
            bytes.extend_from_slice(&slice[..room]);
            reader.consume(start + room);
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
                skip_leading_lf = true;
                on_line(String::from_utf8_lossy(&bytes).into_owned());
                bytes.clear();
            } else {
                let keep = trailing_incomplete_utf8_len(&bytes);
                let emit_len = bytes.len().saturating_sub(keep);
                if emit_len > 0 {
                    on_line(String::from_utf8_lossy(&bytes[..emit_len]).into_owned());
                    bytes.drain(..emit_len);
                }
            }
        } else {
            bytes.extend_from_slice(slice);
            let consumed = start + slice.len();
            reader.consume(consumed);
        }
    }
    if let Some(line) = filter.and_then(|f| f.pending) {
        log(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn shared_sync_mirrors_content_and_drops_the_previous_profile() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().join("launcher"))?;
        let alpha_dir = paths.ensure_profile_layout("alpha")?;
        let game = paths.shared_game_dir();
        std::fs::create_dir_all(alpha_dir.join("mods/sub"))?;
        std::fs::write(alpha_dir.join("mods/a.jar"), b"mod-a")?;
        std::fs::write(alpha_dir.join("mods/sub/b.jar"), b"mod-b")?;
        std::fs::create_dir_all(alpha_dir.join("config"))?;
        std::fs::write(alpha_dir.join("config/x.toml"), b"cfg")?;
        std::fs::write(alpha_dir.join("options.txt"), b"opts")?;
        std::fs::create_dir_all(alpha_dir.join("scripts"))?;
        std::fs::write(alpha_dir.join("scripts/s.py"), b"script")?;
        // Leftovers from before any manifest existed: nothing adopts them.
        std::fs::create_dir_all(game.join("mods"))?;
        std::fs::write(game.join("mods/stale.jar"), b"stale")?;
        std::fs::create_dir_all(game.join("saves/World"))?;
        std::fs::write(game.join("saves/World/level.dat"), b"world")?;

        let alpha = Profile { id: "alpha".into(), ..Default::default() };
        sync_shared_content(&paths, &alpha)?;

        assert_eq!(std::fs::read(game.join("mods/a.jar"))?, b"mod-a");
        assert_eq!(std::fs::read(game.join("mods/sub/b.jar"))?, b"mod-b");
        assert!(!game.join("mods/stale.jar").exists());
        assert_eq!(std::fs::read(game.join("config/x.toml"))?, b"cfg");
        assert_eq!(std::fs::read(game.join("options.txt"))?, b"opts");
        assert_eq!(std::fs::read(game.join("scripts/s.py"))?, b"script");
        // Saves belong to the shared folder and survive the mirror.
        assert_eq!(std::fs::read(game.join("saves/World/level.dat"))?, b"world");
        assert!(game.join(".twilight-shared-manifest.json").is_file(), "manifest written");

        // Alpha's session writes into the shared folder: a new config
        // file, a mod jar saved by replacement, and edited options.
        std::fs::write(game.join("config/generated.toml"), b"generated")?;
        let replacement = game.join("mods/a.jar.tmp");
        std::fs::write(&replacement, b"mod-a2")?;
        std::fs::rename(&replacement, game.join("mods/a.jar"))?;
        std::fs::write(game.join("options.txt"), b"opts-in-game")?;
        let replacement_b = game.join("mods/sub/b.jar.tmp");
        std::fs::write(&replacement_b, b"mod-b2")?;
        std::fs::rename(&replacement_b, game.join("mods/sub/b.jar"))?;
        // The profile copy moves after the session: a fresher options
        // edit must win over the game copy, and deleting the profile's
        // b.jar must not be undone by harvesting the session's edit.
        std::fs::write(alpha_dir.join("options.txt"), b"opts-profile-newer")?;
        std::fs::remove_file(alpha_dir.join("mods/sub/b.jar"))?;

        // Beta launches next: alpha's game-side changes harvest back to
        // alpha, and beta starts from its own content only.
        let beta_dir = paths.ensure_profile_layout("beta")?;
        std::fs::write(beta_dir.join("mods/beta.jar"), b"mod-beta")?;
        std::fs::write(beta_dir.join("options.txt"), b"beta-opts")?;
        let beta = Profile { id: "beta".into(), ..Default::default() };
        sync_shared_content(&paths, &beta)?;

        assert_eq!(std::fs::read(alpha_dir.join("config/generated.toml"))?, b"generated");
        assert_eq!(std::fs::read(alpha_dir.join("mods/a.jar"))?, b"mod-a2");
        assert_eq!(std::fs::read(alpha_dir.join("options.txt"))?, b"opts-profile-newer");
        assert!(!alpha_dir.join("mods/sub/b.jar").exists());
        assert!(!beta_dir.join("config/generated.toml").exists());
        assert!(!game.join("mods/a.jar").exists());
        assert_eq!(std::fs::read(game.join("mods/beta.jar"))?, b"mod-beta");
        assert_eq!(std::fs::read(game.join("options.txt"))?, b"beta-opts");

        // Alpha relaunches: its harvested files mirror back in.
        sync_shared_content(&paths, &alpha)?;
        assert_eq!(std::fs::read(game.join("config/generated.toml"))?, b"generated");
        assert_eq!(std::fs::read(game.join("mods/a.jar"))?, b"mod-a2");
        assert_eq!(std::fs::read(game.join("options.txt"))?, b"opts-profile-newer");
        assert!(!game.join("mods/sub/b.jar").exists());
        assert!(!game.join("mods/beta.jar").exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn shared_sync_harvests_changes_to_a_linked_profile_file() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().join("launcher"))?;
        let alpha_dir = paths.ensure_profile_layout("alpha")?;
        let game = paths.shared_game_dir();
        std::fs::create_dir_all(alpha_dir.join("config"))?;
        std::fs::write(alpha_dir.join("config/real.toml"), b"linked-old")?;
        std::os::unix::fs::symlink(
            alpha_dir.join("config/real.toml"),
            alpha_dir.join("config/linked.toml"),
        )?;

        let alpha = Profile { id: "alpha".into(), ..Default::default() };
        sync_shared_content(&paths, &alpha)?;

        // The session edits the shared copy of the linked file; the next
        // launch must harvest it back instead of treating the profile
        // link as a deletion and restoring the old contents.
        std::fs::write(game.join("config/linked.toml"), b"linked-newer")?;
        let beta = Profile { id: "beta".into(), ..Default::default() };
        sync_shared_content(&paths, &beta)?;

        assert_eq!(std::fs::read(alpha_dir.join("config/linked.toml"))?, b"linked-newer");
        Ok(())
    }

    #[test]
    fn offline_entry_point_does_not_use_a_stored_session() -> Result<()> {
        assert_eq!(minecraft_session(&AccountType::Offline, Some("ignored"))?, None);
        let mut args = Vec::new();
        assert!(prepare_entry_point(&mut args, "vanilla".into(), false)?.is_none());
        assert_eq!(args, ["-cp", "vanilla"]);
        Ok(())
    }

    #[test]
    fn online_launch_requires_a_session() {
        for token in [None, Some(""), Some("0"), Some("TWILIGHT_VAULTED_old"), Some("broken\ntoken")] {
            assert!(minecraft_session(&AccountType::Microsoft, token).is_err());
        }
    }

    #[tokio::test]
    async fn session_is_hidden_across_output_chunks() {
        let token = "a.fake.session.token.with.more.than.thirty.two.bytes";
        for split in 1..token.len() {
            let data = format!("{}{} suffix\nnormal output\n", "x".repeat(MAX_LOG_LINE_BYTES - split), token);
            let lines = Mutex::new(Vec::new());
            stream_game_output(Some(data.as_bytes()), Some(token), &|s| lines.lock().unwrap().push(s)).await;
            assert_eq!(lines.into_inner().unwrap(), ["<REDACTED>", "<REDACTED>", "normal output"]);
        }
    }

    #[tokio::test]
    async fn interrupted_output_hides_session_fragments_and_preserves_normal_lines() {
        let token = "eyJ1234567890.abcdefghijklm.nopqrstuvwxyz";
        let data = format!("eyJ1234567890.\nordinary line\n[worker] abcdefghijklm\n{token} {token}\ndone");
        let lines = Mutex::new(Vec::new());
        stream_game_output(Some(data.as_bytes()), Some(token), &|s| lines.lock().unwrap().push(s)).await;
        assert_eq!(lines.into_inner().unwrap(),
            ["<REDACTED>", "ordinary line", "<REDACTED>", "<REDACTED>", "done"]);
    }

    #[tokio::test]
    async fn minecraft_receives_the_session_without_exposing_it_in_java_arguments() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let source = fixture.path().join("TestLoader.java");
        std::fs::write(&source, r#"
            public class TestLoader {
                public static void main(String[] args) {
                    if (!java.util.Arrays.equals(args, new String[]{
                        "--username", "Test Player", "--accessToken", "fake.game.session"
                    })) throw new AssertionError("Wrong game arguments");
                    if (System.getProperty("sun.java.command").contains(args[3]))
                        throw new AssertionError("Session in process arguments");
                    System.out.println(args[3]);
                    System.out.println("normal output");
                    System.err.println("[worker] " + args[3].substring(0, 2));
                    System.err.println("[worker] " + args[3].substring(2, 7));
                    System.err.print("[worker] " + args[3].substring(7));
                }
            }"#)?;
        assert!(Command::new("java").args(["-m", "jdk.compiler/com.sun.tools.javac.Main", "-proc:none"])
            .arg(source).status().await?.success());
        let token = minecraft_session(&AccountType::Microsoft, Some("fake.game.session"))?.unwrap();
        let mut args = Vec::new();
        let _dir = prepare_entry_point(&mut args, fixture.path().display().to_string(), true)?;
        let mut child = Command::new("java").args(args).args(["TestLoader", "--username", "Test Player"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()).spawn()?;
        let paths = LauncherPaths::from_root(fixture.path().into())?;
        paths.ensure_profile_layout("demo")?;
        let (_tx, stop) = tokio::sync::oneshot::channel();
        let lines = Mutex::new(Vec::new());
        let status = track_game(&paths, "demo", &mut child, stop, None, GameOutput::Java(Some(token)),
            &|line| lines.lock().unwrap().push(line)).await?;
        assert_eq!(status, Some(0));
        let mut captured = lines.into_inner().unwrap();
        captured.sort();
        assert_eq!(captured, ["<REDACTED>", "<REDACTED>", "<REDACTED>", "<REDACTED>", "normal output"]);
        Ok(())
    }

    #[test]
    fn a_save_touched_before_the_session_is_not_attributed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let home = paths.ensure_profile_layout("demo")?;
        std::fs::create_dir_all(home.join("saves/Home"))?;
        std::fs::write(home.join("saves/Home/level.dat"), b"world")?;
        // The session starts later than the save: the player was in the menus,
        // and the old world must not inherit the time.
        let started = chrono::Utc::now().timestamp() + 600;
        let session = Mutex::new(crate::activity::Session::new(root.path(), "demo", started));
        assert_eq!(attribute_played_world(&paths, "demo", started, &session, started + 60)?, None);
        assert!(session.lock().unwrap().unidentified(), "the session stays unnamed");
        Ok(())
    }

    #[test]
    fn a_poisoned_playtime_lock_still_saves_the_session() -> Result<()> {
        let root = tempfile::tempdir()?;
        let activity = Mutex::new(crate::activity::Session::new(root.path(), "demo", 0));
        // Anything panicking while it holds the session poisons the mutex. Before
        // the guard above, the final checkpoint then panicked too and the session
        // died with it.
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = activity.lock().unwrap();
            panic!("a log line the parser did not survive");
        }));
        assert!(poisoned.is_err());
        assert!(activity.is_poisoned(), "the mutex is poisoned");

        lock_activity(&activity).checkpoint(600)?;
        let records = crate::activity::history(root.path())?;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].profile, "demo");
        assert_eq!(records[0].end - records[0].start, 600, "the minutes are kept: {records:?}");
        Ok(())
    }

    #[test]
    fn a_panicking_session_step_does_not_leave_the_launch() {
        // Nothing here is caught by the launch task: `guarded` is the only thing
        // between a parser panic and an exit code that never returns.
        assert_eq!(guarded("a test step", || 7), Some(7));
        assert!(guarded::<()>("a test step", || panic!("a session step panic")).is_none());
    }

    #[test]
    fn log_lines_carry_their_own_clock() {
        assert_eq!(line_second("[23:59:58] [Render thread/INFO]: x"), Some(86_398));
        assert_eq!(line_second("[00:00:00] [Server thread/INFO]: x"), Some(0));
        assert_eq!(line_second("no timestamp here"), None);
        assert_eq!(line_second("[25:00:00] x"), None);
    }

    #[test]
    fn a_world_opened_inside_the_game_is_named_from_its_save() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let home = paths.ensure_profile_layout("demo")?;
        std::fs::create_dir_all(home.join("saves/other"))?;
        let started = chrono::Utc::now().timestamp();
        // Written after the session began, so it is the world that was played.
        std::fs::create_dir_all(home.join("saves/Home"))?;
        std::fs::write(home.join("saves/Home/level.dat"), b"world")?;
        let session = Mutex::new(crate::activity::Session::new(root.path(), "demo", started));
        let named = attribute_played_world(&paths, "demo", started, &session, started + 60)?;
        assert_eq!(named.as_deref(), Some("Home"));
        let mut guard = session.lock().unwrap();
        guard.checkpoint(started + 60)?;
        drop(guard);
        let records = crate::activity::history(root.path())?;
        assert!(
            records.iter().any(|visit| visit.kind == "world"
                && visit.name == "Home"
                && visit.end - visit.start == 60),
            "the whole session belongs to the world it was played in: {records:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn streams_both_game_output_pipes_until_eof() -> Result<()> {
        let (stdout, mut out) = tokio::io::duplex(16);
        let (stderr, mut err) = tokio::io::duplex(16);
        let lines = Mutex::new(Vec::new());
        let collect = |line| lines.lock().unwrap().push(line);
        let ((), (), written) = tokio::join!(
            stream_game_output(Some(stdout), None, &collect),
            stream_game_output(Some(stderr), None, &collect),
            async move {
                out.write_all(b"stdout line exceeds pipe capacity\r\n").await?;
                err.write_all(b"stderr line with invalid byte \xff\nlast line").await
            },
        );
        written?;
        let lines = lines.into_inner().unwrap();
        assert!(lines.iter().any(|line| line == "stdout line exceeds pipe capacity"));
        assert!(lines.iter().any(|line| line == "stderr line with invalid byte \u{fffd}"));
        assert!(lines.iter().any(|line| line == "last line"));
        Ok(())
    }

    #[tokio::test]
    async fn bounds_unterminated_output_chunks_to_max_line_bytes() -> Result<()> {
        let (stdout, mut out) = tokio::io::duplex(256);
        let lines = Mutex::new(Vec::new());
        let collect = |line| lines.lock().unwrap().push(line);
        let payload = vec![b'x'; MAX_LOG_LINE_BYTES * 2 + 137];
        let ((), written) = tokio::join!(
            stream_game_output(Some(stdout), None, &collect),
            async move { out.write_all(&payload).await },
        );
        written?;
        let lines = lines.into_inner().unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].len(), MAX_LOG_LINE_BYTES);
        assert_eq!(lines[1].len(), MAX_LOG_LINE_BYTES);
        assert_eq!(lines[2].len(), 137);
        Ok(())
    }

    #[tokio::test]
    async fn preserves_multibyte_utf8_split_across_chunk_boundary() -> Result<()> {
        let (stdout, mut out) = tokio::io::duplex(256);
        let lines = Mutex::new(Vec::new());
        let collect = |line| lines.lock().unwrap().push(line);
        let mut payload = vec![b'a'; MAX_LOG_LINE_BYTES - 1];
        payload.extend_from_slice("é!\n".as_bytes());
        let ((), written) = tokio::join!(
            stream_game_output(Some(stdout), None, &collect),
            async move { out.write_all(&payload).await },
        );
        written?;
        let lines = lines.into_inner().unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].len(), MAX_LOG_LINE_BYTES - 1);
        assert_eq!(lines[1], "é!");
        Ok(())
    }

    #[tokio::test]
    async fn returns_promptly_when_inherited_pipe_remains_open_after_exit() -> Result<()> {
        let (stdout, mut lingering_writer) = tokio::io::duplex(128);
        let (stderr, mut err) = tokio::io::duplex(128);
        lingering_writer.write_all(b"started helper\n").await?;
        err.write_all(b"final stderr line\n").await?;
        drop(err);

        let lines = Mutex::new(Vec::new());
        let collect = |line| lines.lock().unwrap().push(line);
        let code = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            drain_pipes_with_exit(
                Some(stdout),
                Some(stderr),
                async {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    0i32
                },
                std::time::Duration::from_millis(60),
                None,
                &collect,
            ),
        )
        .await?;
        assert_eq!(code, 0);
        let captured = lines.into_inner().unwrap();
        assert!(captured.iter().any(|l| l == "started helper"));
        assert!(captured.iter().any(|l| l == "final stderr line"));
        drop(lingering_writer);
        Ok(())
    }
}
