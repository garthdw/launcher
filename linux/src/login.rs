//! The `login` command: opens the launcher at login with an XDG autostart entry, which the
//! desktop's own settings list too.

use std::fs;
use std::io;
use std::path::Path;

use launcher_core::{read_if_there, write_whole, xdg_directory};

/// What `scripts/install-linux` installs, for the menu.
const ENTRY: &str = include_str!("../dev.dewet.launcher.desktop");

/// What the command says when the launcher opens at login.
pub const ENABLED: &str = "enabled";

/// Runs `login` with `argument`: what to print, or what went wrong. `None` when it takes no such
/// argument.
pub fn run(argument: &str) -> Option<Result<String, String>> {
    let command = match argument {
        "on" => turn_on,
        "off" => turn_off,
        "status" => status,
        _ => return None,
    };
    let path = xdg_directory("XDG_CONFIG_HOME", ".config")
        .map(|config| config.join("autostart/dev.dewet.launcher.desktop"))
        .ok_or_else(|| "no home folder".to_owned());
    Some(path.and_then(|path| command(&path)))
}

fn turn_on(path: &Path) -> Result<String, String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("can't find this copy: {error}"))?;
    write_whole(path, &entry(&executable)?)
        .map_err(|error| format!("can't write {}: {error}", path.display()))?;
    status(path)
}

fn turn_off(path: &Path) -> Result<String, String> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("can't remove {}: {error}", path.display()))
        }
        _ => status(path),
    }
}

fn status(path: &Path) -> Result<String, String> {
    let on = read_if_there(path)?.is_some_and(|entry| opens(&entry));
    Ok(if on { ENABLED } else { "not registered" }.into())
}

/// Whether the desktop opens `entry`, which its settings can turn off without removing it.
fn opens(entry: &str) -> bool {
    !entry.lines().any(|line| {
        matches!(
            line.split_once('=')
                .map(|(key, value)| (key.trim(), value.trim())),
            Some(("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false"))
        )
    })
}

/// The entry that opens `executable`, by its path, since the desktop's `PATH` may lack
/// `~/.local/bin`.
fn entry(executable: &Path) -> Result<String, String> {
    let executable = executable
        .to_str()
        .filter(|path| !path.contains('\n'))
        .ok_or_else(|| format!("{} can't go in a desktop entry", executable.display()))?;
    let mut quoted = String::new();
    for character in executable.chars() {
        match character {
            // Escaped for the quotes, and the backslash again for the file's own strings.
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", character.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    Ok(ENTRY.replace("Exec=launcher\n", &format!("Exec=\"{quoted}\"\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_opens_this_copy() {
        let exec = |path: &str| {
            let entry = entry(Path::new(path)).unwrap_or_default();
            entry
                .lines()
                .find_map(|line| line.strip_prefix("Exec="))
                .map(str::to_owned)
        };
        assert_eq!(
            exec("/home/some one/bin/launcher").as_deref(),
            Some(r#""/home/some one/bin/launcher""#)
        );
        assert_eq!(
            exec(r#"/a$b/100%/"c"\launcher"#).as_deref(),
            Some(r#""/a\\$b/100%%/\\"c\\"\\\\launcher""#)
        );
        assert!(entry(Path::new("/a\nb")).is_err());
    }

    #[test]
    fn login_turns_on_and_off() -> Result<(), String> {
        let folder = std::env::temp_dir().join(format!("launcher-login-{}", std::process::id()));
        let path = folder.join("autostart/launcher.desktop");
        assert_eq!(status(&path)?, "not registered");
        assert_eq!(turn_off(&path)?, "not registered");
        assert_eq!(turn_on(&path)?, "enabled");

        let hidden = format!("{ENTRY}Hidden=true\n");
        fs::write(&path, hidden).map_err(|error| error.to_string())?;
        assert_eq!(
            status(&path)?,
            "not registered",
            "off in the desktop's settings"
        );
        assert_eq!(turn_on(&path)?, "enabled");

        assert_eq!(turn_off(&path)?, "not registered");
        fs::remove_dir_all(folder).map_err(|error| error.to_string())
    }
}
