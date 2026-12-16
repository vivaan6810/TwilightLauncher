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
                    .find(|file| file.is_file()),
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

/// What one launch will do with the toggles that are on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Wrapper commands to prefix, outermost first: `gamemoderun mangohud java`.
    pub wrappers: Vec<PathBuf>,
    /// Environment the game is started with.
    pub env: Vec<(&'static str, &'static str)>,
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
            Some(path) => plan.wrappers.push(path.clone()),
            None => plan.notes.push(
                "GameMode is on, but gamemoderun is not installed, so it was not applied.".into(),
            ),
        }
    }
    if settings.mangohud {
        match &tools.mangohud {
            // The wrapper preloads the OpenGL hook; `MANGOHUD=1` would only enable
            // the Vulkan layer, which an OpenGL game never asks for.
            Some(path) => plan.wrappers.push(path.clone()),
            None => plan.notes.push(
                "MangoHud is on, but mangohud is not installed, so no overlay will appear.".into(),
            ),
        }
    }

    if settings.wayland_native_glfw {
        if !tools.wayland_session {
            plan.notes
                .push("Native Wayland GLFW needs a Wayland session; this one is not Wayland.".into());
        } else if !uses_lwjgl3(mc_version) {
            plan.notes.push(format!(
                "Native Wayland GLFW needs 1.13 or newer; {mc_version} runs on LWJGL 2."
            ));
        } else if let Some(library) = &tools.wayland_glfw {
            plan.jvm_args.push(format!(
                "-Dorg.lwjgl.glfw.libname={}",
                library.display()
            ));
            plan.notes
                .push(format!("Wayland GLFW: {}.", library.display()));
        } else {
            plan.notes.push(
                "Native Wayland GLFW is on, but no Wayland-capable libglfw was found.".into(),
            );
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
            plan.env.push(("DRI_PRIME", "1"));
            plan.notes.push(
                "DRI_PRIME and NVIDIA Prime Offload are both on: no NVIDIA driver is loaded, so only DRI_PRIME=1 was applied.".into(),
            );
        }
        (true, false) => {
            plan.env.push(("DRI_PRIME", "1"));
            plan.notes.push("DRI_PRIME=1 applied.".into());
        }
        (false, true) => {
            nvidia_offload(&mut plan);
            if tools.nvidia_driver {
                plan.notes.push("NVIDIA Prime Offload applied.".into());
            } else {
                plan.notes
                    .push("NVIDIA Prime Offload is on, but no NVIDIA driver is loaded.".into());
            }
        }
        (false, false) => {}
    }

    plan
}

fn nvidia_offload(plan: &mut Plan) {
    plan.env.push(("__NV_PRIME_RENDER_OFFLOAD", "1"));
    plan.env.push(("__GLX_VENDOR_LIBRARY_NAME", "nvidia"));
}

/// The GLFW override is read by LWJGL 3, which arrived with 1.13. A version that
/// cannot be parsed is treated as modern rather than denied, because snapshots
/// are named like `24w14a`.
fn uses_lwjgl3(mc_version: &str) -> bool {
    let mut parts = mc_version.trim().split('.');
    let major = parts.next().and_then(|part| part.parse::<u32>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u32>().ok());
    match (major, minor) {
        (Some(major), Some(minor)) => (major, minor) >= (1, 13),
        _ => true,
    }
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
        assert!(plan.notes[2].contains("needs a Wayland session") || plan.notes[2].contains("libglfw"));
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
        assert!(old.notes[0].contains("1.13 or newer"), "{:?}", old.notes);

        let no_library = Toolchain {
            wayland_glfw: None,
            ..installed()
        };
        let missing = plan(&on, &no_library, "1.21.4");
        assert!(missing.jvm_args.is_empty());
        assert!(missing.notes[0].contains("no Wayland-capable libglfw"));
    }

    #[test]
    fn snapshots_are_treated_as_modern() {
        assert!(uses_lwjgl3("24w14a"));
        assert!(uses_lwjgl3("1.21.4"));
        assert!(!uses_lwjgl3("1.12.2"));
        assert!(!uses_lwjgl3("1.8.9"));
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
