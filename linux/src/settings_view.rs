//! The Rust side of `settings_view.h`.

use std::sync::OnceLock;

use launcher_core::{Icon, log};

use crate::view::{RawIcon, Text, raw_icon};

/// What a field takes, which decides its control.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Toggle,
    Text,
    List,
    Choice(Vec<String>),
    /// An `optional` one also takes `none`.
    Hotkey {
        optional: bool,
    },
    Secret,
}

/// `FieldKind` in `settings_view.h`.
#[repr(u8)]
#[derive(Clone, Copy)]
enum RawKind {
    Toggle,
    Text,
    List,
    Choice,
    Hotkey,
    OptionalHotkey,
    Secret,
}

/// A field as the window shows it, its description in HTML.
pub struct FieldView {
    pub kind: Kind,
    pub title: String,
    pub description: String,
}

pub struct PageView {
    /// The heading it's under in the sidebar.
    pub group: &'static str,
    pub title: String,
    pub icon: Icon,
    pub description: String,
    pub fields: Vec<FieldView>,
}

/// A field's page and its place on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub page: usize,
    pub field: usize,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Changed(Place, String),
    SecretRemoved(Place),
    FileOpened,
    /// The window came to the front.
    Activated,
}

#[repr(C)]
struct RawField {
    kind: RawKind,
    title: Text,
    description: Text,
    choices: *const Text,
    choice_count: usize,
}

#[repr(C)]
struct RawPage {
    group: Text,
    title: Text,
    icon: RawIcon,
    description: Text,
    fields: *const RawField,
    field_count: usize,
}

#[repr(C)]
struct RawHandlers {
    changed: extern "C" fn(usize, usize, Text),
    secret_removed: extern "C" fn(usize, usize),
    file_opened: extern "C" fn(),
    activated: extern "C" fn(),
}

unsafe extern "C" {
    fn settings_create(handlers: RawHandlers, pages: *const RawPage, count: usize);
    fn settings_raise(token: Text);
    fn settings_set_value(page: usize, field: usize, value: Text);
    fn settings_set_busy(page: usize, field: usize, busy: bool);
    fn settings_secret_saved(page: usize, field: usize);
    fn settings_set_problem(page: usize, field: usize, problem: Text);
    fn settings_show_problem(problem: Text);
}

/// Hands events from the view to the window's logic; set by `SettingsView::create`.
static HANDLER: OnceLock<fn(Event)> = OnceLock::new();

fn handle(event: Event) {
    if let Some(handler) = HANDLER.get() {
        handler(event);
    }
}

extern "C" fn changed(page: usize, field: usize, value: Text) {
    // SAFETY: the view is calling.
    handle(Event::Changed(Place { page, field }, unsafe {
        value.read()
    }));
}
extern "C" fn secret_removed(page: usize, field: usize) {
    handle(Event::SecretRemoved(Place { page, field }));
}
extern "C" fn file_opened() {
    handle(Event::FileOpened);
}
extern "C" fn activated() {
    handle(Event::Activated);
}

/// The window. Its handle can't leave the thread that created it.
pub struct SettingsView(std::marker::PhantomData<*const ()>);

// SAFETY, for every call below: as for `QtView`; places come from the pages the window was
// created with.
impl SettingsView {
    /// Opens the window, whose events go to `handler`. Once per process.
    pub fn create(pages: &[PageView], handler: fn(Event)) -> Self {
        if HANDLER.set(handler).is_err() {
            log!("the settings window was already created");
        }
        let choices: Vec<Vec<Vec<Text>>> = pages
            .iter()
            .map(|page| {
                page.fields
                    .iter()
                    .map(|field| match &field.kind {
                        Kind::Choice(choices) => {
                            choices.iter().map(|choice| Text::new(choice)).collect()
                        }
                        _ => Vec::new(),
                    })
                    .collect()
            })
            .collect();
        let fields: Vec<Vec<RawField>> = pages
            .iter()
            .zip(&choices)
            .map(|(page, choices)| {
                page.fields
                    .iter()
                    .zip(choices)
                    .map(|(field, choices)| RawField {
                        kind: match field.kind {
                            Kind::Toggle => RawKind::Toggle,
                            Kind::Text => RawKind::Text,
                            Kind::List => RawKind::List,
                            Kind::Choice(_) => RawKind::Choice,
                            Kind::Hotkey { optional: false } => RawKind::Hotkey,
                            Kind::Hotkey { optional: true } => RawKind::OptionalHotkey,
                            Kind::Secret => RawKind::Secret,
                        },
                        title: Text::new(&field.title),
                        description: Text::new(&field.description),
                        choices: choices.as_ptr(),
                        choice_count: choices.len(),
                    })
                    .collect()
            })
            .collect();
        let pages: Vec<RawPage> = pages
            .iter()
            .zip(&fields)
            .map(|(page, fields)| RawPage {
                group: Text::new(page.group),
                title: Text::new(&page.title),
                icon: raw_icon(&page.icon, None),
                description: Text::new(&page.description),
                fields: fields.as_ptr(),
                field_count: fields.len(),
            })
            .collect();
        unsafe {
            settings_create(
                RawHandlers {
                    changed,
                    secret_removed,
                    file_opened,
                    activated,
                },
                pages.as_ptr(),
                pages.len(),
            );
        }
        Self(std::marker::PhantomData)
    }

    /// Brings the window to the front, with the token the desktop gave the app that asked.
    pub fn raise(&self, token: &str) {
        unsafe { settings_raise(Text::new(token)) }
    }

    pub fn set_value(&self, Place { page, field }: Place, value: &str) {
        unsafe { settings_set_value(page, field, Text::new(value)) }
    }

    pub fn set_busy(&self, Place { page, field }: Place, busy: bool) {
        unsafe { settings_set_busy(page, field, busy) }
    }

    /// Clears what was typed in a secret's field.
    pub fn secret_saved(&self, Place { page, field }: Place) {
        unsafe { settings_secret_saved(page, field) }
    }

    /// Shows `problem`, in HTML, below the field; none when it's empty.
    pub fn set_problem(&self, Place { page, field }: Place, problem: &str) {
        unsafe { settings_set_problem(page, field, Text::new(problem)) }
    }

    /// Shows `problem`, in HTML, above every page; none when it's empty.
    pub fn show_problem(&self, problem: &str) {
        unsafe { settings_show_problem(Text::new(problem)) }
    }
}
