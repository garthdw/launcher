use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use launcher_config::Config;
use launcher_core::{Plugin, Plugins, Section};

use super::*;
use crate::view::SectionView;

/// What the panel asked of its view, in short.
#[derive(Default)]
struct Recorder(RefCell<Vec<String>>);

impl Recorder {
    fn add(&self, call: impl Into<String>) {
        self.0.borrow_mut().push(call.into());
    }
}

impl View for Recorder {
    fn set_compact(&self, _compact: bool) {}
    fn set_opacity(&self, _percent: u8) {}
    fn show(&self) {
        self.add("show");
    }
    fn hide(&self) {
        self.add("hide");
    }
    fn set_query(&self, query: &str) {
        self.add(format!("query {query:?}"));
    }
    fn set_keyword(&self, _keyword: &str) {}
    fn set_loading(&self, _loading: bool) {}
    fn set_notice(&self, _notice: &str, _warns: bool) {}
    fn show_rows(&self, rows: &[Row], picked: usize) {
        let rows: Vec<String> = rows
            .iter()
            .map(|row| match row {
                Row::Header(name) => format!("[{name}]"),
                Row::Item {
                    title, subtitle, ..
                } => format!("{title} ({subtitle})"),
            })
            .collect();
        self.add(format!("rows {} at {picked}", rows.join(", ")));
    }
    fn pick(&self, item: usize, scroll: bool) {
        self.add(format!(
            "pick {item}{}",
            if scroll { " scrolling" } else { "" }
        ));
    }
    fn show_detail(&self, title: &str, sections: &[SectionView]) {
        let copied: Vec<&str> = sections
            .iter()
            .map(|section| section.copied.as_str())
            .collect();
        self.add(format!("detail {title}: {}", copied.join(", ")));
    }
    fn close_detail(&self) {
        self.add("close detail");
    }
    fn show_menu(&self, entries: &[String]) {
        self.add(format!("menu {}", entries.join(", ")));
    }
    fn copy(&self, text: &str) {
        self.add(format!("copy {text}"));
    }
    fn alert(&self, title: &str, _detail: &str) {
        self.add(format!("alert {title}"));
    }
    fn open(&self, address: &str, name: &str) {
        self.add(format!("open {address} as {name}"));
    }
    fn open_settings(&self) {
        self.add("open settings");
    }
    fn launch(&self, app: &str) {
        self.add(format!("launch {app}"));
    }
    fn reveal(&self, path: &Path) {
        self.add(format!("reveal {}", path.display()));
    }
    fn end_confirmation_after(&self, _delay: Duration) {}
    fn quit(&self) {
        self.add("quit");
    }
}

/// Answers any query with an item for each kind of action, and says which it hears ran.
struct Kinds(Arc<std::sync::Mutex<Vec<Action>>>);

impl Plugin for Kinds {
    fn name(&self) -> &str {
        "Kinds"
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        if query.is_empty() {
            return Vec::new();
        }
        let item = |title: &str, action| Item {
            title: title.into(),
            subtitle: String::new(),
            icon: Icon::Plugin,
            action,
            has_detail: title == "copy",
            relevance: 50,
        };
        vec![
            item("copy", Action::Copy("4".into())),
            item("open", Action::Open("/a b".into())),
            item("web", Action::OpenUrl("https://example.com/?q=a".into())),
            item(
                "restart",
                Action::Confirm {
                    prompt: "Restart?".into(),
                    action: Box::new(Action::Copy("restarted".into())),
                },
            ),
            item("fill", Action::Fill("filled".into())),
        ]
    }

    fn detail(&mut self, query: &str, item: &Item) -> Vec<Section> {
        vec![Section::mono(
            "Detail",
            format!("{} of {query}", item.title),
        )]
    }

    fn ran(&mut self, _query: &str, action: &Action) {
        if let Ok(mut ran) = self.0.lock() {
            ran.push(action.clone());
        }
    }
}

struct Fixture {
    panel: Panel<Recorder>,
    ran: Arc<std::sync::Mutex<Vec<Action>>>,
}

impl Fixture {
    /// Open, with the results of "q".
    fn new() -> Self {
        let ran = Arc::new(std::sync::Mutex::new(Vec::new()));
        let launcher = Launcher::with(
            Plugins::new(vec![Box::new(Kinds(ran.clone()))]),
            Config::default(),
            Arc::new(|| {}),
        );
        let mut panel = Panel::new(launcher, Recorder::default(), None, None);
        panel.open_with("q", Instant::now());
        let mut fixture = Self { panel, ran };
        fixture.calls();
        fixture
    }

    /// The view's calls since the last time.
    fn calls(&mut self) -> Vec<String> {
        self.panel.view.0.take()
    }

    fn after(&mut self, events: impl IntoIterator<Item = Event>) -> Vec<String> {
        for event in events {
            self.panel.handle(event);
        }
        self.calls()
    }

    fn ran(&self) -> Vec<Action> {
        self.ran.lock().map(|ran| ran.clone()).unwrap_or_default()
    }
}

const RUN: Event = Event::Command(Command::Run);

#[test]
fn copying_sets_the_clipboard_while_the_panel_still_has_the_focus() {
    let mut fixture = Fixture::new();
    let calls = fixture.after([RUN]);
    assert_eq!(calls.first().map(String::as_str), Some("copy 4"));
    assert_eq!(calls.last().map(String::as_str), Some("hide"));
    assert_eq!(fixture.ran(), [Action::Copy("4".into())]);
}

#[test]
fn only_what_could_be_opened_counts_as_run() {
    let mut fixture = Fixture::new();
    let calls = fixture.after([Event::Clicked(1)]);
    assert!(
        calls.contains(&"open file:///a%20b as /a b".to_owned()),
        "{calls:?}"
    );
    assert_eq!(fixture.ran(), [Action::Open("/a b".into())]);
    let mut fixture = Fixture::new();
    fixture.panel.items[1].item.action = Action::Open("a b".into());
    fixture.after([Event::Clicked(1)]);
    assert_eq!(fixture.ran(), []);
}

#[test]
fn a_web_address_is_named_by_its_host() {
    let mut fixture = Fixture::new();
    let calls = fixture.after([Event::Clicked(2)]);
    assert!(
        calls.contains(&"open https://example.com/?q=a as example.com".to_owned()),
        "{calls:?}"
    );
}

#[test]
fn an_app_is_launched_rather_than_opened() {
    let mut fixture = Fixture::new();
    fixture.panel.items[1].item.action = Action::Open("/apps/kate.desktop".into());
    let calls = fixture.after([Event::Clicked(1)]);
    assert!(
        calls.contains(&"launch /apps/kate.desktop".to_owned()),
        "{calls:?}"
    );
    assert_eq!(fixture.ran(), [Action::Open("/apps/kate.desktop".into())]);
}

#[test]
fn an_alert_hides_the_panel_that_would_cover_it() {
    let mut fixture = Fixture::new();
    fixture.panel.show_problems(&["a mistake".into()]);
    let calls = fixture.calls();
    assert_eq!(
        calls.iter().rev().take(2).collect::<Vec<_>>(),
        ["alert Some settings don't work", "hide"]
    );
}

#[test]
fn a_confirmation_takes_a_second_return() {
    let mut fixture = Fixture::new();
    let calls = fixture.after([
        Event::Command(Command::Up),
        Event::Command(Command::Up),
        RUN,
    ]);
    assert_eq!(calls.first().map(String::as_str), Some("pick 4 scrolling"));
    assert!(
        calls
            .last()
            .is_some_and(|rows| rows.contains("Restart? (↵ again to confirm)")),
        "{calls:?}"
    );
    let calls = fixture.after([RUN]);
    assert_eq!(calls.first().map(String::as_str), Some("copy restarted"));

    let mut fixture = Fixture::new();
    let calls = fixture.after([Event::Clicked(3), Event::Hovered(0), RUN]);
    assert!(
        calls.contains(&"copy 4".to_owned()),
        "moving away ends the confirmation: {calls:?}"
    );
}

#[test]
fn the_detail_opens_only_for_items_that_have_one_and_goes_back() {
    let mut fixture = Fixture::new();
    let open = || Event::Command(Command::OpenDetail);
    assert_eq!(fixture.after([open()]), ["detail copy: copy of q"]);
    assert_eq!(
        fixture.after([Event::Command(Command::CloseDetail)]),
        ["close detail"]
    );
    assert_eq!(
        fixture.after([Event::Command(Command::Down), open()]),
        ["pick 1 scrolling"]
    );
}

#[test]
fn an_unchanged_detail_stays_as_it_is_when_results_change() {
    let mut fixture = Fixture::new();
    fixture.after([Event::Command(Command::OpenDetail)]);
    fixture.panel.results_changed();
    assert_eq!(fixture.calls(), Vec::<String>::new());
}

#[test]
fn the_menu_offers_each_thing_once() {
    let mut fixture = Fixture::new();
    assert_eq!(
        fixture.after([Event::Command(Command::ShowActions)]),
        ["menu Copy “4”"],
        "pasting copies too"
    );
    let calls = fixture.after([
        Event::Command(Command::Down),
        Event::Command(Command::ShowActions),
        Event::MenuChosen(1),
    ]);
    assert_eq!(
        calls.get(1..3),
        Some(
            [
                "menu Open, Show in File Manager, Copy “/a b”".to_owned(),
                "reveal /a b".into()
            ]
            .as_slice()
        )
    );
}

#[test]
fn filling_keeps_the_panel_open() {
    let mut fixture = Fixture::new();
    let calls = fixture.after([Event::Clicked(4)]);
    assert_eq!(calls.first().map(String::as_str), Some("query \"filled\""));
    assert!(!calls.contains(&"hide".to_owned()), "{calls:?}");
}

#[test]
fn toggling_opens_then_hides_and_the_query_stays() {
    let mut fixture = Fixture::new();
    fixture.panel.asked(Request::Toggle);
    assert_eq!(fixture.calls(), ["hide"]);
    fixture.panel.asked(Request::Toggle);
    assert_eq!(fixture.calls().last().map(String::as_str), Some("show"));
    fixture.panel.asked(Request::Open);
    assert_eq!(
        fixture.calls().last().map(String::as_str),
        Some("show"),
        "opening an open panel gives it the focus"
    );
}

#[test]
fn long_text_is_cut_to_one_short_line_in_the_menu() {
    assert_eq!(menu_preview("a\n  b\tc"), "a b c");
    let cut = menu_preview(&"é".repeat(50));
    assert_eq!(cut.chars().count(), 40);
    assert!(cut.ends_with('…'));
}
