//! The `plugin` commands, which every shell shares.

#![expect(
    clippy::disallowed_macros,
    reason = "a command's messages go to its terminal, not the log"
)]

use std::io::{self, Write};
use std::path::Path;
use std::slice;

use launcher_ext::process::{has_all_requires, resolve_login_path};

use crate::{Download, Entry, Installed, Marketplace, Pin, WARNING, tree};

/// The `plugin` commands, each with what it does, for a shell's help.
pub const COMMANDS: [(&str, &str); 9] = [
    ("plugin search [TEXT]", "list the registry's plugins"),
    (
        "plugin install NAME [--yes]",
        "install a plugin, or update it; --yes skips the question",
    ),
    (
        "plugin remove NAME [--yes]",
        "remove a plugin and its secrets, keeping its settings and data",
    ),
    ("plugin list", "list the plugins in plugins.lock"),
    (
        "plugin enable NAME [--yes]",
        "turn on a plugin that's off because its version was revoked",
    ),
    (
        "plugin outdated",
        "list the plugins to update, and those revoked",
    ),
    (
        "plugin sync",
        "install what plugins.lock lists and isn't there",
    ),
    (
        "plugin hash FOLDER",
        "print the hash the registry lists a plugin's files by",
    ),
    (
        "plugin schema",
        "print the JSON schema for plugin.toml manifests",
    ),
];

/// Whether `arguments` are a command that changes which plugins a launcher already running should
/// have, so the shell tells it to reload.
pub fn changes_plugins(arguments: &[String]) -> bool {
    matches!(arguments, [plugin, command, ..]
        if plugin == "plugin" && ["install", "remove", "enable", "sync"].contains(&command.as_str()))
}

/// Runs `plugin` commands before the shell starts its UI: `None` when `arguments` aren't one,
/// else the exit status.
pub fn run_command(arguments: &[String]) -> Option<i32> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["plugin", command @ ..] = arguments.as_slice() else {
        return None;
    };
    let done = match *command {
        ["search"] => search(""),
        ["search", text] => search(text),
        ["install", name] => install(name, false),
        ["install", name, "--yes"] => install(name, true),
        ["remove", name] => remove(name, false),
        ["remove", name, "--yes"] => remove(name, true),
        ["list"] => list(),
        ["enable", name] => enable(name, false),
        ["enable", name, "--yes"] => enable(name, true),
        ["outdated"] => outdated(),
        ["sync"] => sync(),
        ["hash", folder] => tree::hash(Path::new(folder))
            .map(|hash| println!("{hash}"))
            .map_err(|error| format!("can't hash {folder}: {error}")),
        ["schema"] => {
            print!("{}", launcher_ext::SCHEMA);
            Ok(())
        }
        _ => {
            eprintln!("usage:");
            for (usage, description) in COMMANDS {
                eprintln!("  {usage:27}  {description}");
            }
            return Some(64);
        }
    };
    Some(match done {
        Ok(()) => 0,
        Err(problem) => {
            eprintln!("{problem}");
            1
        }
    })
}

fn search(text: &str) -> Result<(), String> {
    for entry in Marketplace::open()?.index()?.plugins {
        if entry.matches(text) {
            println!("{}\t{}", entry.pin.name, entry.description);
        }
    }
    Ok(())
}

fn install(name: &str, yes: bool) -> Result<(), String> {
    let marketplace = Marketplace::open()?;
    let entry = marketplace
        .index()?
        .plugins
        .into_iter()
        .find(|entry| entry.pin.name == name)
        .ok_or_else(|| format!("the registry has no plugin `{name}`"))?;
    if marketplace.installed(name)? == Installed::Managed(entry.pin.sha256.clone()) {
        println!("{name} is up to date");
        return Ok(());
    }
    entry.check_launcher()?;
    let download = marketplace.download(&entry.pin)?;
    if !yes && !ask(&summary(&entry, &download))? {
        return Err("not installed".into());
    }
    let manifest = marketplace.install(&download)?;
    println!("installed {name}");
    if yes {
        print!("{}", changes(&download));
    }
    if !manifest.requires.is_empty() {
        let path = resolve_login_path();
        let missing: Vec<&str> = manifest
            .requires
            .iter()
            .filter(|program| !has_all_requires(slice::from_ref(program), &path))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            println!("it stays hidden until you install {}", missing.join(", "));
        }
    }
    Ok(())
}

/// What installing `download` does to `config.toml`, on lines of its own.
fn changes(download: &Download) -> String {
    let lines: String = download
        .changes
        .iter()
        .map(|change| format!("    {change}\n"))
        .collect();
    if lines.is_empty() {
        lines
    } else {
        format!("  config.toml\n{lines}")
    }
}

fn summary(entry: &Entry, download: &Download) -> String {
    let list = |items: &[String]| match items {
        [] => "none".to_owned(),
        items => items.join(", "),
    };
    format!(
        "{}: {}\n  source       {}\n  requires     {}\n  permissions  {}\n{}\
         {WARNING}\nInstall it?",
        entry.title,
        entry.description,
        entry.pin.source,
        list(&entry.requires),
        list(&entry.permissions),
        changes(download),
    )
}

fn ask(question: &str) -> Result<bool, String> {
    print!("{question} [y/N] ");
    let mut answer = String::new();
    io::stdout()
        .flush()
        .and_then(|()| io::stdin().read_line(&mut answer))
        .map_err(|error| error.to_string())?;
    Ok(answer.trim().eq_ignore_ascii_case("y"))
}

fn remove(name: &str, yes: bool) -> Result<(), String> {
    let marketplace = Marketplace::open()?;
    marketplace.remove(name)?;
    println!("removed {name}");
    let fallbacks = marketplace.fallbacks(name);
    if fallbacks.is_empty() {
        return Ok(());
    }
    let listed = fallbacks.join(", ");
    if yes
        || ask(&format!(
            "Take {listed} out of the fallbacks in config.toml?"
        ))?
    {
        marketplace.forget_fallbacks(name)?;
        println!("took {listed} out of the fallbacks");
    }
    Ok(())
}

fn enable(name: &str, yes: bool) -> Result<(), String> {
    let marketplace = Marketplace::open()?;
    if let Some(reason) = marketplace.turned_off()?.get(name)
        && !yes
        && !ask(&format!(
            "This version of {name} was revoked: {reason}\n{WARNING}\nEnable it anyway?"
        ))?
    {
        return Err("not enabled".into());
    }
    marketplace.enable(name)?;
    println!("enabled {name}");
    Ok(())
}

fn list() -> Result<(), String> {
    let marketplace = Marketplace::open()?;
    let turned_off = marketplace.turned_off()?;
    for pin in marketplace.locked()? {
        let state = match marketplace.installed(&pin.name)? {
            Installed::Managed(hash) if hash == pin.sha256 => "installed",
            Installed::Managed(_) => "differs from plugins.lock",
            Installed::Missing => "missing",
            Installed::Edited(_) => "edited",
            Installed::Local => "replaced by your own",
        };
        match turned_off.get(&pin.name) {
            Some(reason) => println!("{}\t{state}, turned off: {reason}", pin.name),
            None => println!("{}\t{state}", pin.name),
        }
    }
    Ok(())
}

fn outdated() -> Result<(), String> {
    for update in Marketplace::open()?.check_updates()? {
        match update.revoked {
            Some(reason) => println!("{}\trevoked: {reason}", update.name),
            None => println!("{}", update.name),
        }
    }
    Ok(())
}

fn sync() -> Result<(), String> {
    let marketplace = Marketplace::open()?;
    let lock = marketplace.lock()?;
    let mut missing = Vec::new();
    for pin in &lock.plugins {
        if marketplace.installed(&pin.name)? != Installed::Managed(pin.sha256.clone()) {
            missing.push(pin);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    // The lockfile is enough to install from, so a registry that's away doesn't stop it.
    let index = marketplace
        .index()
        .inspect_err(|problem| eprintln!("can't tell whether a version was revoked: {problem}"))
        .ok();
    let mut problems = Vec::new();
    for pin in missing {
        let refusal = lock.refusal(pin, index.as_ref());
        match sync_pin(&marketplace, pin, refusal) {
            Ok(changes) => print!("installed {}\n{changes}", pin.name),
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Installs the version `pin` names, unless it was revoked for the reason `refusal`; returns what
/// that changed.
fn sync_pin(marketplace: &Marketplace, pin: &Pin, refusal: Option<&str>) -> Result<String, String> {
    if let Some(reason) = refusal {
        return Err(format!(
            "`{}` was revoked: {reason}. `plugin install {0}` gets another version, if there is \
             one, and `plugin remove {0}` forgets it",
            pin.name
        ));
    }
    let download = marketplace.download(pin)?;
    marketplace.install(&download)?;
    Ok(changes(&download))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_arguments_start_the_app_and_mistakes_show_the_usage() {
        let run = |arguments: &[&str]| {
            run_command(
                &arguments
                    .iter()
                    .map(|&text| text.into())
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["config", "init"]), None);
        assert_eq!(run(&["plugin", "schema"]), Some(0));
        assert_eq!(run(&["plugin"]), Some(64));
        assert_eq!(run(&["plugin", "other"]), Some(64));
        assert_eq!(run(&["plugin", "install"]), Some(64));
    }
}
