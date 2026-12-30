//! Secrets such as API tokens, kept in the platform's secret store rather than the config file:
//! the login keychain on macOS, as generic passwords of the app's bundle identifier, and on Linux
//! the Secret Service, which KWallet and GNOME Keyring provide. Plugins read them when they need them, so none stays in memory.

use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::OnceLock;

use zeroize::Zeroizing;

/// Whether a secret is stored as `name`, without reading it, so nothing asks for access.
pub use store::is_stored;
/// The secret stored as `name`, or `None` without one. May wait for the user to give access or
/// unlock the store, so never call it on the UI thread.
pub use store::read;
/// Removes the secret stored as `name`; returns whether there was one.
pub use store::remove;
/// Stores a secret as `name`, in place of one already there. May wait for the user, as `read`.
pub use store::set;

#[cfg(target_os = "macos")]
const EXAMPLE: &str = "pbpaste | Launcher secret set kagi.token";
#[cfg(not(target_os = "macos"))]
const EXAMPLE: &str = "wl-paste | launcher secret set kagi.token";

/// The commands `run_command` runs, each with what it does.
pub const COMMANDS: [(&str, &str); 2] = [
    (
        "secret set NAME",
        "store a plugin's secret, such as kagi.token, read from stdin",
    ),
    ("secret remove NAME", "remove a secret"),
];

/// Runs `secret` commands, which every shell shares: `secret set NAME` reads the secret from
/// stdin, so it never lands in shell history, and `secret remove NAME`. `names` gives the
/// secrets plugins read; one no plugin reads any more can still be removed. `None` when the arguments aren't a command, so the UI starts; else the exit
/// status.
#[expect(
    clippy::disallowed_macros,
    reason = "a command's messages go to its terminal, not the log"
)]
pub fn run_command(arguments: &[String], names: impl Fn() -> Vec<String>) -> Option<i32> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["secret", command @ ..] = arguments.as_slice() else {
        return None;
    };
    let (name, result) = match command {
        ["set", name] if names().iter().any(|known| known == name) => (
            *name,
            read_stdin(name).and_then(|secret| store::set(name, &secret).map(|()| "stored")),
        ),
        ["remove", name] => (
            *name,
            store::remove(name).map(|removed| if removed { "removed" } else { "not stored" }),
        ),
        _ => {
            eprintln!(
                "usage: secret set NAME | secret remove NAME\n  NAME is one of {}; set reads \
                 the secret from stdin, as in `{EXAMPLE}`",
                names().join(", ")
            );
            return Some(64);
        }
    };
    Some(match result {
        Ok(done) => {
            println!("{name}: {done}");
            0
        }
        Err(error) => {
            eprintln!("{name}: {error}");
            1
        }
    })
}

/// The first line of stdin, prompting with echo off when it's a terminal, so the secret isn't
/// left on screen.
#[expect(
    clippy::disallowed_macros,
    reason = "the prompt goes to the terminal, not the log"
)]
fn read_stdin(name: &str) -> Result<Zeroizing<String>, String> {
    let stdin = io::stdin();
    let echo = if stdin.is_terminal() {
        eprint!("{name}: ");
        io::stderr()
            .flush()
            .map_err(|error| format!("can't prompt: {error}"))?;
        Echo::off()
    } else {
        None
    };
    let mut line = Zeroizing::new(String::new());
    let read = stdin.lock().read_line(&mut line);
    if echo.is_some() {
        drop(echo);
        eprintln!();
    }
    read.map_err(|error| format!("can't read stdin: {error}"))?;
    let secret = line.trim();
    if secret.is_empty() {
        return Err("nothing on stdin, so nothing stored".into());
    }
    Ok(Zeroizing::new(secret.to_owned()))
}

/// The terminal's settings before echo went off, put back on drop, or by `interrupted` should
/// Ctrl-C or a kill end the process first.
static SAVED: OnceLock<libc::termios> = OnceLock::new();

/// Echo turned off on the terminal on stdin while it lives.
struct Echo;

const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

impl Echo {
    /// `None` when stdin's settings can't be changed, so echo stays on.
    fn off() -> Option<Self> {
        // SAFETY: `termios` is plain data that `tcgetattr` fills on success; `interrupted` only
        // makes calls that are safe in a signal handler.
        unsafe {
            let mut settings: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut settings) != 0 {
                return None;
            }
            let saved = *SAVED.get_or_init(|| settings);
            for signal in SIGNALS {
                libc::signal(signal, interrupted as *const () as libc::sighandler_t);
            }
            settings.c_lflag &= !libc::ECHO;
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &settings) != 0 {
                restore(&saved);
                return None;
            }
        }
        Some(Self)
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        if let Some(saved) = SAVED.get() {
            // SAFETY: as in `off`.
            unsafe { restore(saved) };
        }
    }
}

/// Puts back the terminal's settings and the signals' default handling.
///
/// # Safety
///
/// Only calls functions that are safe in a signal handler.
unsafe fn restore(saved: &libc::termios) {
    unsafe {
        libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, saved);
        for signal in SIGNALS {
            libc::signal(signal, libc::SIG_DFL);
        }
    }
}

/// Puts the terminal back, then lets the signal end the process as it would have.
extern "C" fn interrupted(signal: libc::c_int) {
    if let Some(saved) = SAVED.get() {
        // SAFETY: `restore` and `raise` are safe in a signal handler.
        unsafe {
            restore(saved);
            libc::raise(signal);
        }
    }
}

#[cfg(target_os = "macos")]
mod store {
    use std::ptr;

    use launcher_core::BUNDLE_IDENTIFIER;
    use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
    use objc2_security::{
        SecCopyErrorMessageString, SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate,
        errSecDuplicateItem, errSecItemNotFound, errSecSuccess, kSecAttrAccount, kSecAttrService,
        kSecClass, kSecClassGenericPassword, kSecMatchLimit, kSecMatchLimitOne, kSecReturnData,
        kSecValueData,
    };
    use zeroize::Zeroizing;

    /// A dictionary naming `name`'s item, with `more` keys and values.
    fn item(
        name: &str,
        more: &[(&CFString, &CFType)],
    ) -> CFRetained<CFDictionary<CFString, CFType>> {
        let service = CFString::from_str(BUNDLE_IDENTIFIER);
        let account = CFString::from_str(name);
        // SAFETY: Security's constants, valid for the life of the process.
        let (class, generic, service_key, account_key) = unsafe {
            (
                kSecClass,
                kSecClassGenericPassword,
                kSecAttrService,
                kSecAttrAccount,
            )
        };
        let keys: Vec<&CFString> = [class, service_key, account_key]
            .into_iter()
            .chain(more.iter().map(|(key, _)| *key))
            .collect();
        let values: Vec<&CFType> = [generic.as_ref(), service.as_ref(), account.as_ref()]
            .into_iter()
            .chain(more.iter().map(|(_, value)| *value))
            .collect();
        CFDictionary::from_slices(&keys, &values)
    }

    fn failure(doing: &str, status: i32) -> String {
        // SAFETY: a null `reserved`, as documented.
        let message = unsafe { SecCopyErrorMessageString(status, ptr::null_mut()) };
        match message {
            Some(message) => format!("can't {doing} the keychain: {message}"),
            None => format!("can't {doing} the keychain: error {status}"),
        }
    }

    pub fn read(name: &str) -> Result<Option<Zeroizing<String>>, String> {
        // SAFETY: Security's constants, valid for the life of the process.
        let (return_data, match_limit, one) =
            unsafe { (kSecReturnData, kSecMatchLimit, kSecMatchLimitOne) };
        let query = item(
            name,
            &[
                (return_data, CFBoolean::new(true).as_ref()),
                (match_limit, one.as_ref()),
            ],
        );
        let mut found: *const CFType = ptr::null();
        // SAFETY: `found` receives a +1 retained CFData on success, owned by `CFRetained` below.
        let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut found) };
        if status == errSecItemNotFound {
            return Ok(None);
        }
        if status != errSecSuccess {
            return Err(failure("read from", status));
        }
        let found = ptr::NonNull::new(found.cast_mut())
            .ok_or_else(|| "the keychain returned nothing".to_owned())?;
        // SAFETY: see above.
        let found = unsafe { CFRetained::from_raw(found) };
        let data = found
            .downcast::<CFData>()
            .map_err(|_| "the keychain returned something other than data".to_owned())?;
        String::from_utf8(data.to_vec())
            .map(|secret| Some(Zeroizing::new(secret)))
            .map_err(|error| {
                let _discard = Zeroizing::new(error.into_bytes());
                format!("the keychain's {name} isn't UTF-8")
            })
    }

    pub fn is_stored(name: &str) -> Result<bool, String> {
        // SAFETY: the dictionary is well formed, and no result is asked for.
        match unsafe { SecItemCopyMatching(item(name, &[]).as_opaque(), ptr::null_mut()) } {
            status if status == errSecSuccess => Ok(true),
            status if status == errSecItemNotFound => Ok(false),
            status => Err(failure("search", status)),
        }
    }

    pub fn set(name: &str, secret: &str) -> Result<(), String> {
        let data = CFData::from_bytes(secret.as_bytes());
        // SAFETY: Security's constant, valid for the life of the process.
        let value_key = unsafe { kSecValueData };
        let value: (&CFString, &CFType) = (value_key, data.as_ref());
        // SAFETY: the dictionaries are well formed, and no result is asked for.
        let status = unsafe { SecItemAdd(item(name, &[value]).as_opaque(), ptr::null_mut()) };
        let status = if status == errSecDuplicateItem {
            let update = CFDictionary::<CFString, CFType>::from_slices(&[value.0], &[value.1]);
            // SAFETY: as above.
            unsafe { SecItemUpdate(item(name, &[]).as_opaque(), update.as_opaque()) }
        } else {
            status
        };
        if status == errSecSuccess {
            Ok(())
        } else {
            Err(failure("write to", status))
        }
    }

    pub fn remove(name: &str) -> Result<bool, String> {
        // SAFETY: the dictionary is well formed.
        match unsafe { SecItemDelete(item(name, &[]).as_opaque()) } {
            status if status == errSecSuccess => Ok(true),
            status if status == errSecItemNotFound => Ok(false),
            status => Err(failure("remove from", status)),
        }
    }
}

#[cfg(target_os = "linux")]
mod store {
    use std::collections::HashMap;

    use dbus_secret_service::{Collection, EncryptionType, Error, Item, SecretService};
    use launcher_core::BUNDLE_IDENTIFIER;
    use zeroize::Zeroizing;

    /// How long to wait for the user to unlock the store, so a prompt left open doesn't hold a
    /// plugin's thread for good.
    const PROMPT_SECONDS: u64 = 120;

    /// Connects for one operation, so nothing stays resident. Uses Diffie-Hellman session
    /// encryption so secrets don't cross the D-Bus session bus in plaintext.
    fn connect() -> Result<SecretService, String> {
        SecretService::connect_with_max_prompt_timeout(EncryptionType::Dh, PROMPT_SECONDS)
            .map_err(|error| failure("reach", error))
    }

    fn attributes(name: &str) -> HashMap<&str, &str> {
        HashMap::from([("service", BUNDLE_IDENTIFIER), ("account", name)])
    }

    /// Every item stored as `name`, locked or not: one in each wallet that holds it.
    fn items<'a>(service: &'a SecretService, name: &str) -> Result<Vec<Item<'a>>, String> {
        let found = service
            .search_items(attributes(name))
            .map_err(|error| failure("search", error))?;
        Ok(found.unlocked.into_iter().chain(found.locked).collect())
    }

    fn failure(doing: &str, error: Error) -> String {
        match error {
            Error::Prompt => "the wallet or keyring is still locked".into(),
            Error::Dbus(error)
                if matches!(
                    error.name(),
                    Some(
                        "org.freedesktop.DBus.Error.ServiceUnknown"
                            | "org.freedesktop.DBus.Error.NameHasNoOwner"
                    )
                ) =>
            {
                "nothing stores secrets here: turn on KWallet or GNOME Keyring".into()
            }
            error => format!("can't {doing} the wallet or keyring: {error}"),
        }
    }

    pub fn read(name: &str) -> Result<Option<Zeroizing<String>>, String> {
        let service = connect()?;
        let Some(item) = items(&service, name)?.into_iter().next() else {
            return Ok(None);
        };
        let secret = item
            .unlock()
            .and_then(|()| item.get_secret())
            .map_err(|error| failure("read from", error))?;
        // KWallet saves a new item's name before its secret, so a crash can leave an empty one,
        // which `set` never stores.
        String::from_utf8(secret)
            .map(|secret| {
                let secret = Zeroizing::new(secret);
                (!secret.is_empty()).then_some(secret)
            })
            .map_err(|error| {
                let _discard = Zeroizing::new(error.into_bytes());
                format!("the stored {name} isn't UTF-8")
            })
    }

    pub fn is_stored(name: &str) -> Result<bool, String> {
        Ok(!items(&connect()?, name)?.is_empty())
    }

    pub fn set(name: &str, secret: &str) -> Result<(), String> {
        let service = connect()?;
        store(&service, name, secret).map_err(|error| failure("write to", error))
    }

    fn store(service: &SecretService, name: &str, secret: &str) -> Result<(), Error> {
        let collection = default_collection(service)?;
        collection.unlock()?;
        let label = format!("Launcher: {name}");
        let replace = true;
        collection
            .create_item(
                &label,
                attributes(name),
                secret.as_bytes(),
                replace,
                "text/plain",
            )
            .map(|_| ())
    }

    /// The wallet or keyring new secrets go in, which the service offers to create for a user who
    /// has none.
    fn default_collection(service: &SecretService) -> Result<Collection<'_>, Error> {
        match service.get_default_collection() {
            Err(Error::NoResult) => service.create_collection("Default", "default"),
            found => found,
        }
    }

    pub fn remove(name: &str) -> Result<bool, String> {
        let service = connect()?;
        let items = items(&service, name)?;
        for item in &items {
            item.unlock()
                .and_then(|()| item.delete())
                .map_err(|error| failure("remove from", error))?;
        }
        Ok(!items.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_arguments_start_the_app() {
        let run = |arguments: &[&str]| {
            let arguments: Vec<String> =
                arguments.iter().map(|&argument| argument.into()).collect();
            run_command(&arguments, || vec!["kagi.token".into()])
        };
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["config", "init"]), None);
        assert_eq!(run(&["secret"]), Some(64));
        assert_eq!(run(&["secret", "set"]), Some(64));
        assert_eq!(run(&["secret", "set", "kagi"]), Some(64), "an unknown name");
        assert_eq!(run(&["secret", "show", "kagi.token"]), Some(64));
        assert_eq!(
            run(&["secret", "set", "kagi.token", "token"]),
            Some(64),
            "no secret in arguments"
        );
    }

    /// Writes to the user's own store, so it only runs when asked for.
    #[test]
    #[ignore = "needs an unlocked secret store"]
    fn a_secret_is_stored_replaced_and_removed() -> Result<(), String> {
        let name = "test.token";
        assert!(!is_stored(name)?);
        assert_eq!(read(name)?, None);

        store::set(name, "first")?;
        store::set(name, "second")?;
        assert!(is_stored(name)?);
        assert_eq!(read(name)?.as_deref().map(String::as_str), Some("second"));

        assert!(remove(name)?);
        assert!(!is_stored(name)?);
        assert!(!remove(name)?, "nothing left to remove");
        Ok(())
    }
}
