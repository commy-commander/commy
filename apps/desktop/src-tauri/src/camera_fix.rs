use std::path::{Path, PathBuf};

pub const PLUGIN_DIR: &str = "/usr/lib/commy/gstreamer-1.0";
pub const BETA_PLUGIN_DIR: &str = "/usr/lib/commy-beta/gstreamer-1.0";
pub const FLATPAK_PLUGIN_DIR: &str = "/app/lib/commy/gstreamer-1.0";
pub const PLUGIN_FILE: &str = "libgstcommycamerafix.so";
pub const TRACER: &str = "commycamerafix";

pub fn with_entry(existing: Option<&str>, entry: &str, separator: char) -> Option<String> {
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        None => Some(entry.to_string()),
        Some(current) if current.split(separator).any(|part| part.trim() == entry) => None,
        Some(current) => Some(format!("{current}{separator}{entry}")),
    }
}

pub fn plugin_path_var(versioned_is_set: bool) -> &'static str {
    if versioned_is_set {
        "GST_PLUGIN_PATH_1_0"
    } else {
        "GST_PLUGIN_PATH"
    }
}

fn add_to_var(name: &str, entry: &str, separator: char) {
    if let Some(value) = with_entry(std::env::var(name).ok().as_deref(), entry, separator) {
        std::env::set_var(name, value);
    }
}

pub fn plugin_dir(in_flatpak: bool, beta_app: bool) -> &'static str {
    match (in_flatpak, beta_app) {
        (true, _) => FLATPAK_PLUGIN_DIR,
        (false, true) => BETA_PLUGIN_DIR,
        (false, false) => PLUGIN_DIR,
    }
}

fn lib_folder(beta_app: bool) -> &'static str {
    if beta_app {
        "commy-beta"
    } else {
        "commy"
    }
}

pub fn beside_binary(exe: &Path, beta_app: bool) -> Option<PathBuf> {
    let prefix = exe.parent()?.parent()?;
    Some(prefix.join("lib").join(lib_folder(beta_app)).join("gstreamer-1.0"))
}

pub fn plugin_dirs(in_flatpak: bool, beta_app: bool, exe: Option<&Path>) -> Vec<PathBuf> {
    let installed = PathBuf::from(plugin_dir(in_flatpak, beta_app));
    if in_flatpak {
        return vec![installed];
    }
    let mut dirs: Vec<PathBuf> = exe.and_then(|exe| beside_binary(exe, beta_app)).into_iter().collect();
    if !dirs.contains(&installed) {
        dirs.push(installed);
    }
    dirs
}

pub fn first_with_plugin(dirs: Vec<PathBuf>, has_plugin: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    dirs.into_iter().find(|dir| has_plugin(&dir.join(PLUGIN_FILE)))
}

pub fn apply_before_any_window() {
    if std::env::var_os("APPIMAGE").is_some() {
        return;
    }
    let exe = std::env::current_exe().ok().map(|exe| exe.canonicalize().unwrap_or(exe));
    let dirs = plugin_dirs(crate::flatpak::inside(), crate::instance::BETA_APP, exe.as_deref());
    let Some(dir) = first_with_plugin(dirs, Path::is_file) else {
        return;
    };
    let path_var = plugin_path_var(std::env::var_os("GST_PLUGIN_PATH_1_0").is_some());
    add_to_var(path_var, &dir.to_string_lossy(), ':');
    add_to_var("GST_TRACERS", TRACER, ';');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flatpak_keeps_the_plugin_under_app() {
        assert_eq!(plugin_dir(true, false), "/app/lib/commy/gstreamer-1.0");
        assert_eq!(plugin_dir(false, false), "/usr/lib/commy/gstreamer-1.0");
        assert_eq!(plugin_dir(true, true), "/app/lib/commy/gstreamer-1.0");
        assert_eq!(plugin_dir(false, true), "/usr/lib/commy-beta/gstreamer-1.0", "the beta package keeps its own copy beside the stable one");
    }

    #[test]
    fn finds_the_plugin_beside_an_unpacked_package() {
        let exe = Path::new("/home/someone/apps/rc/deb/usr/bin/commy-beta");
        assert_eq!(
            beside_binary(exe, true).as_deref(),
            Some(Path::new("/home/someone/apps/rc/deb/usr/lib/commy-beta/gstreamer-1.0"))
        );
        let dirs = plugin_dirs(false, true, Some(exe));
        assert_eq!(dirs, vec![PathBuf::from("/home/someone/apps/rc/deb/usr/lib/commy-beta/gstreamer-1.0"), PathBuf::from(BETA_PLUGIN_DIR)]);
        let only_unpacked = |file: &Path| file.starts_with("/home/someone");
        assert_eq!(
            first_with_plugin(dirs, only_unpacked).as_deref(),
            Some(Path::new("/home/someone/apps/rc/deb/usr/lib/commy-beta/gstreamer-1.0"))
        );
    }

    #[test]
    fn an_installed_package_looks_in_one_place() {
        assert_eq!(plugin_dirs(false, false, Some(Path::new("/usr/bin/commy-desktop"))), vec![PathBuf::from(PLUGIN_DIR)]);
        assert_eq!(plugin_dirs(false, true, Some(Path::new("/usr/bin/commy-beta"))), vec![PathBuf::from(BETA_PLUGIN_DIR)]);
        assert_eq!(plugin_dirs(false, false, None), vec![PathBuf::from(PLUGIN_DIR)]);
    }

    #[test]
    fn the_flatpak_only_trusts_its_own_copy() {
        assert_eq!(plugin_dirs(true, true, Some(Path::new("/app/bin/commy-beta"))), vec![PathBuf::from(FLATPAK_PLUGIN_DIR)]);
    }

    #[test]
    fn skips_the_fix_when_no_copy_exists() {
        assert_eq!(first_with_plugin(plugin_dirs(false, true, Some(Path::new("/opt/x/bin/commy-beta"))), |_| false), None);
    }

    #[test]
    fn starts_an_empty_list() {
        assert_eq!(with_entry(None, TRACER, ';').as_deref(), Some(TRACER));
        assert_eq!(with_entry(Some("  "), TRACER, ';').as_deref(), Some(TRACER));
    }

    #[test]
    fn appends_to_what_the_person_set() {
        assert_eq!(
            with_entry(Some("latency(flags=pipeline)"), TRACER, ';').as_deref(),
            Some("latency(flags=pipeline);commycamerafix")
        );
        assert_eq!(
            with_entry(Some("/opt/gst"), PLUGIN_DIR, ':').as_deref(),
            Some("/opt/gst:/usr/lib/commy/gstreamer-1.0")
        );
    }

    #[test]
    fn leaves_a_list_that_already_has_it() {
        assert_eq!(with_entry(Some("leaks;commycamerafix"), TRACER, ';'), None);
        assert_eq!(with_entry(Some("/usr/lib/commy/gstreamer-1.0:/opt/gst"), PLUGIN_DIR, ':'), None);
    }

    #[test]
    fn follows_the_versioned_plugin_path_when_set() {
        assert_eq!(plugin_path_var(true), "GST_PLUGIN_PATH_1_0");
        assert_eq!(plugin_path_var(false), "GST_PLUGIN_PATH");
    }
}
