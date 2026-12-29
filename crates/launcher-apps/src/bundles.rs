//! The apps macOS keeps in bundles, folders named `….app`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use launcher_core::log;

use crate::{App, Source, distinguish};

/// Where a bundle keeps the apps it offers as its own, such as Xcode's Instruments.
const OFFERED: &str = "Contents/Applications";

pub struct Bundles;

impl Source for Bundles {
    fn folders() -> Vec<PathBuf> {
        if !cfg!(target_os = "macos") {
            return Vec::new();
        }
        let mut roots = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
            PathBuf::from("/System/Applications/Utilities"),
            // Keychain Access, Archive Utility and Directory Utility, among others.
            PathBuf::from("/System/Library/CoreServices/Applications"),
        ];
        if let Some(home) = std::env::home_dir() {
            roots.push(home.join("Applications"));
        }
        roots.iter().map(|root| resolve(root)).collect()
    }

    fn scan(folders: &[PathBuf], cancelled: &dyn Fn() -> bool) -> Option<Vec<App>> {
        let mut apps = Vec::new();
        for folder in folders {
            // One level of plain folders, for vendor folders such as `/Applications/Adobe …/`.
            collect_apps(folder, 1, &mut apps, cancelled)?;
        }
        Some(distinguish(apps))
    }

    fn subtitle(app: &App) -> String {
        app.path
            .parent()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default()
    }

    /// Apps write inside their own bundles (updates, caches), which changes nothing here, unless
    /// it's where they offer apps of their own.
    fn matters(path: &Path) -> bool {
        let Some(bundle) = path.ancestors().skip(1).find(|path| is_bundle(path)) else {
            return true;
        };
        let offered = bundle.join(OFFERED);
        path == offered || path.parent() == Some(&offered)
    }
}

/// Resolves symlinks in the part of `path` that exists, since watchers report resolved paths
/// (`/private/var/…` for `/var/…`) and events are matched against the roots by prefix.
pub fn resolve(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|ancestor| {
            let rest = path.strip_prefix(ancestor).ok()?;
            Some(fs::canonicalize(ancestor).ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "app")
}

/// Finder's name for the app: localized, and often not the bundle's file name ("Find My" for
/// `FindMy.app`). Info.plist names don't match Finder's either, so ask the system.
#[cfg(target_os = "macos")]
fn localized_name(path: &Path) -> Option<String> {
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    use objc2_core_foundation::{CFRetained, CFString, CFType, CFURL, kCFURLLocalizedNameKey};

    let url = CFURL::from_file_path(path)?;
    let mut name: *const CFType = ptr::null();
    // SAFETY: the key is CoreFoundation's own constant, and on success `name` holds a +1 retained
    // CFString, which `CFRetained::from_raw` takes ownership of.
    let found = unsafe {
        url.resource_property_for_key(
            kCFURLLocalizedNameKey,
            (&raw mut name).cast::<c_void>(),
            ptr::null_mut(),
        )
    };
    if !found {
        return None;
    }
    let name = unsafe { CFRetained::from_raw(NonNull::new(name.cast_mut())?) };
    let name = name.downcast::<CFString>().ok()?;
    // The name keeps `.app` when the user has chosen to show all extensions.
    let name = name.to_string();
    Some(name.strip_suffix(".app").map(str::to_owned).unwrap_or(name))
}

#[cfg(not(target_os = "macos"))]
fn localized_name(_path: &Path) -> Option<String> {
    None
}

fn collect_apps(
    folder: &Path,
    depth: usize,
    apps: &mut Vec<App>,
    cancelled: &dyn Fn() -> bool,
) -> Option<()> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(()),
        Err(error) => {
            log!("can't list {}: {error}", folder.display());
            return Some(());
        }
    };
    for entry in entries {
        if cancelled() {
            return None;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                log!("can't list {}: {error}", folder.display());
                continue;
            }
        };
        // Updaters stage hidden copies (`.Foo.app`) next to the real bundle.
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if is_bundle(&path)
            && let Some(name) = localized_name(&path)
                .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
        {
            let offered = path.join(OFFERED);
            apps.push(App { name, path });
            collect_apps(&offered, 0, apps, cancelled)?;
        } else if depth > 0 {
            collect_apps(&path, depth - 1, apps, cancelled)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn apps_take_finders_name() -> io::Result<()> {
        // Finder shows "Find My" or a translation, never the bundle's file name.
        let path = Path::new("/System/Applications/FindMy.app");
        let apps = scan_all(&[PathBuf::from("/System/Applications")])?;
        let name = apps
            .iter()
            .find(|app| app.path == path)
            .map(|app| &app.name);
        assert!(
            name.is_some_and(|name| name != "FindMy"),
            "FindMy.app scanned as {name:?}"
        );
        Ok(())
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn keychain_access_is_found() -> io::Result<()> {
        let path = Path::new("/System/Library/CoreServices/Applications/Keychain Access.app");
        let apps = scan_all(&Bundles::folders())?;
        assert!(apps.iter().any(|app| app.path == path));
        Ok(())
    }

    fn scan_all(roots: &[PathBuf]) -> io::Result<Vec<App>> {
        Bundles::scan(roots, &|| false)
            .ok_or_else(|| io::Error::other("a scan nothing cancelled stopped"))
    }

    #[test]
    fn scan_finds_bundles_one_folder_deep() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for folder in [
            "Safari.app/Contents/Helper.app",
            "Vendor/Tool.app",
            "Vendor/Deeper/Hidden.app",
            "Not An App",
            ".Safari Update.app",
        ] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        fs::write(root.path().join("notes.app"), "not a bundle")?;
        let names = |roots: &[PathBuf]| -> io::Result<Vec<String>> {
            Ok(scan_all(roots)?.into_iter().map(|app| app.name).collect())
        };
        let missing = root.path().join("missing");
        assert_eq!(
            names(&[root.path().to_path_buf(), missing])?,
            ["Safari", "Tool"]
        );
        // `/System/Applications/Utilities` is a root and inside one.
        let vendor = root.path().join("Vendor");
        assert_eq!(
            names(&[root.path().to_path_buf(), vendor])?,
            ["Hidden", "Safari", "Tool"]
        );
        assert_eq!(Bundles::scan(&[root.path().to_path_buf()], &|| true), None);
        Ok(())
    }

    #[test]
    fn apps_a_bundle_offers_are_found() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for folder in [
            "Xcode.app/Contents/Applications/Instruments.app",
            "Xcode.app/Contents/Library/Agent.app",
            "Vendor/Suite.app/Contents/Applications/Tool.app",
        ] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        let names: Vec<String> = scan_all(&[root.path().to_path_buf()])?
            .into_iter()
            .map(|app| app.name)
            .collect();
        assert_eq!(names, ["Instruments", "Suite", "Tool", "Xcode"]);
        Ok(())
    }

    #[test]
    fn ignores_changes_inside_bundles_but_for_apps_they_offer() {
        let changes = |path: &str| Bundles::matters(&Path::new("/Applications").join(path));
        assert!(changes("Safari.app"));
        assert!(changes("Vendor"));
        assert!(!changes("Safari.app/Contents/Info.plist"));
        assert!(changes("Xcode.app/Contents/Applications"));
        assert!(changes("Xcode.app/Contents/Applications/Instruments.app"));
        assert!(!changes(
            "Xcode.app/Contents/Applications/Instruments.app/Contents/Info.plist"
        ));
    }
}
