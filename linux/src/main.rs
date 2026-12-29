//! The Linux shell: a Qt panel on Wayland over the shared core. `panel` decides what the panel
//! does, `view` draws it through a small C++ layer, and `hotkeys` and `bus` reach the desktop.

use std::cell::RefCell;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use launcher_core::{BUNDLE_IDENTIFIER, log};
use launcher_plugins::{Launcher, Shell};

mod bus;
mod hotkeys;
mod html;
mod log_file;
mod login;
mod panel;
mod settings;
mod settings_view;
mod view;
mod windows;

use bus::Request;
use hotkeys::Hotkeys;
use panel::Panel;
use view::QtView;
use windows::Windows;

thread_local! {
    /// On the view's thread, once it's running.
    static PANEL: RefCell<Option<Panel<QtView>>> = const { RefCell::new(None) };
}

/// Runs `call` with the panel, on the view's thread. The view never calls back from within a
/// call, so the panel is never already in use.
fn with_panel(call: impl FnOnce(&mut Panel<QtView>)) {
    PANEL.with_borrow_mut(|panel| match panel {
        Some(panel) => call(panel),
        None => log!("the panel isn't ready yet"),
    });
}

fn alert(title: &str, detail: &str) {
    with_panel(|panel| panel.alert(title, detail));
}

/// The commands only this shell has, each with what it does.
const COMMANDS: [(&str, &str); 3] = [
    (
        "toggle",
        "open the running launcher's panel, or hide it, for binding to a key",
    ),
    (
        "settings",
        "open the settings window, or bring it to the front",
    ),
    (
        "login on|off|status",
        "open this copy at login, or say whether it does",
    ),
];

fn shell() -> Shell {
    Shell {
        version: env!("CARGO_PKG_VERSION").into(),
        log: log_file::path().map_or_else(|| "nowhere".into(), |path| path.display().to_string()),
        commands: COMMANDS
            .map(|(command, description)| (command.into(), description.into()))
            .to_vec(),
    }
}

/// Runs a command: `None` when `arguments` aren't one, so the app starts; else the exit status.
#[expect(
    clippy::disallowed_macros,
    reason = "a command's messages go to its terminal, not the log"
)]
fn run_command(arguments: &[String]) -> Option<i32> {
    if let Some(help) = launcher_plugins::help(arguments, shell()) {
        print!("{help}");
        return Some(0);
    }
    if arguments.first().map(String::as_str) == Some("toggle") {
        if arguments.len() > 1 {
            eprintln!("usage: toggle");
            return Some(64);
        }
        let asked = bus::connect().and_then(|connection| bus::ask(&connection, Request::Toggle));
        return Some(match asked {
            Ok(()) => 0,
            Err(problem) => {
                eprintln!("{problem}");
                1
            }
        });
    }
    if arguments == ["settings"] {
        return Some(settings::run());
    }
    if arguments.first().map(String::as_str) == Some("login") {
        let ran = match arguments {
            [_, argument] => login::run(argument),
            _ => None,
        };
        return Some(match ran {
            Some(Ok(status)) => {
                println!("{status}");
                0
            }
            Some(Err(problem)) => {
                eprintln!("{problem}");
                1
            }
            None => {
                eprintln!("usage: login on | login off | login status");
                64
            }
        });
    }
    let status = launcher_plugins::run_command(arguments)?;
    if launcher_marketplace::changes_plugins(arguments) {
        bus::reload_launcher();
    }
    Some(status)
}

/// Text to open the panel with at launch, for measuring without the hotkey.
fn take_opening_query() -> Option<String> {
    let query = std::env::var("LAUNCHER_OPEN").ok()?;
    // Apps the launcher opens inherit its environment.
    // SAFETY: called before any other thread starts.
    unsafe { std::env::remove_var("LAUNCHER_OPEN") };
    Some(query)
}

fn main() -> ExitCode {
    let started = Instant::now();
    let opening_query = take_opening_query();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let status = run_command(&arguments).unwrap_or_else(|| run_app(started, opening_query));
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}

fn run_app(started: Instant, opening_query: Option<String>) -> i32 {
    log_file::start();
    let connection = bus::connect();
    if let Ok(connection) = &connection {
        match bus::claim(connection, BUNDLE_IDENTIFIER) {
            Ok(true) => {}
            // As when it's opened from an app menu while it runs.
            Ok(false) => {
                return match bus::ask(connection, Request::Open) {
                    Ok(()) => 0,
                    Err(problem) => {
                        log!("can't open the running launcher: {problem}");
                        1
                    }
                };
            }
            Err(problem) => log!("can't claim the launcher's name: {problem}"),
        }
    }

    let view = QtView::create(|event| with_panel(|panel| panel.handle(event)));
    let launcher = Launcher::start(Arc::new(|| {
        view::post(|| with_panel(Panel::results_changed));
    }));
    let desktop = connection.and_then(|connection| {
        bus::serve(&connection, |request| {
            view::post(move || with_panel(|panel| panel.asked(request)));
        });
        let hotkeys = Hotkeys::new(
            &connection,
            |id| {
                let id = id.to_owned();
                view::post(move || with_panel(|panel| panel.hotkey_pressed(&id)));
            },
            |problems| {
                view::post(move || with_panel(|panel| panel.show_problems(&problems)));
            },
        );
        let windows = Windows::new(&connection);
        bus::listen(connection);
        Ok((hotkeys?, windows))
    });
    let (hotkeys, windows) = desktop
        .inspect_err(|problem| log!("{problem}, so there are no hotkeys"))
        .ok()
        .unzip();
    PANEL.set(Some(Panel::new(launcher, view, hotkeys, windows.flatten())));
    with_panel(|panel| {
        panel.apply_settings();
        if let Some(query) = opening_query {
            panel.open_with(&query, started);
        }
    });
    let status = view::run();
    // Plugins finish what they're saving as they drop.
    PANEL.set(None);
    status
}
