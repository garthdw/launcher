use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;

type Tested = Result<(), Box<dyn Error>>;

const MANIFEST: &str = "name = \"ping\"\nexec = \"ping.sh\"\n[[provider]]\nid = \"a\"\n";

#[derive(Clone)]
enum Answer {
    Body(Vec<u8>),
    Redirect(String),
}

thread_local! {
    static REMOVED_SECRETS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn remove_secret(name: &str) -> Result<bool, String> {
    REMOVED_SECRETS.with_borrow_mut(|removed| removed.push(name.to_owned()));
    Ok(true)
}

/// A registry on this machine, with what it answers by path, and a config folder.
struct Registry {
    marketplace: Marketplace,
    address: String,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
    /// How many requests it answered with "304 Not Modified".
    unchanged: Arc<AtomicUsize>,
    folder: tempfile::TempDir,
}

impl Marketplace {
    fn is_check_due(&self) -> bool {
        self.check_due(self.last_check().as_ref())
    }

    fn last_notice(&self) -> Result<Option<Notice>, String> {
        Ok(self.notice(self.last_check(), self.turned_off()?.len()))
    }

    fn install_pin(&self, pin: &Pin) -> Result<Manifest, String> {
        self.install(&self.download(pin)?)
    }
}

impl Registry {
    fn start() -> Result<Self, Box<dyn Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = format!("http://{}", listener.local_addr()?);
        let answers = Arc::new(Mutex::new(HashMap::new()));
        let serving = answers.clone();
        let unchanged = Arc::new(AtomicUsize::new(0));
        let counting = unchanged.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request = lines.next().unwrap_or_default();
                let known = lines
                    .take_while(|line| !line.is_empty())
                    .filter_map(|line| {
                        let (name, value) = line.split_once(": ")?;
                        name.eq_ignore_ascii_case("if-none-match")
                            .then(|| value.to_owned())
                    })
                    .last();
                let path = request.split(' ').nth(1).unwrap_or_default();
                let answer = serving
                    .lock()
                    .ok()
                    .and_then(|answers| answers.get(path).cloned());
                let (head, body) = match answer {
                    Some(Answer::Body(body)) => {
                        let mut hasher = DefaultHasher::new();
                        body.hash(&mut hasher);
                        let etag = format!("\"{:x}\"", hasher.finish());
                        if known.as_ref() == Some(&etag) {
                            counting.fetch_add(1, Ordering::Relaxed);
                            ("304 Not Modified".to_owned(), Vec::new())
                        } else {
                            (format!("200 OK\r\nETag: {etag}"), body)
                        }
                    }
                    Some(Answer::Redirect(to)) => {
                        (format!("302 Found\r\nLocation: {to}"), Vec::new())
                    }
                    None => ("404 Not Found".to_owned(), Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                // A client that hangs up early fails its own test.
                if stream.write_all(head.as_bytes()).is_ok() {
                    let _hung_up = stream.write_all(&body);
                }
            }
        });
        let folder = tempfile::tempdir()?;
        Ok(Self {
            marketplace: Marketplace {
                index_url: format!("{address}/index.json"),
                directory: folder.path().to_owned(),
                cache: folder.path().join("cache"),
                remove_secret,
            },
            address,
            answers,
            unchanged,
            folder,
        })
    }

    fn serve(&self, path: &str, answer: Answer) {
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(path.to_owned(), answer);
        }
    }

    /// Publishes `ping` with these files, returning the pin a review of them would give.
    fn publish(&self, manifest: &str, script: &str) -> Result<Pin, Box<dyn Error>> {
        let reviewed = tempfile::tempdir()?;
        fs::write(reviewed.path().join("plugin.toml"), manifest)?;
        let path = reviewed.path().join("ping.sh");
        fs::write(&path, script)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        self.serve(
            "/ping.tar.gz",
            Answer::Body(packed(&[
                ("./plugin.toml", manifest, 0o644),
                ("./ping.sh", script, 0o755),
            ])?),
        );
        Ok(Pin {
            name: "ping".into(),
            source: "https://github.com/garthdw/launcher-plugins/tree/0123456/plugins/ping".into(),
            archive: format!("{}/ping.tar.gz", self.address),
            sha256: tree::hash(reviewed.path())?,
        })
    }

    fn plugin(&self) -> PathBuf {
        self.folder.path().join("plugins/ping")
    }

    fn script(&self) -> io::Result<String> {
        fs::read_to_string(self.plugin().join("ping.sh"))
    }
}

/// An archive of files by path, contents and mode.
fn packed(files: &[(&str, &str, u32)]) -> io::Result<Vec<u8>> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, contents, mode) in files {
        let mut header = tar::Header::new_ustar();
        // By hand, since `set_path` refuses the `..` a hostile archive has.
        header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        header.set_size(contents.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        builder.append(&header, contents.as_bytes())?;
    }
    builder.into_inner()?.finish()
}

#[test]
fn installs_updates_and_removes() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let first = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&first)?;
    assert_eq!(registry.script()?, "one");
    assert_eq!(
        marketplace.installed("ping")?,
        Installed::Managed(first.sha256.clone())
    );
    assert_eq!(marketplace.locked()?, [first]);

    // Left by an install that was cut short.
    fs::create_dir(registry.folder.path().join("plugins/.installing-old"))?;
    let second = registry.publish(MANIFEST, "two")?;
    marketplace.install_pin(&second)?;
    assert_eq!(registry.script()?, "two");
    assert_eq!(marketplace.locked()?, [second]);
    let mut left: Vec<_> = fs::read_dir(registry.folder.path().join("plugins"))?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()?;
    left.sort();
    assert_eq!(left, [".lock", "ping"], "nothing staged is left");

    marketplace.remove("ping")?;
    assert_eq!(marketplace.installed("ping")?, Installed::Missing);
    assert_eq!(marketplace.locked()?, []);
    assert!(marketplace.remove("ping").is_err());
    Ok(())
}

#[test]
fn removing_a_plugin_removes_the_secrets_it_declares() -> Tested {
    let registry = Registry::start()?;
    let manifest = format!(
        "{MANIFEST}[[setting]]\nkey = \"token\"\ntitle = \"Token\"\ntype = \"secret\"\n\
         [[setting]]\nkey = \"site\"\ntitle = \"Site\"\ntype = \"string\"\ndefault = \"\"\n"
    );
    let pin = registry.publish(&manifest, "one")?;
    registry.marketplace.install_pin(&pin)?;
    registry
        .marketplace
        .install_pin(&registry.publish(&manifest, "two")?)?;
    assert!(
        REMOVED_SECRETS.with_borrow(Vec::is_empty),
        "an update keeps them"
    );
    registry.marketplace.remove("ping")?;
    assert_eq!(REMOVED_SECRETS.take(), ["ping.token"]);
    Ok(())
}

#[test]
fn files_other_than_those_reviewed_leave_the_installed_version() -> Tested {
    let registry = Registry::start()?;
    let first = registry.publish(MANIFEST, "one")?;
    registry.marketplace.install_pin(&first)?;
    let reviewed = registry.publish(MANIFEST, "two")?;
    registry.publish(MANIFEST, "tampered")?;
    let refused = registry.marketplace.install_pin(&reviewed);
    assert!(refused.is_err_and(|problem| problem.contains("isn't the version that was reviewed")));
    assert_eq!(registry.script()?, "one");
    assert_eq!(registry.marketplace.locked()?, [first]);
    Ok(())
}

#[test]
fn a_users_own_or_edited_plugin_is_never_replaced() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    fs::create_dir_all(registry.plugin())?;
    assert!(marketplace.install_pin(&pin).is_err());
    assert!(marketplace.remove("ping").is_err());
    fs::remove_dir(registry.plugin())?;

    marketplace.install_pin(&pin)?;
    fs::write(registry.plugin().join(".DS_Store"), "Finder's")?;
    assert_eq!(
        marketplace.installed("ping")?,
        Installed::Managed(pin.sha256.clone())
    );
    fs::write(registry.plugin().join("ping.sh"), "mine")?;
    assert!(marketplace.install_pin(&pin).is_err());
    assert!(marketplace.remove("ping").is_err());
    assert_eq!(registry.script()?, "mine");
    Ok(())
}

#[test]
fn a_name_another_folder_uses_is_refused() -> Tested {
    let registry = Registry::start()?;
    let own = registry.folder.path().join("plugins/my-ping");
    fs::create_dir_all(&own)?;
    fs::write(own.join("plugin.toml"), MANIFEST)?;
    let refused = registry
        .marketplace
        .install_pin(&registry.publish(MANIFEST, "one")?);
    assert!(refused.is_err_and(|problem| problem.contains("is already called `ping`")));
    assert!(!registry.plugin().exists());
    Ok(())
}

/// A version of `ping` with settings and a fallback, as `[[setting]]` and `[[fallback]]` bodies.
fn with_settings(settings: &[&str], fallback: Option<&str>) -> String {
    let settings: String = settings
        .iter()
        .map(|setting| format!("[[setting]]\ntitle = \"It\"\n{setting}\n"))
        .collect();
    let fallback = fallback.map_or_else(String::new, |id| {
        format!("[[fallback]]\nid = \"{id}\"\ntitle = \"It\"\n")
    });
    format!("{MANIFEST}{settings}{fallback}")
}

const COUNT: &str = "key = \"count\"\ntype = \"integer\"\ndefault = 5";
const TIMES: &str = "key = \"times\"\ntype = \"integer\"\ndefault = 5\nrenamed_from = [\"count\"]";
const HOST: &str = "key = \"host\"\ntype = \"string\"\ndefault = \"\"";

#[test]
fn an_update_brings_the_config_file_with_it() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let old = registry.publish(&with_settings(&[COUNT, HOST], Some("web")), "one")?;
    marketplace.install_pin(&old)?;
    let config = registry.folder.path().join("config.toml");
    let before = "fallbacks = [\"ping.web\", \"gh.search\"]\n\n# mine\n[plugins.ping]\ncount = 3 # enough\nhost = \"a\"\n";
    fs::write(&config, before)?;

    let new = registry.publish(&with_settings(&[TIMES], None), "two")?;
    let download = marketplace.download(&new)?;
    assert_eq!(
        download.changes,
        [
            "`count` is now `times`",
            "`host` is gone, so it's commented out",
            "`ping.web` is gone, so it leaves `fallbacks`",
        ]
    );
    assert_eq!(fs::read_to_string(&config)?, before, "not confirmed yet");
    assert_eq!(registry.script()?, "one");

    marketplace.install(&download)?;
    assert_eq!(registry.script()?, "two");
    assert_eq!(
        fs::read_to_string(&config)?,
        "fallbacks = [\"gh.search\"]\n\n# mine\n[plugins.ping]\ntimes = 3 # enough\n#host = \"a\"\n"
    );
    Ok(())
}

#[test]
fn an_update_that_fails_leaves_the_plugin_and_config_file_as_they_were() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let old = registry.publish(&with_settings(&[COUNT], None), "one")?;
    marketplace.install_pin(&old)?;
    let config = registry.folder.path().join("config.toml");
    let new = registry.publish(&with_settings(&[TIMES], None), "two")?;

    // Its settings share a line, which can't be commented out.
    let inline = "[plugins]\nping = { count = 3 }\n";
    fs::write(&config, inline)?;
    let refused = marketplace.install_pin(&new);
    assert!(refused.is_err_and(|problem| problem.contains("doesn't take your settings")));
    assert_eq!(fs::read_to_string(&config)?, inline);
    assert_eq!(registry.script()?, "one");

    // A link to nowhere to write.
    let elsewhere = tempfile::tempdir()?;
    let kept = elsewhere.path().join("config.toml");
    let before = "[plugins.ping]\ncount = 3\n";
    fs::write(&kept, before)?;
    fs::remove_file(&config)?;
    std::os::unix::fs::symlink(&kept, &config)?;
    let download = marketplace.download(&new)?;
    fs::set_permissions(elsewhere.path(), fs::Permissions::from_mode(0o555))?;
    let refused = marketplace.install(&download);
    fs::set_permissions(elsewhere.path(), fs::Permissions::from_mode(0o755))?;
    assert!(refused.is_err_and(|problem| problem.contains("can't write")));
    assert_eq!(fs::read_to_string(&kept)?, before);
    assert_eq!(registry.script()?, "one");
    assert_eq!(
        marketplace.installed("ping")?,
        Installed::Managed(old.sha256.clone())
    );
    assert_eq!(marketplace.locked()?, [old]);
    Ok(())
}

#[test]
fn a_config_file_already_broken_is_left_to_the_user() -> Tested {
    let registry = Registry::start()?;
    let old = registry.publish(&with_settings(&[COUNT], None), "one")?;
    registry.marketplace.install_pin(&old)?;
    let config = registry.folder.path().join("config.toml");
    let broken = "nonsense = 1\n[plugins.ping]\ncount = 3\n";
    fs::write(&config, broken)?;
    let new = registry.publish(&with_settings(&[TIMES], None), "two")?;
    registry.marketplace.install_pin(&new)?;
    assert_eq!(fs::read_to_string(&config)?, broken);
    assert_eq!(registry.script()?, "two");
    Ok(())
}

#[test]
fn a_broken_lockfile_stops_an_install_before_it_changes_anything() -> Tested {
    let registry = Registry::start()?;
    let lock = registry.folder.path().join("plugins.lock");
    fs::write(&lock, "[[plugin")?;
    let refused = registry
        .marketplace
        .install_pin(&registry.publish(MANIFEST, "one")?);
    assert!(refused.is_err());
    assert!(!registry.plugin().exists());
    assert_eq!(fs::read_to_string(lock)?, "[[plugin");
    Ok(())
}

#[test]
fn a_lockfile_linked_from_dotfiles_stays_a_link() -> Tested {
    let registry = Registry::start()?;
    let dotfiles = tempfile::tempdir()?;
    let kept = dotfiles.path().join("plugins.lock");
    fs::write(&kept, "")?;
    let lock = registry.folder.path().join("plugins.lock");
    std::os::unix::fs::symlink(&kept, &lock)?;
    registry
        .marketplace
        .install_pin(&registry.publish(MANIFEST, "one")?)?;
    assert!(fs::symlink_metadata(&lock)?.is_symlink());
    assert!(fs::read_to_string(kept)?.contains("name = \"ping\""));
    Ok(())
}

#[test]
fn the_lockfile_reads_well_in_a_diff() -> Tested {
    let registry = Registry::start()?;
    let pin = registry.publish(MANIFEST, "one")?;
    registry.marketplace.install_pin(&pin)?;
    let (source, archive, sha256) = (pin.source, pin.archive, pin.sha256);
    assert_eq!(
        fs::read_to_string(registry.marketplace.lock_path())?,
        format!(
            "# Written by Launcher: the marketplace plugins installed.\n\n[[plugin]]\n\
             name = \"ping\"\nsource = \"{source}\"\narchive = \"{archive}\"\n\
             sha256 = \"{sha256}\"\n"
        )
    );
    Ok(())
}

#[test]
fn a_removed_plugins_fallbacks_can_leave_the_config_file() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let config = registry.folder.path().join("config.toml");
    fs::write(
        &config,
        "# mine\nfallbacks = [\"ping.web\", \"gh.search\", \"pinger.web\"]\n",
    )?;
    assert_eq!(marketplace.fallbacks("ping"), ["ping.web"]);
    marketplace.forget_fallbacks("ping")?;
    assert_eq!(marketplace.fallbacks("ping"), [""; 0]);
    let text = fs::read_to_string(config)?;
    assert!(text.contains("# mine"), "{text}");
    assert!(text.contains("[\"gh.search\", \"pinger.web\"]"), "{text}");
    Ok(())
}

#[test]
fn a_redirect_is_followed_but_never_off_https() -> Tested {
    let registry = Registry::start()?;
    let pin = registry.publish(MANIFEST, "one")?;
    let moved = Pin {
        archive: format!("{}/moved", registry.address),
        ..pin
    };
    let to = |address: &str| registry.serve("/moved", Answer::Redirect(address.into()));
    to("http://example.com/ping.tar.gz");
    let refused = registry.marketplace.install_pin(&moved);
    assert!(refused.is_err_and(|problem| problem.contains("no https address")));
    to("/moved");
    let refused = registry.marketplace.install_pin(&moved);
    assert!(refused.is_err_and(|problem| problem.contains("redirects too often")));
    to("/ping.tar.gz");
    registry.marketplace.install_pin(&moved)?;
    assert_eq!(registry.script()?, "one");
    Ok(())
}

#[test]
fn an_archive_cant_write_outside_the_plugin() -> Tested {
    let folder = tempfile::tempdir()?;
    let extract = |path: &str| {
        let archive = packed(&[(path, "x", 0o644)])?;
        Ok::<_, io::Error>(archive::extract(&archive, &folder.path().join("new")))
    };
    assert!(extract("../escaped")?.is_err());
    assert!(extract("a/../../escaped")?.is_err());
    assert!(extract("/tmp/escaped")?.is_err());
    assert!(extract(".launcher-installed")?.is_err());
    assert_eq!(fs::read_dir(folder.path())?.count(), 0);
    Ok(())
}

#[test]
fn a_link_in_an_archive_is_refused() -> Tested {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    builder.append_link(&mut header, "ping.sh", "/bin/sh")?;
    let archive = builder.into_inner()?.finish()?;
    let folder = tempfile::tempdir()?;
    let refused = archive::extract(&archive, &folder.path().join("new"));
    assert!(refused.is_err_and(|problem| problem.contains("isn't a plain file")));
    Ok(())
}

#[test]
fn an_archive_with_too_many_entries_is_refused() -> Tested {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_ustar();
    header.set_mode(0o644);
    header.set_size(0);
    for index in 0..=10_000 {
        builder.append_data(&mut header, format!("file-{index}"), &[][..])?;
    }
    let archive = builder.into_inner()?.finish()?;
    let folder = tempfile::tempdir()?;
    let refused = archive::extract(&archive, &folder.path().join("new"));
    assert!(refused.is_err_and(|problem| problem.contains("more than 10000 entries")));
    Ok(())
}

#[test]
fn a_pin_that_leads_elsewhere_is_refused() -> Tested {
    let good = Registry::start()?.publish(MANIFEST, "one")?;
    assert_eq!(good.check(true), Ok(()));
    assert!(
        good.check(false).is_err(),
        "loopback needs a local registry"
    );
    let bad = |change: fn(&mut Pin)| {
        let mut pin = good.clone();
        change(&mut pin);
        pin.check(true).is_err()
    };
    assert!(bad(|pin| pin.name = "../ping".into()));
    assert!(bad(|pin| pin.name = String::new()));
    assert!(bad(|pin| pin.source = "javascript:alert(1)".into()));
    assert!(bad(|pin| pin.archive = "http://example.com/a".into()));
    assert!(bad(|pin| pin.archive = "https://example.com/\"\n".into()));
    assert!(bad(|pin| pin.sha256 = "\"".repeat(64)));
    Ok(())
}

#[test]
fn an_index_of_a_later_launcher_loads_and_says_what_needs_it() -> Tested {
    let registry = Registry::start()?;
    let entry = |oldest: &str| {
        format!(
            "{{\"name\":\"ping\",\"source\":\"https://a.example\",\"archive\":\"https://b.example\",\
             \"sha256\":\"{}\",\"title\":\"Ping\",\"permissions\":[\"later\"],\"later\":1{oldest}}}",
            "0".repeat(64)
        )
    };
    let index = format!(
        "{{\"version\":1,\"plugins\":[{},{},{}]}}",
        entry(""),
        entry(",\"launcher\":\"0.0.9\""),
        entry(",\"launcher\":\"1000.0.0\"")
    );
    registry.serve("/index.json", Answer::Body(index.into_bytes()));
    let entries = registry.marketplace.index()?.plugins;
    assert_eq!(entries[0].permissions, ["later"]);
    let works: Vec<bool> = entries
        .iter()
        .map(|entry| entry.check_launcher().is_ok())
        .collect();
    assert_eq!(works, [true, true, false]);

    let later = b"{\"version\":2,\"plugins\":[]}".to_vec();
    registry.serve("/index.json", Answer::Body(later));
    assert!(registry.marketplace.index().is_err());
    Ok(())
}

/// An index of plugins that differ from `pin` as each of `changes` says, in JSON.
fn index_of(pin: &Pin, changes: &[serde_json::Value]) -> Vec<u8> {
    let plugins: Vec<_> = changes
        .iter()
        .map(|change| {
            let mut plugin = serde_json::json!({
                "name": pin.name, "source": pin.source, "archive": pin.archive,
                "sha256": pin.sha256, "title": "Ping",
            });
            if let (Some(plugin), Some(change)) = (plugin.as_object_mut(), change.as_object()) {
                plugin.extend(change.clone());
            }
            plugin
        })
        .collect();
    serde_json::json!({"version": 1, "plugins": plugins})
        .to_string()
        .into_bytes()
}

#[test]
fn the_listing_filters_and_sorts() -> Tested {
    let registry = Registry::start()?;
    let pin = registry.publish(MANIFEST, "one")?;
    registry.marketplace.install_pin(&pin)?;
    let index = index_of(
        &pin,
        &[
            serde_json::json!({"downloads": 3}),
            serde_json::json!({"name": "notes", "title": "notes", "downloads": 3}),
            serde_json::json!({"name": "clip", "title": "Clipboard", "description": "Notes what you copy"}),
        ],
    );
    registry.serve("/index.json", Answer::Body(index));
    let listing = registry.marketplace.listing()?;
    let names = |text: &str, order: Order| -> Vec<String> {
        listing
            .plugins(text, order)
            .iter()
            .map(|listed| listed.entry.pin.name.clone())
            .collect()
    };
    assert_eq!(names("", Order::Downloads), ["notes", "ping", "clip"]);
    assert_eq!(names("", Order::Title), ["clip", "notes", "ping"]);
    assert_eq!(names(" NOTES ", Order::Title), ["clip", "notes"]);
    assert_eq!(names("nothing", Order::Title), [""; 0]);
    let installed: Vec<_> = listing
        .plugins("", Order::Title)
        .iter()
        .map(|listed| listed.installed.clone())
        .collect();
    let managed = Installed::Managed(pin.sha256);
    assert_eq!(installed, [Installed::Missing, Installed::Missing, managed]);
    Ok(())
}

#[test]
fn only_the_version_shown_installs() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let shown = registry.publish(MANIFEST, "one")?;
    let changed = registry.publish(MANIFEST, "two")?;
    let serve = |change| registry.serve("/index.json", Answer::Body(index_of(&changed, &[change])));
    serve(serde_json::json!({}));
    let refused = marketplace.download_shown("ping", &shown.sha256).map(drop);
    assert!(refused.is_err_and(|problem| problem.contains("has changed")));
    serve(serde_json::json!({"launcher": "1000.0.0"}));
    let refused = marketplace
        .download_shown("ping", &changed.sha256)
        .map(drop);
    assert!(refused.is_err_and(|problem| problem.contains("needs Launcher 1000.0.0")));
    assert!(!registry.plugin().exists());
    serve(serde_json::json!({}));
    marketplace.install(&marketplace.download_shown("ping", &changed.sha256)?)?;
    assert_eq!(registry.script()?, "two");
    Ok(())
}

#[test]
fn removing_with_fallbacks_leaves_a_config_file_that_loads() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let manifest = format!("{MANIFEST}[[fallback]]\nid = \"web\"\ntitle = \"Web\"\n");
    let pin = registry.publish(&manifest, "one")?;
    marketplace.install_pin(&pin)?;
    let config = registry.folder.path().join("config.toml");
    fs::write(&config, "fallbacks = [\"ping.web\", \"gh.search\"]\n")?;
    registry.serve(
        "/index.json",
        Answer::Body(index_of(&pin, &[serde_json::json!({})])),
    );
    let listing = marketplace.listing()?;
    assert_eq!(listing.plugins("", Order::Title)[0].fallbacks, ["ping.web"]);
    marketplace.remove_with_fallbacks("ping")?;
    assert!(!registry.plugin().exists());
    assert_eq!(fs::read_to_string(config)?, "fallbacks = [\"gh.search\"]\n");
    Ok(())
}

/// `index_of` with `pin` revoked.
fn index_revoking(pin: &Pin, plugins: &[serde_json::Value]) -> Result<Vec<u8>, serde_json::Error> {
    let mut index: serde_json::Value = serde_json::from_slice(&index_of(pin, plugins))?;
    index["revoked"] = serde_json::json!([
        {"name": pin.name, "sha256": pin.sha256, "reason": "it sent your files away"},
    ]);
    serde_json::to_vec(&index)
}

#[test]
fn updates_are_noticed_until_installed() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    assert!(!marketplace.is_check_due(), "nothing is installed");
    let first = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&first)?;
    assert!(marketplace.is_check_due());
    assert_eq!(marketplace.last_notice()?, None);

    let second = registry.publish(MANIFEST, "two")?;
    let serve = |change| registry.serve("/index.json", Answer::Body(index_of(&second, &[change])));
    serve(serde_json::json!({"launcher": "1000.0.0"}));
    assert_eq!(marketplace.check_updates()?, []);
    assert!(!marketplace.is_check_due(), "it was just checked");
    serve(serde_json::json!({}));
    marketplace.check_updates()?;
    let notice = |text: &str, warns| {
        Some(Notice {
            text: text.into(),
            warns,
        })
    };
    assert_eq!(marketplace.last_notice()?, notice("1 update", false));

    marketplace.install_pin(&second)?;
    assert_eq!(marketplace.last_notice()?, None, "without another check");

    let index = index_revoking(&second, &[])?;
    registry.serve("/index.json", Answer::Body(index));
    // Browsing the marketplace is a check too.
    marketplace.listing()?;
    assert_eq!(
        marketplace.last_notice()?,
        notice("1 plugin turned off", true)
    );
    Ok(())
}

#[test]
fn a_revoked_version_is_turned_off_until_enabled_or_updated() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let first = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&first)?;
    let off = || {
        marketplace
            .turned_off()
            .map(|off| off.into_values().collect::<Vec<_>>())
    };
    let reason = ["it sent your files away"];
    assert!(marketplace.enable("ping").is_err(), "it's on");

    let revoking = index_revoking(&first, &[])?;
    registry.serve("/index.json", Answer::Body(revoking.clone()));
    marketplace.check_updates()?;
    assert_eq!(off()?, reason);
    fs::write(registry.plugin().join("ping.sh"), "mine")?;
    marketplace.check_updates()?;
    assert_eq!(off()?, reason, "editing it doesn't turn it back on");
    fs::write(registry.plugin().join("ping.sh"), "one")?;

    marketplace.enable("ping")?;
    assert_eq!(off()?, [""; 0]);
    marketplace.check_updates()?;
    assert_eq!(off()?, [""; 0], "the choice outlasts the next check");
    assert_eq!(marketplace.last_notice()?, None);
    assert!(marketplace.enable("ping").is_err());

    // Only that version was enabled.
    let second = registry.publish(MANIFEST, "two")?;
    marketplace.install_pin(&second)?;
    registry.serve("/index.json", Answer::Body(index_revoking(&second, &[])?));
    marketplace.check_updates()?;
    assert_eq!(off()?, reason);
    let third = registry.publish(MANIFEST, "three")?;
    marketplace.install_pin(&third)?;
    assert_eq!(off()?, [""; 0], "without another check");
    let lock = fs::read_to_string(marketplace.lock_path())?;
    assert!(!lock.contains("revoked"), "{lock}");
    Ok(())
}

#[test]
fn a_revocation_taken_back_turns_the_plugin_on_and_removing_forgets_it() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&pin)?;
    let revoking = index_revoking(&pin, &[])?;
    registry.serve("/index.json", Answer::Body(revoking.clone()));
    marketplace.check_updates()?;
    assert_eq!(marketplace.turned_off()?.len(), 1);
    let listed = index_of(&pin, &[serde_json::json!({})]);
    registry.serve("/index.json", Answer::Body(listed));
    marketplace.check_updates()?;
    assert_eq!(marketplace.turned_off()?.len(), 0);

    registry.serve("/index.json", Answer::Body(revoking));
    marketplace.check_updates()?;
    marketplace.remove("ping")?;
    let lock = fs::read_to_string(marketplace.lock_path())?;
    assert!(!lock.contains("revoked"), "{lock}");
    Ok(())
}

#[test]
fn a_check_that_cant_turn_a_plugin_off_fails_so_it_runs_again() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&pin)?;
    let elsewhere = tempfile::tempdir()?;
    let kept = elsewhere.path().join("plugins.lock");
    fs::rename(marketplace.lock_path(), &kept)?;
    std::os::unix::fs::symlink(&kept, marketplace.lock_path())?;
    registry.serve("/index.json", Answer::Body(index_revoking(&pin, &[])?));
    fs::set_permissions(elsewhere.path(), fs::Permissions::from_mode(0o555))?;
    let checked = marketplace.check_updates();
    let listed = marketplace.listing();
    fs::set_permissions(elsewhere.path(), fs::Permissions::from_mode(0o755))?;
    assert!(checked.is_err_and(|problem| problem.contains("can't write")));
    assert!(listed.is_ok(), "to remove it from");
    assert!(marketplace.is_check_due());
    Ok(())
}

#[test]
fn sync_refuses_a_revoked_version_unless_the_user_enabled_it() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&pin)?;
    let refused = |index: Option<&Index>| -> Result<bool, String> {
        Ok(marketplace.lock()?.refusal(&pin, index).is_some())
    };
    registry.serve("/index.json", Answer::Body(index_revoking(&pin, &[])?));
    let index = marketplace.index()?;
    assert!(refused(Some(&index))?, "before any check here");
    assert!(!refused(None)?);
    marketplace.check_updates()?;
    assert!(
        refused(None)?,
        "the lockfile knows, with no registry to ask"
    );
    marketplace.enable("ping")?;
    assert!(!refused(Some(&index))?);
    assert!(!refused(None)?);
    Ok(())
}

#[test]
fn a_check_is_due_after_three_hours_or_for_another_config_folder() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&pin)?;
    let index = index_of(&pin, &[serde_json::json!({})]);
    registry.serve("/index.json", Answer::Body(index));
    marketplace.check_updates()?;
    assert!(!marketplace.is_check_due());
    let kept = fs::File::options()
        .write(true)
        .open(marketplace.updates_path())?;
    kept.set_modified(std::time::SystemTime::now() - Duration::from_secs(4 * 60 * 60))?;
    assert!(marketplace.is_check_due());

    marketplace.check_updates()?;
    let elsewhere = tempfile::tempdir()?;
    fs::copy(
        marketplace.lock_path(),
        elsewhere.path().join("plugins.lock"),
    )?;
    let other = Marketplace {
        index_url: marketplace.index_url.clone(),
        directory: elsewhere.path().to_owned(),
        cache: marketplace.cache.clone(),
        remove_secret,
    };
    assert!(other.is_check_due());
    Ok(())
}

#[test]
fn an_index_that_hasnt_changed_isnt_downloaded_again() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let unchanged = || registry.unchanged.load(Ordering::Relaxed);
    let pin = registry.publish(MANIFEST, "one")?;
    let serve = |title: &str| {
        let index = index_of(&pin, &[serde_json::json!({"title": title})]);
        registry.serve("/index.json", Answer::Body(index));
    };
    let title = || -> Result<String, String> { Ok(marketplace.index()?.plugins.remove(0).title) };
    serve("One");
    assert_eq!((title()?.as_str(), unchanged()), ("One", 0));
    assert_eq!((title()?.as_str(), unchanged()), ("One", 1));
    serve("Two");
    assert_eq!((title()?.as_str(), unchanged()), ("Two", 1));

    // One that can't be used isn't kept in place of the last that could.
    registry.serve("/index.json", Answer::Body(b"{}".to_vec()));
    assert!(marketplace.index().is_err());
    assert!(marketplace.index().is_err());
    assert_eq!(unchanged(), 1);
    serve("Two");
    assert_eq!((title()?.as_str(), unchanged()), ("Two", 2));

    let other = Marketplace {
        index_url: format!("{}/other.json", registry.address),
        directory: marketplace.directory.clone(),
        cache: marketplace.cache.clone(),
        remove_secret,
    };
    registry.serve("/other.json", Answer::Body(index_of(&pin, &[])));
    assert_eq!(other.index()?.plugins, []);
    assert_eq!(unchanged(), 2, "another registry's copy is no use");
    Ok(())
}

#[test]
fn a_revoked_plugin_is_listed_first_and_never_offered() -> Tested {
    let registry = Registry::start()?;
    let marketplace = &registry.marketplace;
    let pin = registry.publish(MANIFEST, "one")?;
    marketplace.install_pin(&pin)?;
    // Installed at another version than the one listed, so it has an update.
    let clip = registry.folder.path().join("plugins/clip");
    fs::create_dir(&clip)?;
    fs::write(clip.join("plugin.toml"), MANIFEST.replace("ping", "clip"))?;
    fs::write(clip.join(RECEIPT_FILE), tree::hash(&clip)?)?;
    let others = [serde_json::json!({
        "name": "clip", "title": "Clipboard", "downloads": 9, "sha256": "0".repeat(64),
    })];
    let index = index_revoking(&pin, &others)?;
    registry.serve("/index.json", Answer::Body(index));
    let listing = marketplace.listing()?;
    let plugins = listing.plugins("", Order::Downloads);
    let [ping, clip] = plugins.as_slice() else {
        panic!("expected both, got {}", plugins.len());
    };
    assert_eq!(ping.entry.pin, pin);
    assert_eq!(ping.revoked.as_deref(), Some("it sent your files away"));
    assert!(!ping.available && clip.available);
    assert!(ping.turned_off && !clip.turned_off);
    assert_eq!(clip.revoked, None);

    // Even an index that still lists it doesn't offer it.
    let index = index_revoking(&pin, &[serde_json::json!({})])?;
    registry.serve("/index.json", Answer::Body(index));
    assert!(marketplace.download_shown("ping", &pin.sha256).is_err());
    Ok(())
}
