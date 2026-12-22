//! What `--help` prints: the commands, environment variables and folders of this copy of the app.

use std::path::Path;

use launcher_core::{cache_directory, config_directory};

use crate::SECRETS;

/// What only the shell knows about the app it is.
pub struct Shell {
    pub version: String,
    /// Where the log goes when nothing reads stderr.
    pub log: String,
    /// The commands the shell runs itself, each with what it does.
    pub commands: Vec<(String, String)>,
}

/// What to print when `arguments` ask for help, as `--help`, `config --help` or `help config` do:
/// everything, naming the folders in use, so `LAUNCHER_CONFIG_DIR` shows in it, or one command's
/// lines. `None` when they don't, or name no command.
pub fn help(arguments: &[String], shell: Shell) -> Option<String> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let command = match arguments.as_slice() {
        ["--help" | "-h" | "help"] => {
            return Some(help_in(
                shell,
                config_directory().as_deref(),
                cache_directory().as_deref(),
            ));
        }
        ["help", command, ..] | [command, .., "--help" | "-h"] => *command,
        _ => return None,
    };
    let mut commands = commands(shell.commands);
    commands.retain(|(usage, _)| usage.split(' ').next() == Some(command));
    (!commands.is_empty()).then(|| format!("usage:\n{}", table(&commands)))
}

/// The shell's own commands, then the shared ones.
fn commands(mut commands: Vec<(String, String)>) -> Vec<(String, String)> {
    commands.push(owned((
        "config init",
        "write the settings file, every setting commented out",
    )));
    commands.extend(launcher_marketplace::COMMANDS.map(owned));
    for name in SECRETS {
        commands.push((
            format!("secret set {name}"),
            format!("store the {name} API token, read from stdin"),
        ));
        commands.push((
            format!("secret remove {name}"),
            format!("remove the {name} API token"),
        ));
    }
    commands.push(owned((
        "--help",
        "print this help, or a command's after its name",
    )));
    commands
}

fn help_in(shell: Shell, config: Option<&Path>, cache: Option<&Path>) -> String {
    let variables = [
        (
            "LAUNCHER_CONFIG_DIR",
            "keep settings, plugins and their data here, not in ~/.config/launcher",
        ),
        ("LAUNCHER_OPEN", "open the panel at launch with this query"),
        (
            "LAUNCHER_REGISTRY",
            "find plugins in the index at this address",
        ),
        (
            "RUST_BACKTRACE",
            "set to 1 to log a backtrace when a plugin crashes",
        ),
    ]
    .map(owned);

    let path = |directory: Option<&Path>, name: &str| {
        directory.map_or_else(
            || "unavailable: no home folder".into(),
            |directory| directory.join(name).display().to_string(),
        )
    };
    let paths = [
        ("settings".into(), path(config, "config.toml")),
        (
            "plugins".into(),
            path(config, "plugins/<folder>/plugin.toml"),
        ),
        ("plugin data".into(), path(config, "data/<name>")),
        ("cache".into(), path(cache, "")),
        (
            "log".into(),
            format!("stderr, or {} when it's /dev/null", shell.log),
        ),
    ];

    format!(
        "Launcher {}\n\nusage: Launcher [COMMAND]\n  without a command, starts the app\n\
         \nCommands:\n{}\nEnvironment variables:\n{}\nPaths:\n{}",
        shell.version,
        table(&commands(shell.commands)),
        table(&variables),
        table(&paths),
    )
}

fn owned((name, description): (&str, &str)) -> (String, String) {
    (name.into(), description.into())
}

fn table(rows: &[(String, String)]) -> String {
    let width = rows.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    rows.iter()
        .map(|(name, description)| format!("  {name:width$}  {description}\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> Shell {
        Shell {
            version: "1.2.3".into(),
            log: "/logs/launcher.log".into(),
            commands: vec![(
                "login status".into(),
                "say whether it opens at login".into(),
            )],
        }
    }

    #[test]
    fn help_lists_commands_variables_and_the_folders_in_use() {
        let help = help_in(
            shell(),
            Some(Path::new("/moved")),
            Some(Path::new("/cache")),
        );
        for expected in [
            "Launcher 1.2.3\n",
            "without a command, starts the app",
            "  login status                 say whether it opens at login\n",
            "  config init                  write",
            "  plugin install NAME [--yes]  install",
            "  secret remove kagi           remove",
            "LAUNCHER_CONFIG_DIR",
            "LAUNCHER_OPEN",
            "LAUNCHER_REGISTRY",
            "/moved/config.toml\n",
            "/moved/plugins/<folder>/plugin.toml\n",
            "/moved/data/<name>\n",
            "/cache",
            "/logs/launcher.log",
        ] {
            assert!(help.contains(expected), "no {expected:?} in:\n{help}");
        }
    }

    #[test]
    fn a_command_has_help_of_its_own() {
        let ask = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
            help(&arguments, shell())
        };
        let login = "usage:\n  login status  say whether it opens at login\n";
        assert_eq!(ask(&["login", "--help"]).as_deref(), Some(login));
        assert_eq!(ask(&["login", "status", "-h"]).as_deref(), Some(login));
        assert_eq!(ask(&["help", "login"]).as_deref(), Some(login));
        let secret = ask(&["secret", "--help"]).unwrap_or_default();
        assert_eq!(secret.lines().count(), 3, "{secret}");
        assert!(ask(&["--help"]).is_some_and(|help| help.contains("Paths:")));
        assert_eq!(ask(&["nothing", "--help"]), None);
        assert_eq!(ask(&["login", "status"]), None);
        assert_eq!(ask(&[]), None);
    }

    #[test]
    fn help_works_without_a_home_folder() {
        let help = help_in(shell(), None, None);
        assert!(
            help.contains("settings     unavailable: no home folder\n"),
            "{help}"
        );
    }
}
