//! The session bus: the name that keeps one launcher running, what other processes ask of it,
//! and what it asks of the desktop.

use std::path::Path;
use std::time::Duration;

use dbus::blocking::Connection;
use dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply;
use dbus::channel::Sender;
use dbus::message::MatchRule;
use launcher_core::{BUNDLE_IDENTIFIER, log};
use serde::Serialize;
use serde::de::DeserializeOwned;

const PATH: &str = "/dev/dewet/launcher";
/// The settings window's name on the bus.
pub const SETTINGS: &str = "dev.dewet.launcher.settings";
/// What brings the settings window to the front, with an activation token.
pub const RAISE: &str = "Raise";
/// The desktop's services answer at once; one that doesn't mustn't stall the panel.
pub const TIMEOUT: Duration = Duration::from_secs(1);

/// What another process asks the running launcher to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Open,
    /// Opens the panel, or hides it.
    Toggle,
    /// Reads the settings again, after another process changed them.
    Reload,
}

impl Request {
    const ALL: [Self; 3] = [Self::Open, Self::Toggle, Self::Reload];

    fn method(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Toggle => "Toggle",
            Self::Reload => "Reload",
        }
    }
}

pub fn connect() -> Result<Connection, String> {
    Connection::new_session().map_err(|error| format!("no session bus: {}", describe(&error)))
}

pub fn describe(error: &dbus::Error) -> String {
    error.message().unwrap_or("unknown error").to_owned()
}

/// Makes this process the one `name` reaches: `BUNDLE_IDENTIFIER` for the launcher. False when
/// another already is.
pub fn claim(connection: &Connection, name: &str) -> Result<bool, String> {
    connection
        .request_name(name, false, false, true)
        .map(|reply| reply == RequestNameReply::PrimaryOwner)
        .map_err(|error| describe(&error))
}

/// Hands each request that arrives to `asked`, on the thread `listen` starts.
pub fn serve(connection: &Connection, asked: fn(Request)) {
    for request in Request::ALL {
        let rule = MatchRule::new_method_call()
            .with_path(PATH)
            .with_interface(BUNDLE_IDENTIFIER)
            .with_member(request.method());
        dbus::channel::MatchingReceiver::start_receive(
            connection,
            rule,
            Box::new(move |message, connection| {
                asked(request);
                if connection.send(message.method_return()).is_err() {
                    log!("can't answer {} on the session bus", request.method());
                }
                true
            }),
        );
    }
}

/// Answers each call of `method`, whose argument and result are JSON, on the thread `listen`
/// starts. `None` answers with nothing.
pub fn answer<Question: DeserializeOwned, Answer: Serialize>(
    connection: &Connection,
    method: &'static str,
    mut decide: impl FnMut(Question) -> Option<Answer> + Send + 'static,
) {
    let rule = MatchRule::new_method_call()
        .with_path(PATH)
        .with_interface(BUNDLE_IDENTIFIER)
        .with_member(method);
    dbus::channel::MatchingReceiver::start_receive(
        connection,
        rule,
        Box::new(move |message, connection| {
            let question = message.read1::<&str>().map_err(|error| error.to_string());
            let decided = question
                .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
                .and_then(|question| {
                    decide(question)
                        .map(|answer| serde_json::to_string(&answer))
                        .transpose()
                        .map_err(|error| error.to_string())
                })
                .unwrap_or_else(|problem| {
                    log!("can't answer {method}: {problem}");
                    None
                });
            let reply = message.method_return().append1(decided.unwrap_or_default());
            if connection.send(reply).is_err() {
                log!("can't answer {method} on the session bus");
            }
            true
        }),
    );
}

/// Whether a program with the name `service` runs.
pub fn has_owner(connection: &Connection, service: &str) -> bool {
    let running: Result<(bool,), _> = connection
        .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
        .method_call("org.freedesktop.DBus", "NameHasOwner", (service,));
    matches!(running, Ok((true,)))
}

/// Takes the connection's messages for the life of the process, on a thread of its own. The
/// thread owns it, as it would also take the answers to calls another thread made on it.
pub fn listen(connection: Connection) {
    std::thread::spawn(move || {
        while let Ok(_handled) = connection.process(Duration::from_secs(60 * 60)) {}
        log!("the session bus is gone, so hotkeys and `launcher toggle` stop working");
    });
}

/// Asks the running launcher; fails when there's none.
pub fn ask(connection: &Connection, request: Request) -> Result<(), String> {
    connection
        .with_proxy(BUNDLE_IDENTIFIER, PATH, Duration::from_secs(5))
        .method_call(BUNDLE_IDENTIFIER, request.method(), ())
        .map_err(|error| match error.name() {
            Some("org.freedesktop.DBus.Error.ServiceUnknown") => "launcher isn't running".into(),
            _ => describe(&error),
        })
}

/// Has the running launcher, if there is one, read the settings again.
pub fn reload_launcher() {
    let asked = connect().and_then(|connection| ask(&connection, Request::Reload));
    if let Err(problem) = asked {
        // Usually because none runs, which then has nothing to reload.
        log!("not reloading: {problem}");
    }
}

/// Brings the settings window that's open to the front, with the activation token `token`.
pub fn raise_settings(connection: &Connection, token: &str) -> Result<(), String> {
    let question = serde_json::to_string(token).map_err(|error| error.to_string())?;
    connection
        .with_proxy(SETTINGS, PATH, Duration::from_secs(5))
        .method_call(BUNDLE_IDENTIFIER, RAISE, (question,))
        .map(|(_answer,): (String,)| ())
        .map_err(|error| describe(&error))
}

/// Selects the file at `path` in the file manager.
pub fn reveal(path: &Path) -> Result<(), String> {
    let address = url::Url::from_file_path(path)
        .map_err(|()| format!("{} isn't a full path", path.display()))?;
    connect()?
        .with_proxy(
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            Duration::from_secs(20),
        )
        .method_call(
            "org.freedesktop.FileManager1",
            "ShowItems",
            (vec![address.as_str()], ""),
        )
        .map_err(|error| describe(&error))
}
