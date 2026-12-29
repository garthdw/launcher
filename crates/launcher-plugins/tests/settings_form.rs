//! The settings window's round trip through a config folder of its own: its own process, since
//! the folder comes from the environment.

use std::fs;
use std::path::Path;

use launcher_core::SettingValue;
use launcher_plugins::SettingsForm;

fn plugin(folder: &Path) -> std::io::Result<()> {
    let plugin = folder.join("plugins/repos");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.toml"),
        "name = \"repos\"\nexec = \"repos.sh\"\n[[prefix]]\nid = \"open\"\nprefix = \"repo \"\ntitle = \"Open {arg}\"\n\
         [[setting]]\nkey = \"org\"\ntitle = \"Organisation\"\ntype = \"string\"\ndefault = \"rust-lang\"\n",
    )
}

fn value(form: &SettingsForm, table: &[&str], key: &str) -> Option<SettingValue> {
    let section = form
        .sections
        .iter()
        .find(|section| section.table == table)?;
    let setting = section.settings.iter().find(|setting| setting.key == key)?;
    form.value(&section.table, setting)
}

#[test]
fn a_setting_set_in_the_form_is_in_the_file_and_the_form_read_again()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    plugin(folder.path())?;
    // SAFETY: this test is alone in its process, so no other thread reads the environment.
    unsafe { std::env::set_var("LAUNCHER_CONFIG_DIR", folder.path()) };
    let table =
        |table: &[&str]| -> Vec<String> { table.iter().map(|part| (*part).into()).collect() };

    SettingsForm::read().set(&table(&["plugins", "repos"]), "org", "acme")?;
    SettingsForm::read().set(&table(&["window"]), "centre", "none")?;
    SettingsForm::read().set(&table(&[]), "density", "compact")?;
    SettingsForm::read().set(&table(&[]), "density", "comfortable")?;

    let text = fs::read_to_string(folder.path().join("config.toml"))?;
    assert!(
        text.starts_with(
            launcher_config::default_file()
                .lines()
                .next()
                .unwrap_or_default()
        )
    );
    assert!(
        text.contains("\n#density = \"comfortable\"\n"),
        "set back to its default:\n{text}"
    );
    assert!(text.contains("\ncentre = \"none\"\n"), "{text}");
    assert!(
        text.ends_with("\n[plugins.repos]\norg = \"acme\"\n"),
        "{text}"
    );

    let form = SettingsForm::read();
    assert_eq!(form.problem, None);
    assert_eq!(
        form.sections
            .iter()
            .map(|section| section.title.as_str())
            .collect::<Vec<_>>(),
        [
            "General",
            "Window layout",
            "Apps",
            "Calculator",
            "Cron schedule",
            "Developer tools",
            "Dictionary",
            "JSON Web Token",
            "Kagi",
            "System Settings",
            "repos",
        ]
    );
    assert_eq!(
        value(&form, &["plugins", "repos"], "org"),
        Some(SettingValue::String("acme".into()))
    );
    assert_eq!(
        value(&form, &["window"], "centre"),
        Some(SettingValue::String("none".into()))
    );
    assert_eq!(
        value(&form, &[], "density"),
        Some(SettingValue::String("comfortable".into()))
    );
    Ok(())
}
