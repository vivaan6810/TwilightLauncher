//! What the Linux gaming toggles can actually do on this machine.
//!
//! Every one of these toggles can quietly do nothing: MangoHud's `MANGOHUD=1`
//! only enables the Vulkan layer and Minecraft is an OpenGL program, the GLFW
//! override needs a Wayland build of GLFW that the distribution may not ship and
//! only exists on LWJGL 3, and the two GPU switches contradict each other when
//! both are on. So this module reads the machine once, resolves one [`Plan`] from
//! the settings, and says in words what it applied and what it could not.

use std::path::PathBuf;

use serde::Serialize;

use crate::models::LinuxGamingConfig;

/// Where the distributions put a Wayland-capable GLFW. A library the game finds on
/// its own is the X11 build LWJGL ships, so the path has to be named explicitly.
const GLFW_PATHS: &[&str] = &[
    "/usr/lib/x86_64-linux-gnu/libglfw.so.3",
    "/usr/lib/aarch64-linux-gnu/libglfw.so.3",
    "/usr/lib64/libglfw.so.3",
    "/usr/lib/libglfw.so.3",
    "/usr/local/lib/libglfw.so.3",
    "/usr/lib/x86_64-linux-gnu/libglfw.so",
    "/usr/lib64/libglfw.so",
    "/usr/lib/libglfw.so",
    "/usr/local/lib/libglfw.so",
];

/// What this machine offers the toggles.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Toolchain {
    /// `mangohud` on `PATH`, the only route that draws over an OpenGL game.
    pub mangohud: Option<PathBuf>,
    /// `gamemoderun` on `PATH`.
    pub gamemoderun: Option<PathBuf>,
    /// A Wayland-capable `libglfw` on this machine.
    pub wayland_glfw: Option<PathBuf>,
    /// The NVIDIA kernel driver is loaded, so the offload variables mean something.
    pub nvidia_driver: bool,
    /// This session is Wayland at all.
    pub wayland_session: bool,
}

impl Toolchain {
    /// Read the machine once, before a launch or when Settings opens.
    pub fn detect() -> Self {
        #[cfg(unix)]
        fn inspect() -> Toolchain {
            let path = std::env::var_os("PATH").unwrap_or_default();
            Toolchain {
                mangohud: executable_on_path("mangohud", &path),
                gamemoderun: executable_on_path("gamemoderun", &path),
                wayland_glfw: GLFW_PATHS
                    .iter()
                    .map(PathBuf::from)
                    .find(|file| file.is_file() && links_wayland(file)),
                nvidia_driver: std::path::Path::new("/sys/module/nvidia").exists(),
                wayland_session: std::env::var_os("WAYLAND_DISPLAY").is_some()
                    || std::env::var("XDG_SESSION_TYPE")
                        .is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland")),
            }
        }
        #[cfg(not(unix))]
        fn inspect() -> Toolchain {
            // The toggles only exist for Linux; everywhere else they are inert.
            Toolchain::default()
        }
        inspect()
    }
}

/// An executable of this name on `PATH`, skipping anything that is not absolute
/// or not executable, so a relative `PATH` entry cannot pick up a stray script.
#[cfg(unix)]
fn executable_on_path(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| {
            file.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// Whether a GLFW library was built against Wayland. An X11-only build sits at the
/// same path as a Wayland one, so the file has to be checked rather than assumed:
/// its dynamic dependencies are plain strings inside it, and a Wayland build
/// lists `libwayland-client`.
fn links_wayland(path: &std::path::Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| {
        bytes
            .windows(b"libwayland-client.so".len())
            .any(|window| window == b"libwayland-client.so")
    })
}

/// What one launch will do with the toggles that are on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Wrapper commands to prefix, outermost first: `gamemoderun mangohud java`.
    pub wrappers: Vec<PathBuf>,
    /// Environment the game is started with.
    pub env: Vec<(&'static str, &'static str)>,
    /// GPU variables the plan decided against, cleared so an inherited value
    /// cannot contradict the switch the player turned on.
    pub unset: Vec<&'static str>,
    /// JVM arguments the toggles need.
    pub jvm_args: Vec<String>,
    /// One line per toggle that was applied, could not be, or was overridden.
    pub notes: Vec<String>,
}

/// Resolve the settings against this machine for one Minecraft version.
pub fn plan(settings: &LinuxGamingConfig, tools: &Toolchain, mc_version: &str) -> Plan {
    let mut plan = Plan::default();

    if settings.feral_gamemode {
        match &tools.gamemoderun {
            Some(path) => {
                plan.wrappers.push(path.clone());
                plan.notes.push("GameMode applied.".into());
            }
            None => plan.notes.push(
                "GameMode is on, but gamemoderun is not installed, so it was not applied.".into(),
            ),
        }
    }
    if settings.mangohud {
        match &tools.mangohud {
            // The wrapper preloads the OpenGL hook; `MANGOHUD=1` would only enable
            // the Vulkan layer, which an OpenGL game never asks for.
            Some(path) => {
                plan.wrappers.push(path.clone());
                plan.notes.push("MangoHud applied.".into());
            }
            None => plan.notes.push(
                "MangoHud is on, but mangohud is not installed, so no overlay will appear.".into(),
            ),
        }
    }

    if settings.wayland_native_glfw {
        // Three separate things have to be true, and a player should learn all of
        // them at once instead of installing one, relaunching, and finding another.
        let mut blockers: Vec<String> = Vec::new();
        if !tools.wayland_session {
            blockers.push("this session is not Wayland".into());
        }
        if !uses_lwjgl3(mc_version) {
            blockers.push(format!("{mc_version} predates LWJGL 3"));
        }
        if tools.wayland_glfw.is_none() {
            blockers.push("no Wayland-capable libglfw was found".into());
        }
        match (&tools.wayland_glfw, blockers.is_empty()) {
            (Some(library), true) => {
                plan.jvm_args.push(format!(
                    "-Dorg.lwjgl.glfw.libname={}",
                    library.display()
                ));
                plan.notes
                    .push(format!("Wayland GLFW applied: {}.", library.display()));
            }
            _ => plan.notes.push(format!(
                "Native Wayland GLFW was not applied: {}.",
                blockers.join("; ")
            )),
        }
    }

    // The two GPU switches pick a GPU in different ways. When both are on, the
    // loaded driver decides, and the note says which one was used.
    match (
        settings.discrete_gpu_dri_prime,
        settings.nvidia_prime_offload,
    ) {
        (true, true) if tools.nvidia_driver => {
            nvidia_offload(&mut plan);
            plan.notes.push(
                "DRI_PRIME and NVIDIA Prime Offload are both on: the NVIDIA driver is loaded, so only the NVIDIA variables were applied.".into(),
            );
        }
        (true, true) => {
            dri_prime(&mut plan);
            plan.notes.push(
                "DRI_PRIME and NVIDIA Prime Offload are both on: no NVIDIA driver is loaded, so only DRI_PRIME=1 was applied.".into(),
            );
        }
        (true, false) => {
            dri_prime(&mut plan);
            plan.notes.push("DRI_PRIME=1 applied.".into());
        }
        // Without a loaded driver these variables force a GLX route that is not
        // there, so the launch goes out untouched and the note says why.
        (false, true) if tools.nvidia_driver => {
            nvidia_offload(&mut plan);
            plan.notes.push("NVIDIA Prime Offload applied.".into());
        }
        (false, true) => plan
            .notes
            .push("NVIDIA Prime Offload is on, but no NVIDIA driver is loaded, so nothing was set.".into()),
        (false, false) => {}
    }

    plan
}

fn nvidia_offload(plan: &mut Plan) {
    plan.env.push(("__NV_PRIME_RENDER_OFFLOAD", "1"));
    plan.env.push(("__GLX_VENDOR_LIBRARY_NAME", "nvidia"));
    plan.unset.push("DRI_PRIME");
}

fn dri_prime(plan: &mut Plan) {
    plan.env.push(("DRI_PRIME", "1"));
    plan.unset.push("__NV_PRIME_RENDER_OFFLOAD");
    plan.unset.push("__GLX_VENDOR_LIBRARY_NAME");
}

/// The GLFW override is read by LWJGL 3, which arrived with 1.13. Anything that is
/// not a dotted release is a snapshot, an alpha, a beta or a pre-release name, so
/// the snapshots are read by year and everything else is treated as older: an
/// override on a version that cannot use it is worse than no override.
fn uses_lwjgl3(mc_version: &str) -> bool {
    let version = mc_version.trim();
    let mut parts = version.split('.');
    let major = parts.next().and_then(|part| part.parse::<u32>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u32>().ok());
    if let (Some(major), Some(minor)) = (major, minor) {
        return (major, minor) >= (1, 13);
    }
    snapshot_year(version).is_some_and(|year| year >= 18)
}

/// `24w14a` is 2024, week 14, revision a. 1.13's snapshots began in 2017, but so
/// did 1.12's, so 2018 is the first year that is unambiguously LWJGL 3.
fn snapshot_year(version: &str) -> Option<u32> {
    let (year, rest) = version.split_once('w')?;
    let week = rest.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if week.is_empty() || !week.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year: u32 = year.parse().ok()?;
    (year >= 10).then_some(year)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(format!("/usr/bin/{name}"))
    }

    fn nothing() -> Toolchain {
        Toolchain::default()
    }

    fn installed() -> Toolchain {
        Toolchain {
            mangohud: Some(path("mangohud")),
            gamemoderun: Some(path("gamemoderun")),
            wayland_glfw: Some(PathBuf::from("/usr/lib/x86_64-linux-gnu/libglfw.so.3")),
            nvidia_driver: true,
            wayland_session: true,
        }
    }

    fn settings() -> LinuxGamingConfig {
        LinuxGamingConfig::default()
    }

    #[test]
    fn an_empty_machine_turns_every_toggle_into_one_line() {
        let settings = LinuxGamingConfig {
            mangohud: true,
            feral_gamemode: true,
            wayland_native_glfw: true,
            ..LinuxGamingConfig::default()
        };
        let plan = plan(&settings, &nothing(), "1.21.4");
        assert!(plan.wrappers.is_empty());
        assert!(plan.jvm_args.is_empty());
        assert_eq!(plan.notes.len(), 3, "{:?}", plan.notes);
        assert!(plan.notes[0].contains("gamemoderun is not installed"));
        assert!(plan.notes[1].contains("mangohud is not installed"));
        // Every missing Wayland condition is named at once, not one per launch.
        assert!(plan.notes[2].contains("not applied"), "{:?}", plan.notes[2]);
        assert!(plan.notes[2].contains("not Wayland"));
        assert!(plan.notes[2].contains("no Wayland-capable libglfw"));
    }

    #[test]
    fn both_wrappers_are_applied_game_mode_first() {
        let settings = LinuxGamingConfig {
            mangohud: true,
            feral_gamemode: true,
            ..LinuxGamingConfig::default()
        };
        let plan = plan(&settings, &installed(), "1.21.4");
        assert_eq!(
            plan.wrappers,
            vec![path("gamemoderun"), path("mangohud")],
            "gamemoderun runs the hud wrapper, not the other way round"
        );
    }

    #[test]
    fn wayland_needs_the_session_the_version_and_the_library() {
        let on = LinuxGamingConfig {
            wayland_native_glfw: true,
            ..LinuxGamingConfig::default()
        };
        let applied = plan(&on, &installed(), "1.21.4");
        assert_eq!(
            applied.jvm_args,
            vec!["-Dorg.lwjgl.glfw.libname=/usr/lib/x86_64-linux-gnu/libglfw.so.3"]
        );

        let x11 = Toolchain {
            wayland_session: false,
            ..installed()
        };
        assert!(plan(&on, &x11, "1.21.4").jvm_args.is_empty());

        let old = plan(&on, &installed(), "1.12.2");
        assert!(old.jvm_args.is_empty());
        assert!(old.notes[0].contains("predates LWJGL 3"), "{:?}", old.notes);

        let no_library = Toolchain {
            wayland_glfw: None,
            ..installed()
        };
        let missing = plan(&on, &no_library, "1.21.4");
        assert!(missing.jvm_args.is_empty());
        assert!(missing.notes[0].contains("no Wayland-capable libglfw"));
    }

    #[test]
    fn only_versions_with_lwjgl_3_take_the_override() {
        assert!(uses_lwjgl3("1.21.4"));
        assert!(uses_lwjgl3("24w14a"));
        assert!(uses_lwjgl3("18w01a"));
        assert!(!uses_lwjgl3("1.12.2"));
        assert!(!uses_lwjgl3("1.8.9"));
        // A 1.12-era snapshot and the alpha/beta names are not modern.
        assert!(!uses_lwjgl3("17w50a"));
        assert!(!uses_lwjgl3("a1.2.6"));
        assert!(!uses_lwjgl3("b1.7.3"));
    }

    #[test]
    fn a_glfw_build_is_checked_for_wayland() {
        let dir = tempfile::tempdir().unwrap();
        let x11 = dir.path().join("x11.so");
        std::fs::write(&x11, b"\x7fELF...libX11.so.6...").unwrap();
        assert!(!links_wayland(&x11));
        let wayland = dir.path().join("wayland.so");
        std::fs::write(&wayland, b"\x7fELF...libwayland-client.so.0...").unwrap();
        assert!(links_wayland(&wayland));
        assert!(!links_wayland(&dir.path().join("missing.so")));
    }

    #[test]
    fn one_gpu_switch_applies_and_says_so() {
        let dri = plan(
            &LinuxGamingConfig {
                discrete_gpu_dri_prime: true,
                ..LinuxGamingConfig::default()
            },
            &installed(),
            "1.21.4",
        );
        assert_eq!(dri.env, vec![("DRI_PRIME", "1")]);
        assert_eq!(dri.notes, vec!["DRI_PRIME=1 applied."]);
        // The other route's variables are cleared so an inherited value cannot
        // contradict the switch that is on.
        assert!(dri.unset.contains(&"__NV_PRIME_RENDER_OFFLOAD"));

        let nvidia = plan(
            &LinuxGamingConfig {
                nvidia_prime_offload: true,
                ..LinuxGamingConfig::default()
            },
            &installed(),
            "1.21.4",
        );
        assert_eq!(
            nvidia.env,
            vec![
                ("__NV_PRIME_RENDER_OFFLOAD", "1"),
                ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"),
            ]
        );
        assert_eq!(nvidia.notes, vec!["NVIDIA Prime Offload applied."]);
    }

    #[test]
    fn both_gpu_switches_resolve_to_the_loaded_driver() {
        let both = LinuxGamingConfig {
            discrete_gpu_dri_prime: true,
            nvidia_prime_offload: true,
            ..LinuxGamingConfig::default()
        };
        let nvidia = plan(&both, &installed(), "1.21.4");
        assert_eq!(nvidia.env.len(), 2);
        assert!(nvidia.notes[0].contains("only the NVIDIA variables"));

        let mesa = Toolchain {
            nvidia_driver: false,
            ..installed()
        };
        let dri = plan(&both, &mesa, "1.21.4");
        assert_eq!(dri.env, vec![("DRI_PRIME", "1")]);
        assert!(dri.notes[0].contains("only DRI_PRIME=1"));
    }

    #[test]
    fn offload_without_a_driver_is_named() {
        let plan = plan(
            &LinuxGamingConfig {
                nvidia_prime_offload: true,
                ..LinuxGamingConfig::default()
            },
            &nothing(),
            "1.21.4",
        );
        assert!(plan.notes[0].contains("no NVIDIA driver is loaded"));
        assert!(plan.env.is_empty(), "no variables are set without a driver: {:?}", plan.env);
    }

    #[test]
    fn nothing_ticked_means_no_plan_at_all() {
        let plan = plan(&settings(), &installed(), "1.21.4");
        assert_eq!(plan, Plan::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapper_must_be_an_executable_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let command = dir.path().join("gamemoderun");
        let path = dir.path().as_os_str();
        assert!(executable_on_path("gamemoderun", path).is_none());
        std::fs::write(&command, b"#!/bin/sh").unwrap();
        std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(executable_on_path("gamemoderun", path).is_none());
        std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(executable_on_path("gamemoderun", path), Some(command));
    }
}
