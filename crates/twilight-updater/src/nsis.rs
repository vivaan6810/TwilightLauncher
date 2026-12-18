use std::path::{Path, PathBuf};

pub fn uninstaller(exe: &Path) -> Option<PathBuf> {
    ["uninstall.exe", "unins000.exe"]
        .into_iter()
        .map(|name| exe.with_file_name(name))
        .find(|path| path.is_file())
}

pub fn installed(exe: &Path) -> bool {
    exe.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("twilight-launcher.exe"))
        && uninstaller(exe).is_some()
}
