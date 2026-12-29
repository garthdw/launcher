//! The Rust side of `view.h`.

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;

use launcher_core::{Icon, log};

/// `Text` in `view.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    data: *const u8,
    length: usize,
}

impl Text {
    /// Valid while `text` is.
    pub fn new(text: &str) -> Self {
        Self {
            data: text.as_ptr(),
            length: text.len(),
        }
    }

    /// # Safety
    ///
    /// The view must have made it, and still be in the call that handed it over.
    pub unsafe fn read(self) -> String {
        if self.length == 0 {
            return String::new();
        }
        // SAFETY: as the caller promises.
        let bytes = unsafe { std::slice::from_raw_parts(self.data, self.length) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[repr(u8)]
#[derive(Clone, Copy)]
pub enum IconKind {
    Theme,
    File,
    Image,
    Template,
    Colour,
    Launcher,
}

#[repr(C)]
pub struct RawIcon {
    kind: IconKind,
    colour: u32,
    text: Text,
}

#[repr(C)]
struct RawRow {
    header: bool,
    muted: bool,
    title: Text,
    subtitle: Text,
    icon: RawIcon,
}

#[repr(C)]
struct RawSection {
    html: Text,
    copied: Text,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(dead_code, reason = "the view makes them")]
pub enum Command {
    Up,
    Down,
    Run,
    OpenDetail,
    CloseDetail,
    Hide,
    ShowActions,
    OpenSettings,
    OpenSettingsFile,
    Reload,
    Quit,
}

#[repr(C)]
struct RawHandlers {
    command: extern "C" fn(Command),
    query_changed: extern "C" fn(Text),
    hovered: extern "C" fn(usize),
    clicked: extern "C" fn(usize),
    menu_chosen: extern "C" fn(usize),
    link_opened: extern "C" fn(Text),
    focused: extern "C" fn(),
    unfocused: extern "C" fn(),
}

type Call = extern "C" fn(*mut c_void);

unsafe extern "C" {
    fn view_create(handlers: RawHandlers);
    fn view_run() -> i32;
    fn view_quit();
    fn view_post(call: Call, context: *mut c_void);
    fn view_after(milliseconds: i32, call: Call, context: *mut c_void);
    fn view_set_compact(compact: bool);
    fn view_set_opacity(percent: u8);
    fn view_show();
    fn view_hide();
    fn view_set_query(query: Text);
    fn view_set_keyword(keyword: Text);
    fn view_set_loading(loading: bool);
    fn view_set_notice(notice: Text, warns: bool);
    fn view_show_rows(rows: *const RawRow, count: usize, picked: usize);
    fn view_pick(item: usize, scroll: bool);
    fn view_show_detail(title: Text, sections: *const RawSection, count: usize);
    fn view_close_detail();
    fn view_show_menu(entries: *const Text, count: usize);
    fn view_copy(text: Text);
    fn view_alert(title: Text, detail: Text);
    fn view_open(address: Text, name: Text);
    fn view_launch(app: Text);
    fn view_run_command(executable: Text, argument: Text);
}

/// `launcher_icon_png` in `view.h`.
#[unsafe(no_mangle)]
extern "C" fn launcher_icon_png() -> Text {
    let png = include_bytes!("../../docs-site/static/android-chrome-192x192.png");
    Text {
        data: png.as_ptr(),
        length: png.len(),
    }
}

/// What the user does in the view.
#[derive(Debug, PartialEq)]
pub enum Event {
    Command(Command),
    QueryChanged(String),
    /// The pointer moved onto an item.
    Hovered(usize),
    Clicked(usize),
    MenuChosen(usize),
    LinkOpened(String),
    Focused,
    Unfocused,
}

/// A row of the list.
pub enum Row<'a> {
    /// A group's name.
    Header(&'a str),
    Item {
        title: &'a str,
        subtitle: String,
        icon: &'a Icon,
        /// Nothing runs on ↵.
        muted: bool,
    },
}

/// A section of a detail as the view shows it.
pub struct SectionView {
    pub html: String,
    pub copied: String,
}

/// What the panel asks of its view, so tests can stand in for Qt.
pub trait View {
    fn set_compact(&self, compact: bool);
    /// How solid the panel's background is over a blur.
    fn set_opacity(&self, percent: u8);
    fn show(&self);
    fn hide(&self);
    fn set_query(&self, query: &str);
    fn set_keyword(&self, keyword: &str);
    fn set_loading(&self, loading: bool);
    fn set_notice(&self, notice: &str, warns: bool);
    fn show_rows(&self, rows: &[Row], picked: usize);
    fn pick(&self, item: usize, scroll: bool);
    fn show_detail(&self, title: &str, sections: &[SectionView]);
    fn close_detail(&self);
    fn show_menu(&self, entries: &[String]);
    fn copy(&self, text: &str);
    fn alert(&self, title: &str, detail: &str);
    /// Opens a file or web address in its default app, and says so if it can't, calling it `name`.
    fn open(&self, address: &str, name: &str);
    /// Launches the app of the `.desktop` file `app`, and says so if it can't.
    fn launch(&self, app: &str);
    /// Opens the settings window, which is a process of its own.
    fn open_settings(&self);
    /// Selects a file in the file manager.
    fn reveal(&self, path: &Path);
    /// Has the panel refresh after `delay`, for a confirmation that's over then.
    fn end_confirmation_after(&self, delay: Duration);
    fn quit(&self);
}

/// The names `icon` has in icon themes, the best first, for the kinds the core names.
fn theme_names(icon: &Icon) -> &'static str {
    match icon {
        Icon::Calculator => "accessories-calculator",
        Icon::Conversion => "exchange-positions view-refresh",
        Icon::Token => "password-copy dialog-password",
        Icon::Clock => "clock preferences-system-time",
        Icon::Search => "search edit-find",
        Icon::Warning => "dialog-warning",
        Icon::Code => "code-context text-x-script",
        Icon::Plugin => "plugins application-x-addon",
        Icon::Settings => "configure preferences-system",
        Icon::Apps => "applications-all applications-other",
        Icon::SystemSettings => "preferences-system",
        Icon::Window => "window preferences-system-windows",
        Icon::Launcher
        | Icon::File(_)
        | Icon::Image(_)
        | Icon::Template(_)
        | Icon::Colour { .. } => "",
    }
}

/// The icon an app's `.desktop` file names, when `icon` is one's.
fn app_icon(icon: &Icon) -> Option<(IconKind, String)> {
    let Icon::File(file) = icon else {
        return None;
    };
    if !is_desktop_entry(file) {
        return None;
    }
    Some(match launcher_apps::desktop_entry_icon(file) {
        Some(picture) if picture.starts_with('/') => (IconKind::Image, picture),
        named => {
            let named = named.unwrap_or_default();
            (IconKind::Theme, format!("{named} application-x-executable"))
        }
    })
}

/// Whether `path` stands for an app, which it launches rather than opens.
pub fn is_desktop_entry(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "desktop")
}

/// `icon`, or the one `app_icon` gave for it, and the text it borrows, which must outlive it.
pub fn raw_icon(icon: &Icon, app_icon: Option<&(IconKind, String)>) -> RawIcon {
    if let Some((kind, text)) = app_icon {
        return RawIcon {
            kind: *kind,
            colour: 0,
            text: Text::new(text),
        };
    }
    let path = |path: &Path| match path.to_str() {
        Some(path) => Text::new(path),
        None => {
            log!("can't show an icon whose path isn't UTF-8");
            Text::new("")
        }
    };
    let (kind, text) = match icon {
        Icon::File(file) => (IconKind::File, path(file)),
        Icon::Image(file) => (IconKind::Image, path(file)),
        Icon::Template(file) => (IconKind::Template, path(file)),
        Icon::Colour { .. } => (IconKind::Colour, Text::new("")),
        Icon::Launcher => (IconKind::Launcher, Text::new("")),
        named => (IconKind::Theme, Text::new(theme_names(named))),
    };
    let colour = match *icon {
        Icon::Colour {
            red,
            green,
            blue,
            alpha,
        } => u32::from_be_bytes([alpha, red, green, blue]),
        _ => 0,
    };
    RawIcon { kind, colour, text }
}

/// The Qt view. Its handle can't leave the thread that created it.
pub struct QtView(std::marker::PhantomData<*const ()>);

/// Hands events from the view to the panel; set by `QtView::create`.
static HANDLER: std::sync::OnceLock<fn(Event)> = std::sync::OnceLock::new();

fn handle(event: Event) {
    if let Some(handler) = HANDLER.get() {
        handler(event);
    }
}

extern "C" fn command(command: Command) {
    handle(Event::Command(command));
}
extern "C" fn query_changed(query: Text) {
    // SAFETY: the view is calling.
    handle(Event::QueryChanged(unsafe { query.read() }));
}
extern "C" fn hovered(item: usize) {
    handle(Event::Hovered(item));
}
extern "C" fn clicked(item: usize) {
    handle(Event::Clicked(item));
}
extern "C" fn menu_chosen(entry: usize) {
    handle(Event::MenuChosen(entry));
}
extern "C" fn link_opened(address: Text) {
    // SAFETY: the view is calling.
    handle(Event::LinkOpened(unsafe { address.read() }));
}
extern "C" fn focused() {
    handle(Event::Focused);
}
extern "C" fn unfocused() {
    handle(Event::Unfocused);
}

/// Runs the closure `post` boxed.
extern "C" fn run_posted(context: *mut c_void) {
    // SAFETY: `boxed` made it, and the view calls once.
    let call = unsafe { Box::from_raw(context.cast::<Box<dyn FnOnce() + Send>>()) };
    call();
}

fn boxed(call: impl FnOnce() + Send + 'static) -> *mut c_void {
    let call: Box<dyn FnOnce() + Send> = Box::new(call);
    Box::into_raw(Box::new(call)).cast()
}

/// Runs `call` on the view's thread soon; from any thread, once the view is created.
pub fn post(call: impl FnOnce() + Send + 'static) {
    // SAFETY: `run_posted` takes what `boxed` makes.
    unsafe { view_post(run_posted, boxed(call)) }
}

// SAFETY, for every call below: a `QtView` exists only on the thread that created the view, and
// the view borrows texts and arrays only for the call.
impl QtView {
    /// Creates the view, whose events go to `handler`. Once per process.
    pub fn create(handler: fn(Event)) -> Self {
        if HANDLER.set(handler).is_err() {
            log!("the view was already created");
        }
        unsafe {
            view_create(RawHandlers {
                command,
                query_changed,
                hovered,
                clicked,
                menu_chosen,
                link_opened,
                focused,
                unfocused,
            });
        }
        Self(std::marker::PhantomData)
    }
}

/// Runs the view's event loop until it quits; returns the exit status. On the thread that
/// created the view.
pub fn run() -> i32 {
    // SAFETY: as documented.
    unsafe { view_run() }
}

/// Opens a file or web address in its default app, and says so if it can't, calling it `name`. On
/// the thread that started Qt.
pub fn open(address: &str, name: &str) {
    // SAFETY: the view borrows the text only for the call.
    unsafe { view_open(Text::new(address), Text::new(name)) }
}

impl View for QtView {
    fn set_compact(&self, compact: bool) {
        unsafe { view_set_compact(compact) }
    }

    fn set_opacity(&self, percent: u8) {
        unsafe { view_set_opacity(percent) }
    }

    fn show(&self) {
        unsafe { view_show() }
    }

    fn hide(&self) {
        unsafe { view_hide() }
    }

    fn set_query(&self, query: &str) {
        unsafe { view_set_query(Text::new(query)) }
    }

    fn set_keyword(&self, keyword: &str) {
        unsafe { view_set_keyword(Text::new(keyword)) }
    }

    fn set_loading(&self, loading: bool) {
        unsafe { view_set_loading(loading) }
    }

    fn set_notice(&self, notice: &str, warns: bool) {
        unsafe { view_set_notice(Text::new(notice), warns) }
    }

    fn show_rows(&self, rows: &[Row], picked: usize) {
        let app_icons: Vec<_> = rows
            .iter()
            .map(|row| match row {
                Row::Header(_) => None,
                Row::Item { icon, .. } => app_icon(icon),
            })
            .collect();
        let rows: Vec<RawRow> = rows
            .iter()
            .zip(&app_icons)
            .map(|(row, app_icon)| match row {
                Row::Header(name) => RawRow {
                    header: true,
                    muted: false,
                    title: Text::new(name),
                    subtitle: Text::new(""),
                    icon: RawIcon {
                        kind: IconKind::Theme,
                        colour: 0,
                        text: Text::new(""),
                    },
                },
                Row::Item {
                    title,
                    subtitle,
                    icon,
                    muted,
                } => RawRow {
                    header: false,
                    muted: *muted,
                    title: Text::new(title),
                    subtitle: Text::new(subtitle),
                    icon: raw_icon(icon, app_icon.as_ref()),
                },
            })
            .collect();
        unsafe { view_show_rows(rows.as_ptr(), rows.len(), picked) }
    }

    fn pick(&self, item: usize, scroll: bool) {
        unsafe { view_pick(item, scroll) }
    }

    fn show_detail(&self, title: &str, sections: &[SectionView]) {
        let sections: Vec<RawSection> = sections
            .iter()
            .map(|section| RawSection {
                html: Text::new(&section.html),
                copied: Text::new(&section.copied),
            })
            .collect();
        unsafe { view_show_detail(Text::new(title), sections.as_ptr(), sections.len()) }
    }

    fn close_detail(&self) {
        unsafe { view_close_detail() }
    }

    fn show_menu(&self, entries: &[String]) {
        let entries: Vec<Text> = entries.iter().map(|entry| Text::new(entry)).collect();
        unsafe { view_show_menu(entries.as_ptr(), entries.len()) }
    }

    fn copy(&self, text: &str) {
        unsafe { view_copy(Text::new(text)) }
    }

    fn alert(&self, title: &str, detail: &str) {
        unsafe { view_alert(Text::new(title), Text::new(detail)) }
    }

    fn open(&self, address: &str, name: &str) {
        open(address, name);
    }

    fn launch(&self, app: &str) {
        unsafe { view_launch(Text::new(app)) }
    }

    fn open_settings(&self) {
        match std::env::current_exe() {
            Ok(executable) => {
                let executable = executable.to_string_lossy();
                unsafe { view_run_command(Text::new(&executable), Text::new("settings")) }
            }
            Err(error) => log!("can't find the launcher to open its settings: {error}"),
        }
    }

    fn reveal(&self, path: &Path) {
        let path = path.to_owned();
        // The file manager may have to start first.
        std::thread::spawn(move || {
            if let Err(problem) = crate::bus::reveal(&path) {
                log!("can't show {}: {problem}", path.display());
                post(move || crate::alert("Can't show the file", &problem));
            }
        });
    }

    fn end_confirmation_after(&self, delay: Duration) {
        let milliseconds = i32::try_from(delay.as_millis()).unwrap_or(i32::MAX);
        let end = boxed(|| crate::with_panel(crate::panel::Panel::confirmation_ended));
        unsafe { view_after(milliseconds, run_posted, end) }
    }

    fn quit(&self) {
        unsafe { view_quit() }
    }
}
