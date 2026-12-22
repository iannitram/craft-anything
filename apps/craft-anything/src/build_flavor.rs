//! Build-time channel and `craft-nightly` profile specification for Craft Anything.

use craft_nightly::AppProfileSpec;
pub use craft_nightly::BuildFlavor;
use std::path::PathBuf;

pub const APP_ID: &str = "craft-anything";

pub const COMPILED: BuildFlavor = if cfg!(craft_anything_nightly_v1) { BuildFlavor::NightlyV1 } else { BuildFlavor::Stable };

pub fn profile_spec() -> AppProfileSpec {
    AppProfileSpec {
        app_id: APP_ID,
        display_name: "Craft Anything",
        stable_dir_names: &["craft-anything"],
        stable_package_id: "ai.storyteller.craft-anything",
        nightly_package_id: "ai.storyteller.craft-anything.nightly",
        profile_root_env: None,
        forbidden_env_vars: &["CRAFT_ANYTHING_CONFIG_DIR"],
        portable_markers: &["portable.txt"],
        folder_only_entries: &["logs", "engines"],
        extra_forbidden_roots: extra_forbidden_roots(),
    }
}

fn extra_forbidden_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut roots = Vec::new();
        for key in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                let path = PathBuf::from(base);
                if path.is_absolute() {
                    roots.push(path.join("ArtCraft").join("Craft Anything"));
                }
            }
        }
        roots
    }

    #[cfg(target_os = "linux")]
    {
        let mut roots: Vec<PathBuf> = ["/usr/bin/craft-anything", "/usr/local/bin/craft-anything", "/opt/craft-anything"].map(PathBuf::from).into();
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let path = PathBuf::from(home);
            if path.is_absolute() {
                roots.push(path.join(".var/app/ai.storyteller.craft-anything"));
            }
        }
        roots
    }

    #[cfg(target_os = "macos")]
    {
        let mut roots = vec![PathBuf::from("/Applications/Craft Anything.app")];
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let path = PathBuf::from(home);
            if path.is_absolute() {
                let library = path.join("Library");
                roots.push(library.join("Preferences/ai.storyteller.craft-anything.plist"));
                roots.push(library.join("Saved Application State/ai.storyteller.craft-anything.savedState"));
                roots.push(path.join("Applications/Craft Anything.app"));
            }
        }
        roots
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Vec::new()
    }
}

pub fn needs_native_error(flavor: BuildFlavor, desktop_session: bool) -> bool {
    desktop_session && flavor == BuildFlavor::NightlyV1
}

pub fn version(flavor: BuildFlavor, stable: &str) -> String {
    match flavor {
        BuildFlavor::Stable => stable.to_owned(),
        BuildFlavor::NightlyV1 => format!("{stable} (nightly-v1)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_nightly::{Profile, ProfileError, StartupOptions, canonical_profile_root, nightly_flatpak_id, parse_startup, validate_and_prepare_root};
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    fn absolute() -> &'static str {
        if cfg!(windows) { r"C:\NightlyData\profiles\craft-anything" } else { "/nightly-data/profiles/craft-anything" }
    }

    #[test]
    fn only_a_nightly_desktop_refusal_requests_a_native_dialog() {
        assert!(needs_native_error(BuildFlavor::NightlyV1, true));
        assert!(!needs_native_error(BuildFlavor::NightlyV1, false));
        assert!(!needs_native_error(BuildFlavor::Stable, true));
        assert!(!needs_native_error(BuildFlavor::Stable, false));
    }

    #[test]
    fn direct_nightly_launch_self_isolates_into_canonical_profile_root() {
        let spec = profile_spec();
        let expected_root = canonical_profile_root(APP_ID).unwrap();
        let launch = parse_startup(BuildFlavor::NightlyV1, &spec, args(&["sample.bin"]), &StartupOptions::new()).unwrap();
        assert_eq!(launch.profile, Profile::NightlyV1(expected_root));
        assert!(launch.profile.is_nightly());
        assert_eq!(launch.passthrough_args, args(&["sample.bin"]));
    }

    #[test]
    fn explicit_launcher_flags_override_canonical_root_and_strip_separator() {
        let spec = profile_spec();
        let argv = args(&["--launch-profile", "nightly-v1", "--profile-root", absolute(), "--", "--profile-root", "target with spaces.bin"]);
        let launch = parse_startup(BuildFlavor::NightlyV1, &spec, argv, &StartupOptions::new()).unwrap();
        assert_eq!(launch.profile, Profile::NightlyV1(PathBuf::from(absolute())));
        assert_eq!(launch.passthrough_args, args(&["--profile-root", "target with spaces.bin"]));
    }

    #[test]
    fn stable_build_keeps_stable_profile_and_rejects_nightly_flags() {
        let spec = profile_spec();
        let normal = parse_startup(BuildFlavor::Stable, &spec, args(&["sample.bin"]), &StartupOptions::new()).unwrap();
        assert_eq!(normal.profile, Profile::Stable);
        assert!(!normal.profile.is_nightly());
        assert_eq!(normal.passthrough_args, args(&["sample.bin"]));

        let nightly_flags = args(&["--launch-profile", "nightly-v1", "--profile-root", absolute(), "--"]);
        let err = parse_startup(BuildFlavor::Stable, &spec, nightly_flags, &StartupOptions::new());
        assert!(matches!(err, Err(ProfileError::NightlyFlagsInStableBuild)));
    }

    #[test]
    fn nightly_version_query_is_recognized_plain_and_via_launcher() {
        let spec = profile_spec();
        assert_eq!(version(BuildFlavor::Stable, "0.6.1"), "0.6.1");
        assert_eq!(version(BuildFlavor::NightlyV1, "0.6.1-nightly.20261128.1.1.gabcdef012345"), "0.6.1-nightly.20261128.1.1.gabcdef012345 (nightly-v1)");

        for argv in [
            args(&["--version"]),
            args(&["-V"]),
            args(&["--launch-profile", "nightly-v1", "--profile-root", absolute(), "--version"]),
            args(&["--profile-root", absolute(), "--launch-profile", "nightly-v1", "-V"]),
            args(&["--launch-profile", "nightly-v1", "--profile-root", absolute(), "--", "--version"]),
        ] {
            let launch = parse_startup(BuildFlavor::NightlyV1, &spec, argv.clone(), &StartupOptions::new()).unwrap();
            assert!(launch.is_version_query(), "{argv:?}");
        }

        let extra = parse_startup(BuildFlavor::NightlyV1, &spec, args(&["--version", "extra"]), &StartupOptions::new()).unwrap();
        assert!(!extra.is_version_query());
        let empty = parse_startup(BuildFlavor::NightlyV1, &spec, Vec::new(), &StartupOptions::new()).unwrap();
        assert!(!empty.is_version_query());
    }

    #[test]
    fn a_non_directory_profile_stops_startup_without_installing_a_profile() {
        let temp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap().join("ordinary-file");
        std::fs::write(&root, b"existing file").unwrap();
        let argv = craft_nightly::launch_arguments(&root, &[]);
        assert!(craft_nightly::current().is_none());
        let result = craft_nightly::prepare_launch(BuildFlavor::NightlyV1, &profile_spec(), argv, &StartupOptions::new());
        assert!(matches!(result, Err(ProfileError::NotADirectory(_))));
        assert!(craft_nightly::current().is_none());
        assert_eq!(std::fs::read(root).unwrap(), b"existing file");
    }

    #[test]
    fn profile_spec_preserves_craft_anything_fences() {
        let spec = profile_spec();
        assert_eq!(nightly_flatpak_id(spec.app_id), "ai.storyteller.craft_anything.nightly");
        assert!(spec.forbidden_env_vars.contains(&"CRAFT_ANYTHING_CONFIG_DIR"));
        assert!(spec.portable_markers.contains(&"portable.txt"));
        assert!(spec.stable_dir_names.contains(&"craft-anything"));

        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let private = root.join("nightly-profile");
        assert_eq!(validate_and_prepare_root(&private, &spec).unwrap(), private);

        for name in ["app.ron", "config.toml", "desktop.log", "starting"] {
            std::fs::write(private.join(name), b"saved profile data").unwrap();
        }
        for name in ["logs", "engines"] {
            std::fs::create_dir(private.join(name)).unwrap();
        }
        assert_eq!(validate_and_prepare_root(&private, &spec).unwrap(), private);
        for name in ["app.ron", "config.toml", "desktop.log", "starting"] {
            assert_eq!(std::fs::read(private.join(name)).unwrap(), b"saved profile data", "{name} changed when reopening");
        }

        for name in ["logs", "engines"] {
            let path = private.join(name);
            std::fs::remove_dir(&path).unwrap();
            std::fs::write(&path, b"not a directory").unwrap();
            assert!(matches!(validate_and_prepare_root(&private, &spec), Err(ProfileError::ExpectedDirectoryEntry(_))), "{name} must stay a directory");
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }
    }
}
