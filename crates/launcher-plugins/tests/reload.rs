//! Reloading after the settings window writes a setting keeps external plugins running unless
//! what they're started from changed, such as the version the marketplace installed; ⌘R
//! restarts them. Its own process, since the config folder comes from the environment.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use launcher_plugins::Launcher;

/// A `persistent` plugin that notes each start of its process in `starts`, then answers every
/// request with no items.
fn plugin(folder: &Path) -> std::io::Result<()> {
    let plugin = folder.join("plugins/counting");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.toml"),
        "name = \"counting\"\nexec = \"counting.sh\"\nmode = \"persistent\"\npause_ms = 50\n\
         [[prefix]]\nid = \"count\"\nprefix = \"count \"\ntitle = \"Count\"\ndynamic = true\n",
    )?;
    let script = plugin.join("counting.sh");
    fs::write(
        &script,
        "#!/bin/sh\necho started >> starts\n\
         while read -r line; do\n\
           id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           printf '{\"id\":%s,\"items\":[]}\\n' \"$id\"\n\
         done\n",
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
}

/// How many times the plugin's process has started, once `launcher` has queried it and it had
/// time to start.
fn starts_after_query(launcher: &mut Launcher, folder: &Path, at_least: usize) -> usize {
    let starts = || {
        fs::read_to_string(folder.join("plugins/counting/starts"))
            .map(|text| text.lines().count())
            .unwrap_or(0)
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    launcher.query("count it");
    while starts() < at_least && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        launcher.query("count it");
    }
    // Long enough for a start that shouldn't happen to show, past the login shell's `PATH`.
    let settled = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settled {
        std::thread::sleep(Duration::from_millis(100));
        launcher.query("count it");
    }
    starts()
}

#[test]
fn a_reload_after_a_write_restarts_only_external_plugins_that_changed()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    plugin(folder.path())?;
    // SAFETY: this test is alone in its process, so no other thread reads the environment.
    unsafe { std::env::set_var("LAUNCHER_CONFIG_DIR", folder.path()) };
    let mut launcher = Launcher::start(Arc::new(|| {}));
    assert_eq!(starts_after_query(&mut launcher, folder.path(), 1), 1);

    fs::write(
        folder.path().join("config.toml"),
        "[plugins.cron]\nenabled = false\n",
    )?;
    assert!(launcher.reload_changed());
    assert_eq!(
        starts_after_query(&mut launcher, folder.path(), 1),
        1,
        "only a built-in plugin's table changed"
    );

    fs::write(
        folder.path().join("plugins/counting/.launcher-installed"),
        "another version",
    )?;
    launcher.reload_changed();
    assert_eq!(
        starts_after_query(&mut launcher, folder.path(), 2),
        2,
        "the marketplace updated it, though its manifest is the same"
    );

    launcher.reload();
    assert_eq!(
        starts_after_query(&mut launcher, folder.path(), 3),
        3,
        "⌘R restarts it, though nothing changed"
    );
    Ok(())
}
