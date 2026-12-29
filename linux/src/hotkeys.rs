//! Global hotkeys on Wayland, which only the compositor can offer: through KDE's KGlobalAccel
//! where it runs, or else the GlobalShortcuts portal. The portal lets an app suggest its keys only
//! the first time it asks for them, so there the desktop's settings have the last word.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::Connection;
use dbus::blocking::stdintf::org_freedesktop_dbus::Peer;
use dbus::message::MatchRule;
use launcher_core::{BUNDLE_IDENTIFIER, Hotkey, Key, log};

use crate::bus::{TIMEOUT, connect, describe};

/// A hotkey to register.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// Tells it apart from the others, in every version of the launcher.
    pub id: String,
    /// What it does, for the desktop's settings.
    pub title: String,
    pub hotkey: Hotkey,
    /// The setting that binds it, as the config file writes it, for messages.
    pub setting: String,
}

/// Called with a binding's id when its hotkey is pressed, on another thread.
pub type Pressed = fn(&str);
/// Called with why hotkeys don't work, once the user has answered the portal, on another thread.
pub type Refused = fn(Vec<String>);

pub enum Hotkeys {
    KGlobalAccel(KGlobalAccel),
    Portal {
        pressed: Pressed,
        refused: Refused,
        session: Option<PortalSession>,
    },
}

impl Hotkeys {
    /// Whichever service this desktop has. `listening` is for hearing hotkeys, before `listen`
    /// takes it.
    pub fn new(listening: &Connection, pressed: Pressed, refused: Refused) -> Result<Self, String> {
        let connection = connect()?;
        let running: Result<(bool,), _> = connection
            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
            .method_call(
                "org.freedesktop.DBus",
                "NameHasOwner",
                (KGlobalAccel::SERVICE,),
            );
        Ok(if matches!(running, Ok((true,))) {
            Self::KGlobalAccel(KGlobalAccel::new(connection, listening, pressed))
        } else {
            Self::Portal {
                pressed,
                refused,
                session: None,
            }
        })
    }

    /// Registers `bindings` in place of those from before; returns why any couldn't be.
    pub fn register(&mut self, bindings: Vec<Binding>) -> Vec<String> {
        match self {
            Self::KGlobalAccel(service) => service.register(&bindings),
            Self::Portal {
                pressed,
                refused,
                session,
            } => {
                // Ends the session before, which holds the same shortcuts.
                *session = None;
                match PortalSession::start(bindings, *pressed, *refused) {
                    Ok(started) => *session = Some(started),
                    Err(problem) => return vec![problem],
                }
                Vec::new()
            }
        }
    }
}

pub struct KGlobalAccel {
    connection: Connection,
    registered: Vec<String>,
}

impl KGlobalAccel {
    const SERVICE: &str = "org.kde.kglobalaccel";

    fn new(connection: Connection, listening: &Connection, pressed: Pressed) -> Self {
        let rule = MatchRule::new_signal("org.kde.kglobalaccel.Component", "globalShortcutPressed");
        let heard = listening.add_match(
            rule,
            move |(component, action, _time): (String, String, i64), _, _| {
                if component == BUNDLE_IDENTIFIER {
                    pressed(&action);
                }
                true
            },
        );
        if let Err(error) = heard {
            log!("can't hear hotkeys: {}", describe(&error));
        }
        Self {
            connection,
            registered: Vec::new(),
        }
    }

    fn call<R: dbus::arg::ReadAll, A: dbus::arg::AppendAll>(
        &self,
        method: &str,
        arguments: A,
    ) -> Result<R, String> {
        self.connection
            .with_proxy(Self::SERVICE, "/kglobalaccel", TIMEOUT)
            .method_call("org.kde.KGlobalAccel", method, arguments)
            .map_err(|error| describe(&error))
    }

    fn register(&mut self, bindings: &[Binding]) -> Vec<String> {
        // First, as a key may move from one hotkey to another.
        for id in std::mem::take(&mut self.registered) {
            if let Err(problem) =
                self.call::<(bool,), _>("unregister", (BUNDLE_IDENTIFIER, id.as_str()))
            {
                log!("can't give up the hotkey for {id}: {problem}");
            }
        }
        bindings
            .iter()
            .filter_map(|binding| {
                self.registered.push(binding.id.clone());
                let problem = self.register_one(binding).err()?;
                Some(format!("{}: {problem}.", binding.setting))
            })
            .collect()
    }

    fn register_one(&self, binding: &Binding) -> Result<(), String> {
        /// `SetPresent` and `NoAutoloading`: active now, with this key rather than the one it
        /// had before, so the config file decides.
        const FLAGS: u32 = 2 | 4;
        let action = vec![
            BUNDLE_IDENTIFIER,
            &binding.id,
            "Launcher",
            binding.title.as_str(),
        ];
        if binding.hotkey.shift
            && matches!(binding.hotkey.key, Key::Character(character) if character.is_ascii_digit())
        {
            return Err(
                "KDE sees shift with a digit as the symbol on that key, so leave out shift".into(),
            );
        }
        let key = qt_key(binding.hotkey);
        // KDE lets several apps have a key, and only one of them hears it.
        if let Some(holder) = self.holder(key) {
            return Err(format!("{holder} has this hotkey"));
        }
        self.call::<(), _>("doRegister", (&action,))?;
        // A key sequence is up to four keys pressed in turn.
        let (set,): (Vec<(Vec<i32>,)>,) = self.call(
            "setShortcutKeys",
            (action, vec![(vec![key, 0, 0, 0],)], FLAGS),
        )?;
        if set.iter().any(|(keys,)| keys.first() == Some(&key)) {
            Ok(())
        } else {
            Err("KDE refused this hotkey".into())
        }
    }

    /// The name of another app that has `key`.
    fn holder(&self, key: i32) -> Option<String> {
        type Shortcut = (
            String,
            String,
            String,
            String,
            String,
            String,
            Vec<i32>,
            Vec<i32>,
        );
        let (holders,): (Vec<Shortcut>,) = self.call("getGlobalShortcutsByKey", (key,)).ok()?;
        holders
            .into_iter()
            .find(|shortcut| shortcut.2 != BUNDLE_IDENTIFIER)
            .map(|shortcut| shortcut.3)
    }
}

impl Drop for KGlobalAccel {
    /// KDE would otherwise keep the hotkeys from other apps after the launcher quits.
    fn drop(&mut self) {
        for id in &self.registered {
            let action = vec![BUNDLE_IDENTIFIER, id, "", ""];
            if let Err(problem) = self.call::<(), _>("setInactive", (action,)) {
                log!("can't give up the hotkey for {id}: {problem}");
            }
        }
    }
}

/// `hotkey` as Qt numbers keys, the modifiers in the high bits.
fn qt_key(hotkey: Hotkey) -> i32 {
    let key = match hotkey.key {
        Key::Left => 0x0100_0012,
        Key::Up => 0x0100_0013,
        Key::Right => 0x0100_0014,
        Key::Down => 0x0100_0015,
        Key::Return => 0x0100_0004,
        // Above Return, where a Mac's delete key is.
        Key::Delete => 0x0100_0003,
        Key::Space => 0x20,
        // Letters and digits only, so ASCII.
        Key::Character(character) => u32::from(character.to_ascii_uppercase()).cast_signed(),
    };
    [
        (hotkey.shift, 0x0200_0000),
        (hotkey.control, 0x0400_0000),
        (hotkey.option, 0x0800_0000),
        (hotkey.command, 0x1000_0000),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(key, |key, (_, modifier)| key | modifier)
}

/// `hotkey` as the portal's `preferred_trigger` names keys.
fn portal_trigger(hotkey: Hotkey) -> String {
    let key = match hotkey.key {
        Key::Left => "Left".into(),
        Key::Up => "Up".into(),
        Key::Right => "Right".into(),
        Key::Down => "Down".into(),
        Key::Return => "Return".into(),
        Key::Delete => "BackSpace".into(),
        Key::Space => "space".into(),
        Key::Character(character) => character.to_string(),
    };
    [
        (hotkey.control, "CTRL"),
        (hotkey.option, "ALT"),
        (hotkey.shift, "SHIFT"),
        (hotkey.command, "LOGO"),
    ]
    .into_iter()
    .filter_map(|(held, name)| held.then_some(name))
    .chain([key.as_str()])
    .collect::<Vec<_>>()
    .join("+")
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// The shortcuts bound through the portal, until it's dropped. On a connection of its own, as the
/// portal ends a session with its connection.
pub struct PortalSession {
    /// The connection's name on the bus.
    name: String,
    ended: Arc<AtomicBool>,
}

impl PortalSession {
    /// Binds in the background, as the portal may ask the user first.
    fn start(bindings: Vec<Binding>, pressed: Pressed, refused: Refused) -> Result<Self, String> {
        let connection = connect()?;
        let name = connection.unique_name().to_string();
        let ended = Arc::new(AtomicBool::new(false));
        std::thread::spawn({
            let ended = ended.clone();
            move || {
                if let Err(problem) = bind(&connection, &bindings, pressed, &ended) {
                    refused(vec![format!(
                        "{problem}. Bind `launcher toggle` to a key in the desktop's settings \
                         instead."
                    )]);
                    return;
                }
                while !ended.load(Ordering::Relaxed)
                    && connection.process(Duration::from_secs(60 * 60)).is_ok()
                {}
            }
        });
        Ok(Self { name, ended })
    }
}

impl Drop for PortalSession {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
        // Any message wakes its thread, which then lets go of the connection.
        let woken = connect().and_then(|other| {
            other
                .with_proxy(self.name.as_str(), "/", TIMEOUT)
                .ping()
                .map_err(|error| describe(&error))
        });
        if let Err(problem) = woken {
            log!("can't end the hotkeys' portal session: {problem}");
        }
    }
}

fn text(value: &str) -> Variant<Box<dyn RefArg>> {
    Variant(Box::new(value.to_owned()))
}

/// Binds `bindings` through the portal, waiting for the user's answer; then `pressed` hears of
/// each press while the connection is processed.
fn bind(
    connection: &Connection,
    bindings: &[Binding],
    pressed: Pressed,
    ended: &AtomicBool,
) -> Result<(), String> {
    let portal = connection.with_proxy(PORTAL, PORTAL_PATH, TIMEOUT);
    // Names the app, which the portal can't tell for one outside a sandbox.
    let registered: Result<(), _> = portal.method_call(
        "org.freedesktop.host.portal.Registry",
        "Register",
        (BUNDLE_IDENTIFIER, PropMap::new()),
    );
    if let Err(error) = registered {
        log!("the portal doesn't know the launcher: {}", describe(&error));
    }
    let created = request(connection, "create", ended, |options| {
        let mut options = options;
        options.insert("session_handle_token".into(), text("launcher"));
        portal.method_call(SHORTCUTS, "CreateSession", (options,))
    })?;
    let session = created
        .get("session_handle")
        .and_then(|handle| handle.0.as_str())
        .ok_or("the portal gave no session")?
        .to_owned();
    connection
        .add_match(
            MatchRule::new_signal(SHORTCUTS, "Activated"),
            move |(_session, id): (dbus::Path, String), _, _| {
                pressed(&id);
                true
            },
        )
        .map_err(|error| describe(&error))?;
    let shortcuts: Vec<(&str, PropMap)> = bindings
        .iter()
        .map(|binding| {
            let mut described = PropMap::new();
            described.insert("description".into(), text(&binding.title));
            described.insert(
                "preferred_trigger".into(),
                text(&portal_trigger(binding.hotkey)),
            );
            (binding.id.as_str(), described)
        })
        .collect();
    request(connection, "bind", ended, |options| {
        let session = dbus::Path::from(session);
        portal.method_call(
            SHORTCUTS,
            "BindShortcuts",
            (session, shortcuts, "", options),
        )
    })?;
    Ok(())
}

/// Calls the portal with the options that name the request, then waits for its answer.
fn request(
    connection: &Connection,
    token: &str,
    ended: &AtomicBool,
    call: impl FnOnce(PropMap) -> Result<(dbus::Path<'static>,), dbus::Error>,
) -> Result<PropMap, String> {
    let sender = connection
        .unique_name()
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
    let answer = Arc::new(std::sync::Mutex::new(None));
    // Before the call, or a quick answer would be missed.
    let listening = connection
        .add_match(
            MatchRule::new_signal("org.freedesktop.portal.Request", "Response").with_path(path),
            {
                let answer = answer.clone();
                move |response: (u32, PropMap), _, _| {
                    if let Ok(mut answer) = answer.lock() {
                        *answer = Some(response);
                    }
                    false
                }
            },
        )
        .map_err(|error| describe(&error))?;
    let mut options = PropMap::new();
    options.insert("handle_token".into(), text(token));
    if let Err(error) = call(options) {
        if let Err(error) = connection.remove_match(listening) {
            log!("can't stop waiting for the portal: {}", describe(&error));
        }
        return Err(format!(
            "This desktop has no global hotkeys for apps ({})",
            describe(&error)
        ));
    }
    while !ended.load(Ordering::Relaxed) {
        // Before waiting, as the answer may have come during the call.
        let answered = answer.lock().ok().and_then(|mut answer| answer.take());
        match answered {
            Some((0, results)) => return Ok(results),
            Some(_) => return Err("The desktop didn't bind the hotkeys".into()),
            None => {}
        }
        connection
            .process(Duration::from_secs(60 * 60))
            .map_err(|error| describe(&error))?;
    }
    Err("the settings changed meanwhile".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_become_the_desktops_keys() -> Result<(), String> {
        for (text, qt, trigger) in [
            ("meta+space", 0x1000_0020, "LOGO+space"),
            ("ctrl+alt+left", 0x0d00_0012, "CTRL+ALT+Left"),
            ("ctrl+alt+delete", 0x0d00_0003, "CTRL+ALT+BackSpace"),
            ("ctrl+shift+k", 0x0600_004b, "CTRL+SHIFT+k"),
        ] {
            let hotkey: Hotkey = text.parse()?;
            assert_eq!(qt_key(hotkey), qt, "{text}");
            assert_eq!(portal_trigger(hotkey), trigger);
        }
        Ok(())
    }
}
