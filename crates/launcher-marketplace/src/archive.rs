//! Unpacks the archive the registry publishes of a plugin, which holds the files of its folder.

use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::{Archive, EntryType};

use crate::tree::LEFT_OUT;

const UNPACKED_LIMIT: u64 = 128 * 1024 * 1024;
const ENTRY_LIMIT: usize = 10_000;

/// Writes the files in `archive` to `destination`, which must not exist. Refuses links, and paths
/// that lead elsewhere.
pub fn extract(archive: &[u8], destination: &Path) -> Result<(), String> {
    let mut archive = Archive::new(GzDecoder::new(archive).take(UNPACKED_LIMIT));
    let broken = |error: io::Error| format!("can't unpack the archive: {error}");
    let mut entries = 0usize;
    for entry in archive.entries().map_err(broken)? {
        entries += 1;
        if entries > ENTRY_LIMIT {
            return Err(format!("the archive has more than {ENTRY_LIMIT} entries"));
        }
        let mut entry = entry.map_err(broken)?;
        let kind = entry.header().entry_type();
        if matches!(kind, EntryType::XGlobalHeader | EntryType::Directory) {
            continue;
        }
        // `tar` names files `./plugin.toml` when it packs a folder from inside.
        let path: PathBuf = entry
            .path()
            .map_err(broken)?
            .components()
            .filter(|component| *component != Component::CurDir)
            .collect();
        let refused = |why: &str| Err(format!("{} in the archive {why}", path.display()));
        if kind != EntryType::Regular {
            return refused("isn't a plain file");
        }
        if !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
        {
            return refused("leads outside it");
        }
        if path
            .file_name()
            .is_none_or(|name| LEFT_OUT.iter().any(|left_out| name == *left_out))
        {
            return refused("can't be part of a plugin");
        }
        let mode = if entry.header().mode().map_err(broken)? & 0o100 != 0 {
            0o755
        } else {
            0o644
        };
        let target = destination.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(broken)?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            // Two paths that differ only in case are one file on most Macs.
            .create_new(true)
            .mode(mode)
            .open(&target)
            .map_err(broken)?;
        io::copy(&mut entry, &mut file).map_err(broken)?;
    }
    Ok(())
}
