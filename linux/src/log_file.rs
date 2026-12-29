//! Where the log goes when nobody reads stderr.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use launcher_core::{log, xdg_directory};

/// Past this at launch, the log moves aside. One older file keeps it bounded.
const MOST_BYTES: u64 = 1_000_000;

pub fn path() -> Option<PathBuf> {
    Some(xdg_directory("XDG_STATE_HOME", ".local/state")?.join("launcher/launcher.log"))
}

/// Sends the log to the file at `path` when the desktop started the launcher, which leaves stderr
/// at `/dev/null` or in the journal. A terminal, pipe or file on stderr is left alone: whoever
/// started the launcher is reading it there. Moving file descriptor 2 catches Qt's messages too.
pub fn start() {
    if !unread() {
        return;
    }
    let Some(path) = path() else {
        return;
    };
    match open(&path) {
        Ok(file) => {
            // SAFETY: both descriptors are open, and `dup2` leaves `file` its own.
            if unsafe { libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO) } < 0 {
                log!(
                    "can't log to {}: {}",
                    path.display(),
                    io::Error::last_os_error()
                );
            }
        }
        Err(error) => log!("can't log to {}: {error}", path.display()),
    }
}

/// Whether stderr is closed, `/dev/null` or the journal, which systemd names in `JOURNAL_STREAM`.
fn unread() -> bool {
    let Ok(stderr) = fs::metadata("/proc/self/fd/2") else {
        return true;
    };
    let journal = std::env::var("JOURNAL_STREAM")
        .is_ok_and(|journal| journal == format!("{}:{}", stderr.dev(), stderr.ino()));
    journal || fs::metadata("/dev/null").is_ok_and(|null| null.rdev() == stderr.rdev())
}

fn open(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    if fs::metadata(path).is_ok_and(|log| log.len() > MOST_BYTES) {
        fs::rename(path, path.with_extension("log.1"))?;
    }
    OpenOptions::new().append(true).create(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_long_log_moves_aside() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("launcher-log-{}", std::process::id()));
        let path = folder.join("launcher/launcher.log");
        writeln!(open(&path)?, "first")?;
        writeln!(open(&path)?, "second")?;
        assert_eq!(fs::read_to_string(&path)?, "first\nsecond\n");

        open(&path)?.set_len(MOST_BYTES + 1)?;
        writeln!(open(&path)?, "third")?;
        assert_eq!(fs::read_to_string(&path)?, "third\n");
        assert_eq!(
            fs::metadata(folder.join("launcher/launcher.log.1"))?.len(),
            MOST_BYTES + 1
        );
        fs::remove_dir_all(folder)
    }
}
