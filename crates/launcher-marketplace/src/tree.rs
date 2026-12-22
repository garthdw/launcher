//! A hash of a plugin's files that doesn't depend on how they were packed.

use std::fmt::Write;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use launcher_ext::RECEIPT_FILE;
use sha2::{Digest, Sha256};

/// Files that aren't the plugin's own, which the hash leaves out: so no archive may bring them.
pub const LEFT_OUT: [&str; 2] = [RECEIPT_FILE, ".DS_Store"];

/// The SHA-256, in hex, of every file under `folder`: its path, whether it's executable and its
/// contents, in the order of their paths.
pub fn hash(folder: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    list(folder, "", &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for relative in files {
        let path = folder.join(&relative);
        let executable = fs::symlink_metadata(&path)?.permissions().mode() & 0o100 != 0;
        let contents = fs::read(&path)?;
        // Lengths first, so no two sets of files run together into the same bytes.
        hasher.update((relative.len() as u64).to_be_bytes());
        hasher.update(relative.as_bytes());
        hasher.update([u8::from(executable)]);
        hasher.update((contents.len() as u64).to_be_bytes());
        hasher.update(&contents);
    }
    let mut hex = String::new();
    for byte in hasher.finalize() {
        write!(hex, "{byte:02x}").map_err(io::Error::other)?;
    }
    Ok(hex)
}

fn list(folder: &Path, prefix: &str, files: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| io::Error::other(format!("{} isn't UTF-8", name.display())))?;
        if LEFT_OUT.contains(&name.as_str()) {
            continue;
        }
        let relative = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), &format!("{relative}/"), files)?;
        } else if kind.is_file() {
            files.push(relative);
        } else {
            return Err(io::Error::other(format!("{relative} is a link")));
        }
    }
    Ok(())
}
