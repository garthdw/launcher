//! The settings window, a process of its own that ends when it closes, so the launcher never
//! holds its memory. It shows the core's form of every setting, and has the running launcher
//! reload what it writes.

use std::cell::RefCell;

use launcher_core::{Setting, SettingKind, log};
use launcher_plugins::{SettingsForm, SettingsGroup, SettingsSection};

use crate::settings_view::{Event, FieldView, Kind, PageView, Place, SettingsView};
use crate::{bus, html, log_file, login, view, windows};

/// What a field changes.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A setting of the config file, by its table and key.
    Setting {
        table: Vec<String>,
        setting: Setting,
    },
    /// A secret, by its name in the secret store.
    Secret(String),
    /// Launch at login, which the desktop keeps.
    Login,
}

struct Window {
    form: SettingsForm,
    /// Page by page, as the view shows them.
    targets: Vec<Vec<Target>>,
    view: SettingsView,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with_window(call: impl FnOnce(&mut Window)) {
    WINDOW.with_borrow_mut(|window| {
        // None while the window is being created.
        if let Some(window) = window {
            call(window);
        }
    });
}

/// Opens the window until it's closed, or brings the one that's open to the front; returns the
/// exit status.
pub fn run() -> i32 {
    log_file::start();
    let connection = bus::connect().inspect_err(|problem| log!("{problem}")).ok();
    let mut moves_windows = false;
    if let Some(connection) = connection {
        match bus::claim(&connection, bus::SETTINGS) {
            Ok(true) => {}
            Ok(false) => {
                let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
                return match bus::raise_settings(&connection, &token) {
                    Ok(()) => 0,
                    Err(problem) => {
                        log!("can't open the settings window that's open: {problem}");
                        1
                    }
                };
            }
            Err(problem) => log!("can't claim the settings window's name: {problem}"),
        }
        moves_windows = windows::can_move(&connection);
        bus::answer(&connection, bus::RAISE, |token: String| {
            view::post(move || with_window(|window| window.view.raise(&token)));
            None::<()>
        });
        bus::listen(connection);
    }

    let form = SettingsForm::read();
    let (pages, targets): (Vec<_>, Vec<_>) = pages(&form, moves_windows).into_iter().unzip();
    let view = SettingsView::create(&pages, |event| with_window(|window| window.handle(event)));
    WINDOW.set(Some(Window {
        form,
        targets,
        view,
    }));
    with_window(|window| {
        window.show_form();
        window.show_kept_elsewhere();
    });
    view::run()
}

/// The form's pages with what each field changes, leaving out what Linux has no use for: the menu
/// bar's item, and moving windows on a desktop that lets no app do it.
fn pages(form: &SettingsForm, moves_windows: bool) -> Vec<(PageView, Vec<Target>)> {
    form.sections
        .iter()
        .filter(|section| moves_windows || section.table != ["window"])
        .map(page)
        .collect()
}

fn page(section: &SettingsSection) -> (PageView, Vec<Target>) {
    let general = section.table.is_empty();
    let (mut fields, mut targets): (Vec<_>, Vec<_>) = section
        .settings
        .iter()
        .filter(|setting| !(general && setting.key == "menu_bar"))
        .map(|setting| {
            let field = FieldView {
                kind: kind(&setting.kind),
                title: setting.title.clone(),
                description: html::markdown(&setting.description),
            };
            let target = if setting.is_secret() {
                Target::Secret(section.secret_name(&setting.key))
            } else {
                Target::Setting {
                    table: section.table.clone(),
                    setting: setting.clone(),
                }
            };
            (field, target)
        })
        .unzip();
    if general {
        fields.push(FieldView {
            kind: Kind::Toggle,
            title: "Launch at login".into(),
            description: html::markdown(
                "Opens Launcher when you log in. Your desktop keeps this, not config.toml.",
            ),
        });
        targets.push(Target::Login);
    }
    let page = PageView {
        group: match section.group {
            SettingsGroup::Launcher => "",
            SettingsGroup::BuiltIn => "Built-in",
            SettingsGroup::External => "Plugins",
        },
        title: section.title.clone(),
        icon: section.icon.clone(),
        description: html::markdown(&section.description),
        fields,
    };
    (page, targets)
}

fn kind(kind: &SettingKind) -> Kind {
    match kind {
        SettingKind::Bool { .. } => Kind::Toggle,
        SettingKind::String { .. } | SettingKind::Integer { .. } => Kind::Text,
        SettingKind::Choice { choices, .. } => Kind::Choice(choices.clone()),
        SettingKind::Hotkey { optional, .. } => Kind::Hotkey {
            optional: *optional,
        },
        SettingKind::List { .. } => Kind::List,
        SettingKind::Secret { .. } => Kind::Secret,
    }
}

impl Window {
    fn target(&self, place: Place) -> Option<Target> {
        self.targets.get(place.page)?.get(place.field).cloned()
    }

    fn places(&self) -> Vec<(Place, Target)> {
        self.targets
            .iter()
            .enumerate()
            .flat_map(|(page, targets)| {
                targets
                    .iter()
                    .enumerate()
                    .map(move |(field, target)| (Place { page, field }, target.clone()))
            })
            .collect()
    }

    /// Shows the config file's values, and why it or a plugin can't be used.
    fn show_form(&self) {
        for (place, target) in self.places() {
            if let Target::Setting { table, setting } = target {
                let value = self.form.value(&table, &setting);
                self.view.set_value(
                    place,
                    &value.map(|value| value.to_string()).unwrap_or_default(),
                );
            }
        }
        let problem = self.form.problem.as_deref().unwrap_or_default();
        self.view.show_problem(&html::markdown(problem));
    }

    /// Shows what the desktop and the secret store keep.
    fn show_kept_elsewhere(&self) {
        for (place, target) in self.places() {
            match target {
                Target::Setting { .. } => {}
                Target::Login => self.show_login(place, login::run("status")),
                Target::Secret(name) => {
                    in_background(
                        move || launcher_secret::is_stored(&name),
                        move |window, stored| {
                            window.show_stored(place, stored);
                        },
                    );
                }
            }
        }
    }

    fn show_login(&self, place: Place, status: Option<Result<String, String>>) {
        match status {
            Some(Ok(status)) => {
                let on = status == login::ENABLED;
                self.view.set_value(place, &on.to_string());
                self.view.set_problem(place, "");
            }
            Some(Err(problem)) => self.view.set_problem(place, &html::markdown(&problem)),
            None => {}
        }
    }

    fn show_stored(&self, place: Place, stored: Result<bool, String>) {
        match stored {
            Ok(stored) => {
                self.view
                    .set_value(place, if stored { "stored" } else { "" });
                self.view.set_problem(place, "");
            }
            Err(problem) => self.view.set_problem(place, &html::markdown(&problem)),
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Changed(place, value) => match self.target(place) {
                Some(Target::Setting { table, setting }) => {
                    self.set(place, &table, &setting.key, &value);
                }
                Some(Target::Login) => {
                    let command = if value == "true" { "on" } else { "off" };
                    let status = login::run(command);
                    let failed = matches!(status, Some(Err(_)));
                    if failed {
                        self.show_login(place, login::run("status"));
                    }
                    self.show_login(place, status);
                }
                Some(Target::Secret(name)) => {
                    self.change_secret(place, move || {
                        launcher_secret::set(&name, &value).map(|()| true)
                    });
                }
                None => {}
            },
            Event::SecretRemoved(place) => {
                if let Some(Target::Secret(name)) = self.target(place) {
                    self.change_secret(place, move || {
                        launcher_secret::remove(&name).map(|_| false)
                    });
                }
            }
            Event::FileOpened => self.open_file(),
            Event::Activated => {
                self.form = SettingsForm::read();
                self.show_form();
                self.show_kept_elsewhere();
            }
        }
    }

    fn set(&mut self, place: Place, table: &[String], key: &str, value: &str) {
        match self.form.set(table, key, value) {
            Ok(()) => {
                self.view.set_problem(place, "");
                self.form = SettingsForm::read();
                bus::reload_launcher();
            }
            Err(problem) => self.view.set_problem(place, &html::markdown(&problem)),
        }
        // A refused choice goes back to the file's; refused text stays, to be corrected.
        self.show_form();
    }

    /// Runs `change`, which says whether the secret is then stored, and keeps what was typed when
    /// it fails.
    fn change_secret(
        &self,
        place: Place,
        change: impl FnOnce() -> Result<bool, String> + Send + 'static,
    ) {
        self.view.set_busy(place, true);
        in_background(change, move |window, stored| {
            window.view.set_busy(place, false);
            if stored.is_ok() {
                window.view.secret_saved(place);
            }
            window.show_stored(place, stored);
        });
    }

    fn open_file(&self) {
        let opened = launcher_config::file_to_edit().and_then(|path| {
            let address = url::Url::from_file_path(&path)
                .map_err(|()| format!("{} isn't a full path", path.display()))?;
            if view::open(address.as_str()) {
                Ok(())
            } else {
                Err(format!("no app opened {}", path.display()))
            }
        });
        if let Err(problem) = opened {
            log!("{problem}");
            let problem = format!("Can't open config.toml: {problem}");
            self.view.show_problem(&html::markdown(&problem));
        }
    }
}

/// Runs `work`, which may wait for the user to unlock the secret store, on a thread of its own,
/// then `done` with the window.
fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut Window, T) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = work();
        view::post(move || with_window(|window| done(window, result)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(moves_windows: bool) -> Vec<(String, Vec<String>)> {
        pages(&SettingsForm::read(), moves_windows)
            .into_iter()
            .map(|(page, targets)| {
                assert_eq!(page.fields.len(), targets.len(), "{}", page.title);
                let fields = page.fields.into_iter().map(|field| field.title).collect();
                (page.title, fields)
            })
            .collect()
    }

    #[test]
    fn the_window_leaves_out_what_the_desktop_cant_do() {
        let (kde, other) = (titles(true), titles(false));
        assert!(kde.iter().any(|(title, _)| title == "Window layout"));
        assert!(!other.iter().any(|(title, _)| title == "Window layout"));
        assert_eq!(kde.len(), other.len() + 1);

        let general = kde.first().map(|(_, fields)| fields.as_slice());
        let general = general.unwrap_or_default();
        assert_eq!(
            general.first().map(String::as_str),
            Some("Open the launcher")
        );
        assert_eq!(general.last().map(String::as_str), Some("Launch at login"));
        assert!(!general.iter().any(|title| title == "Menu bar item"));
    }

    #[test]
    fn a_secret_goes_to_the_secret_store() {
        let targets: Vec<Target> = pages(&SettingsForm::read(), true)
            .into_iter()
            .flat_map(|(_, targets)| targets)
            .collect();
        assert!(targets.contains(&Target::Secret("kagi.token".into())));
        assert!(!targets.iter().any(
            |target| matches!(target, Target::Setting { setting, .. } if setting.is_secret())
        ));
    }
}
