//! A plugin whose version the marketplace revoked is off until the user enables it, even with a
//! config file that can't be read. Its own process, since the config folder comes from the
//! environment.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use launcher_plugins::{Launcher, SettingsForm};

fn install(folder: &Path) -> std::io::Result<()> {
    let plugin = folder.join("plugins/notes");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.toml"),
        "name = \"notes\"\nexec = \"notes.sh\"\n\
         [[command]]\nid = \"new\"\ntitle = \"New note\"\ninvoke = \"new\"\n\
         [[fallback]]\nid = \"add\"\ntitle = \"Add\"\n",
    )?;
    let script = plugin.join("notes.sh");
    fs::write(&script, "")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    fs::write(plugin.join(".launcher-installed"), "one")
}

fn revoke(folder: &Path, enabled: bool) -> std::io::Result<()> {
    fs::write(
        folder.join("plugins.lock"),
        format!(
            "[[revoked]]\nname = \"notes\"\nsha256 = \"one\"\nreason = \"it sent \\\"files\\\" away\"\n\
             enabled = {enabled}\n"
        ),
    )
}

/// Whether the plugin shows its row, given time for the login shell's `PATH`, which it waits for.
fn answers(launcher: &mut Launcher) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let (groups, _, _) = launcher.query("new note");
        let shown = groups
            .iter()
            .flat_map(|group| &group.items)
            .any(|item| item.title == "New note");
        if shown || Instant::now() > deadline {
            return shown;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn description(form: &SettingsForm) -> &str {
    form.sections
        .iter()
        .find(|section| section.table == ["plugins", "notes"])
        .map_or("", |section| &section.description)
}

#[test]
fn a_revoked_plugin_is_off_until_enabled() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let folder = folder.path();
    install(folder)?;
    let config = folder.join("config.toml");
    fs::write(
        &config,
        "check_plugin_updates = false\nfallbacks = [\"notes.add\"]\n",
    )?;
    // SAFETY: this test is alone in its process, so no other thread reads the environment.
    unsafe { std::env::set_var("LAUNCHER_CONFIG_DIR", folder) };
    let mut launcher = Launcher::start(Arc::new(|| {}));
    assert_eq!(launcher.problem(), None);
    assert!(answers(&mut launcher));
    assert_eq!(launcher.plugin_notice(), None);

    // As a check in another process does.
    revoke(folder, false)?;
    let notice = launcher.plugin_notice().ok_or("no notice")?;
    assert_eq!(notice.text, "1 plugin turned off");
    assert!(notice.warns);
    assert!(!answers(&mut launcher));
    assert_eq!(launcher.problem(), None, "its fallback is no mistake");
    assert!(description(&SettingsForm::read()).contains("it sent \"files\" away"));

    // A lockfile that can't be read, such as one with a merge conflict, turns nothing back on.
    fs::write(folder.join("plugins.lock"), "<<<<<<<")?;
    launcher.plugin_notice();
    assert!(!answers(&mut launcher));

    revoke(folder, true)?;
    assert_eq!(launcher.plugin_notice(), None);
    assert!(answers(&mut launcher));

    revoke(folder, false)?;
    fs::write(&config, "nonsense = 1\n")?;
    let mut launcher = Launcher::start(Arc::new(|| {}));
    assert!(launcher.problem().is_some());
    assert!(!answers(&mut launcher), "from the start");

    fs::write(folder.join("plugins.lock"), "<<<<<<<")?;
    fs::write(&config, "check_plugin_updates = false\n")?;
    launcher.reload();
    assert!(
        launcher
            .problem()
            .is_some_and(|problem| problem.contains("plugins.lock"))
    );
    assert!(!answers(&mut launcher), "nor does a reload");
    Ok(())
}
