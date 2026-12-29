//! What the panel does: which rows and detail it shows, and what each key and click runs.

use std::path::Path;
use std::time::Instant;

use launcher_config::Density;
use launcher_core::{Action, Group, Icon, Item, PluginId, Section, SettingsPage, log};
use launcher_plugins::Launcher;
use launcher_window::{DEFAULT_BINDINGS, WindowAction};

use crate::bus::Request;
use crate::hotkeys::{Binding, Hotkeys};
use crate::html;
use crate::view::{Command, Event, Row, View, is_desktop_entry};
use crate::windows::Windows;

/// The id of the hotkey that opens the panel.
const OPEN: &str = "open";

/// An item shown, and the plugin it's from.
#[derive(Clone)]
struct Shown {
    plugin: PluginId,
    item: Item,
}

pub struct Panel<V> {
    launcher: Launcher,
    view: V,
    hotkeys: Option<Hotkeys>,
    /// `None` where the desktop lets no app move windows, which then have no hotkeys.
    windows: Option<Windows>,
    query: String,
    /// Every group's items, in the order shown.
    items: Vec<Shown>,
    picked: usize,
    /// The picked item with the action that waits for its second ↵, which its row asks for.
    confirming: Option<Shown>,
    /// The sections of the picked item's detail while it shows.
    detail: Option<OpenDetail>,
    /// The entries of the menu shown last.
    menu: Vec<Shown>,
    visible: bool,
    /// The rows are behind the results, for when they next show.
    stale: bool,
    /// When the panel was asked for, until it has the focus.
    summoned: Option<Instant>,
}

struct OpenDetail {
    title: String,
    subtitle: String,
    sections: Vec<Section>,
}

impl<V: View> Panel<V> {
    pub fn new(
        launcher: Launcher,
        view: V,
        hotkeys: Option<Hotkeys>,
        windows: Option<Windows>,
    ) -> Self {
        Self {
            launcher,
            view,
            hotkeys,
            windows,
            query: String::new(),
            items: Vec::new(),
            picked: 0,
            confirming: None,
            detail: None,
            menu: Vec::new(),
            visible: false,
            // So the first opening asks for the plugins' notice.
            stale: true,
            summoned: None,
        }
    }

    pub fn alert(&mut self, title: &str, detail: &str) {
        // The panel is above every window, the alert's too.
        if self.visible {
            self.hide();
        }
        self.view.alert(title, detail);
    }

    /// Takes up the settings the launcher has read, and says what's wrong with them.
    pub fn apply_settings(&mut self) {
        let config = self.launcher.config();
        self.view.set_compact(config.density == Density::Compact);
        self.view.set_opacity(config.opacity);
        let bindings: Vec<Binding> = config
            .hotkeys()
            .into_iter()
            .filter(|setting| setting.action.is_none() || self.windows.is_some())
            .map(|setting| Binding {
                id: setting.action.map_or(OPEN, WindowAction::name).into(),
                title: setting
                    .action
                    .map_or("Open Launcher", WindowAction::title)
                    .into(),
                setting: format!("{} = \"{}\"", setting.name, setting.hotkey),
                hotkey: setting.hotkey,
            })
            .collect();
        let mut problems: Vec<String> = self.launcher.problem().into_iter().collect();
        if let Some(hotkeys) = &mut self.hotkeys {
            problems.extend(hotkeys.register(bindings));
        }
        if self.visible {
            self.refresh();
        }
        self.show_problems(&problems);
    }

    pub fn show_problems(&mut self, problems: &[String]) {
        if problems.is_empty() {
            return;
        }
        for problem in problems {
            log!("{problem}");
        }
        self.alert("Some settings don't work", &problems.join("\n\n"));
    }

    /// What another process asked for.
    pub fn asked(&mut self, request: Request) {
        match request {
            Request::Toggle if self.visible => self.hide(),
            Request::Open | Request::Toggle => self.summon(Instant::now()),
            Request::Reload => {
                if self.launcher.reload_changed() {
                    self.apply_settings();
                }
            }
        }
    }

    pub fn hotkey_pressed(&mut self, id: &str) {
        if id == OPEN {
            self.summon(Instant::now());
            return;
        }
        let action = DEFAULT_BINDINGS
            .iter()
            .map(|binding| binding.action)
            .find(|action| action.name() == id);
        let (Some(action), Some(windows)) = (action, &self.windows) else {
            log!("no hotkey {id}");
            return;
        };
        windows.perform(action);
        // So KWin gives the focus back to the window to move.
        if self.visible {
            self.hide();
        }
    }

    /// Opens the panel with `query`, asked for at `summoned`.
    pub fn open_with(&mut self, query: &str, summoned: Instant) {
        query.clone_into(&mut self.query);
        self.view.set_query(query);
        self.refresh();
        self.summon(summoned);
    }

    fn summon(&mut self, at: Instant) {
        self.close_detail();
        self.launcher.plugins().shown();
        if self.stale {
            self.refresh();
        }
        if !self.visible {
            self.visible = true;
            self.summoned = Some(at);
        }
        self.view.show();
    }

    fn hide(&mut self) {
        self.close_detail();
        self.visible = false;
        self.view.set_loading(false);
        self.view.hide();
        self.launcher.hidden();
        // Hiding ended it, so the row must show its item when the panel comes back.
        self.stale |= self.confirming.is_some();
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Command(command) => self.command(command),
            Event::QueryChanged(query) => {
                self.query = query;
                self.refresh();
            }
            Event::Hovered(item) => {
                if item != self.picked {
                    self.picked = self.launcher.pick(item);
                    // Without scrolling, which would slide another row under the pointer.
                    self.view.pick(self.picked, false);
                    self.redraw_ended_confirmation();
                }
            }
            Event::Clicked(item) => self.choose(item),
            Event::MenuChosen(entry) => {
                if let Some(entry) = self.menu.get(entry).cloned() {
                    self.activate(&entry);
                }
            }
            Event::LinkOpened(address) => {
                self.open(&address, "the link");
                self.clear_and_hide();
            }
            Event::Focused => {
                if let Some(summoned) = self.summoned.take() {
                    let milliseconds = summoned.elapsed().as_secs_f64() * 1000.0;
                    log!("summon to focus: {milliseconds:.1} ms");
                }
            }
            Event::Unfocused => self.hide(),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Up | Command::Down => {
                if self.items.is_empty() {
                    return;
                }
                self.picked = if command == Command::Up {
                    self.launcher.up()
                } else {
                    self.launcher.down()
                };
                self.view.pick(self.picked, true);
                self.redraw_ended_confirmation();
            }
            Command::Run => self.choose(self.picked),
            Command::OpenDetail => {
                if self
                    .items
                    .get(self.picked)
                    .is_some_and(|shown| shown.item.has_detail)
                {
                    self.open_detail(self.picked);
                }
            }
            Command::CloseDetail => {
                self.close_detail();
                if self.stale {
                    self.refresh();
                }
            }
            Command::Hide => self.hide(),
            Command::ShowActions => self.show_actions(),
            Command::OpenSettings => self.view.open_settings(),
            Command::OpenSettingsFile => self.open_settings_file(),
            Command::Reload => {
                if self.launcher.reload() {
                    self.apply_settings();
                }
            }
            Command::Quit => self.view.quit(),
        }
    }

    /// A plugin's background work finished: the results may differ, or an invoked plugin produced
    /// an action to run.
    pub fn results_changed(&mut self) {
        if let Some(action) = self.launcher.plugins().take_action() {
            match action.confirmed() {
                Action::Fill(text) => self.fill(text),
                Action::Invoke { .. } => {}
                action => {
                    self.run(action);
                    self.clear_and_hide();
                }
            }
            return;
        }
        if self.visible {
            self.refresh();
        } else {
            self.stale = true;
        }
    }

    pub fn confirmation_ended(&mut self) {
        if self.confirming.is_some() && self.visible && self.detail.is_none() {
            self.refresh();
        }
    }

    /// The core ends a confirmation when the selection moves, so its row shows its item again.
    fn redraw_ended_confirmation(&mut self) {
        if self.confirming.is_some() {
            self.refresh();
        }
    }

    /// Asks for the query's results and shows them. For the same query, the item the user moved to
    /// stays picked, as rows may come and go; otherwise the top result is.
    fn refresh(&mut self) {
        self.stale = false;
        let (groups, picked, loading) = self.launcher.query(&self.query);
        let opened = self.launcher.take_detail();
        self.picked = opened.unwrap_or(picked);
        self.view.set_loading(loading && self.visible);
        let confirming = self.launcher.confirming().map(|(plugin, item, remaining)| {
            self.view.end_confirmation_after(remaining);
            Shown {
                plugin,
                item: item.clone(),
            }
        });
        self.confirming = confirming;
        let notice = self
            .query
            .is_empty()
            .then(|| self.launcher.plugin_notice())
            .flatten();
        match notice {
            Some(notice) => self.view.set_notice(&notice.text, notice.warns),
            None => self.view.set_notice("", false),
        }
        if self.detail.is_none() {
            self.view.show_rows(
                &rows(&groups, self.picked, self.confirming.as_ref()),
                self.picked,
            );
        }
        self.items = groups
            .into_iter()
            .flat_map(|group| {
                group.items.into_iter().map(move |item| Shown {
                    plugin: group.plugin,
                    item,
                })
            })
            .collect();
        if self.detail.is_some() {
            // The rows are behind it, so they wait until it closes: an answer streaming into it
            // comes here many times a second.
            self.stale = true;
            self.update_detail();
        } else if opened.is_some() {
            self.open_detail(self.picked);
        }
    }

    fn sections_of(&mut self, shown: &Shown) -> Vec<Section> {
        self.launcher
            .plugins()
            .detail(shown.plugin, &self.query, &shown.item)
    }

    fn open_detail(&mut self, index: usize) {
        // Going back after a refresh returns to the item the detail showed.
        self.picked = self.launcher.pick(index);
        self.redraw_ended_confirmation();
        let Some(shown) = self.items.get(self.picked).cloned() else {
            return;
        };
        // Built only now, as most items are never opened.
        let sections = self.sections_of(&shown);
        self.show_detail(shown.item, sections);
    }

    fn show_detail(&mut self, item: Item, sections: Vec<Section>) {
        let shown: Vec<_> = sections.iter().map(html::section).collect();
        self.view.show_detail(&item.title, &shown);
        self.detail = Some(OpenDetail {
            title: item.title,
            subtitle: item.subtitle,
            sections,
        });
    }

    /// Shows the open detail's sections again if its item's changed, such as while a plugin
    /// streams its answer.
    fn update_detail(&mut self) {
        let Some(shown) = self.items.get(self.picked).cloned() else {
            return;
        };
        let sections = self.sections_of(&shown);
        if self.detail.as_ref().is_some_and(|detail| {
            detail.title == shown.item.title
                && detail.subtitle == shown.item.subtitle
                && detail.sections != sections
        }) {
            self.show_detail(shown.item, sections);
        }
    }

    fn close_detail(&mut self) {
        if self.detail.take().is_some() {
            self.view.close_detail();
        }
    }

    fn choose(&mut self, index: usize) {
        let Some(shown) = self.items.get(index).cloned() else {
            self.clear_and_hide();
            return;
        };
        // The row shows the confirmation in place of its item, so ↵ runs what it asks about.
        let chosen = self
            .confirming
            .clone()
            .filter(|_| index == self.picked)
            .unwrap_or(shown);
        self.activate(&chosen);
    }

    /// Runs `chosen`'s action, or when it needs confirming and this is the first ↵ on it, shows
    /// the row asking for a second.
    fn activate(&mut self, chosen: &Shown) {
        if matches!(chosen.item.action, Action::Confirm { .. })
            && !self.launcher.confirm(chosen.plugin, &chosen.item)
        {
            self.close_detail();
            self.refresh();
            return;
        }
        match chosen.item.action.confirmed() {
            Action::Nothing => {}
            Action::Fill(text) => {
                self.close_detail();
                self.fill(text);
            }
            Action::Invoke { .. } => {
                self.close_detail();
                self.launcher
                    .plugins()
                    .invoke(chosen.plugin, &self.query, &chosen.item);
                self.refresh();
            }
            action => {
                // Before hiding: only the focused window may set the clipboard or hand its focus
                // to the app it opens.
                let ran = self.run(action);
                let query = self.query.clone();
                self.clear_and_hide();
                if ran {
                    self.launcher
                        .plugins()
                        .ran(chosen.plugin, &query, &chosen.item.action);
                }
            }
        }
    }

    /// Runs an action that closes the panel; returns whether it worked.
    fn run(&mut self, action: &Action) -> bool {
        match action {
            // Wayland has no way to type into another app without asking the user each session, so
            // the text to paste is copied.
            Action::Copy(text) | Action::Paste(text) => {
                self.view.copy(text);
                true
            }
            Action::Open(path) if is_desktop_entry(path) => match path.to_str() {
                Some(app) => {
                    self.view.launch(app);
                    true
                }
                None => {
                    log!("can't launch {}, whose name isn't UTF-8", path.display());
                    false
                }
            },
            Action::Open(path) => self.open_file(path),
            Action::Reveal(path) => {
                self.view.reveal(path);
                true
            }
            Action::OpenUrl(address) => {
                // The host only: the rest can be a search, and the log is kept on disk.
                let host = url::Url::parse(address)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned));
                self.open(address, host.as_deref().unwrap_or("the web address"))
            }
            Action::OpenSettings(SettingsPage::General) => {
                self.view.open_settings();
                true
            }
            Action::OpenSettings(SettingsPage::Plugins) => {
                self.alert(
                    "Update plugins in a terminal",
                    "`launcher plugin outdated` lists the plugins with updates, and `launcher \
                     plugin install NAME` updates one or installs another.",
                );
                false
            }
            Action::Fill(_) | Action::Invoke { .. } | Action::Nothing | Action::Confirm { .. } => {
                false
            }
        }
    }

    fn open_file(&mut self, path: &Path) -> bool {
        match url::Url::from_file_path(path) {
            Ok(address) => self.open(address.as_str(), &path.display().to_string()),
            Err(()) => {
                log!("can't open {}, which isn't a full path", path.display());
                false
            }
        }
    }

    /// Opens a file or web address, called `name` in messages.
    fn open(&mut self, address: &str, name: &str) -> bool {
        let opened = self.view.open(address);
        if !opened {
            log!("can't open {name}");
            self.alert(&format!("Can't open {name}"), "No app opened it.");
        }
        opened
    }

    /// Opens the config file in its editor, writing it first when there's none.
    fn open_settings_file(&mut self) {
        match launcher_config::file_to_edit() {
            Ok(path) => {
                self.open_file(&path);
            }
            Err(problem) => {
                log!("{problem}");
                self.alert("Can't open the settings", &problem);
            }
        }
    }

    fn fill(&mut self, text: &str) {
        text.clone_into(&mut self.query);
        self.view.set_query(text);
        self.refresh();
    }

    fn clear_and_hide(&mut self) {
        // First, so refreshing drops the rows behind it.
        self.close_detail();
        self.fill("");
        self.hide();
    }

    /// Shows the picked item's actions. Built each time, as most items' menus are never opened.
    fn show_actions(&mut self) {
        let Some(shown) = self.items.get(self.picked).cloned() else {
            return;
        };
        let actions = self
            .launcher
            .plugins()
            .actions(shown.plugin, &self.query, &shown.item);
        self.menu = Vec::new();
        let mut titles = Vec::new();
        for action in actions {
            let title = menu_title(&action);
            // Copying and pasting a text do the same here.
            if titles.contains(&title) {
                continue;
            }
            titles.push(title);
            self.menu.push(Shown {
                plugin: shown.plugin,
                item: Item {
                    action,
                    ..shown.item.clone()
                },
            });
        }
        if !titles.is_empty() {
            self.view.show_menu(&titles);
        }
    }
}

fn rows<'a>(groups: &'a [Group], picked: usize, confirming: Option<&'a Shown>) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    let mut index = 0;
    for group in groups {
        rows.push(Row::Header(&group.name));
        for item in &group.items {
            let asking =
                confirming
                    .filter(|_| index == picked)
                    .and_then(|shown| match &shown.item.action {
                        Action::Confirm { prompt, .. } => Some(prompt),
                        _ => None,
                    });
            rows.push(match asking {
                Some(prompt) => Row::Item {
                    title: prompt,
                    subtitle: "↵ again to confirm".into(),
                    icon: &Icon::Warning,
                    muted: false,
                },
                None => Row::Item {
                    title: &item.title,
                    subtitle: subtitle(item),
                    icon: &item.icon,
                    muted: item.action == Action::Nothing,
                },
            });
            index += 1;
        }
    }
    rows
}

/// The item's own, then the keys that act on it: the shell names its own keys, so plugins'
/// subtitles say only what an item is.
fn subtitle(item: &Item) -> String {
    let run = match item.action.confirmed() {
        Action::Copy(_) | Action::Paste(_) => "↵ copies",
        Action::Open(_) | Action::OpenUrl(_) | Action::OpenSettings(_) => "↵ opens",
        Action::Reveal(_) => "↵ shows in the file manager",
        Action::Fill(_) => "↵ fills",
        Action::Invoke { .. } => "↵ runs",
        Action::Nothing | Action::Confirm { .. } => "",
    };
    let detail = if item.has_detail { "→ details" } else { "" };
    [item.subtitle.as_str(), run, detail]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn menu_title(action: &Action) -> String {
    let title = match action.confirmed() {
        Action::Copy(text) | Action::Paste(text) => format!("Copy “{}”", menu_preview(text)),
        Action::Open(_) | Action::OpenUrl(_) | Action::OpenSettings(_) => "Open".into(),
        Action::Reveal(_) => "Show in File Manager".into(),
        Action::Fill(_) => "Fill".into(),
        Action::Invoke { title, .. } => title.to_string(),
        Action::Nothing | Action::Confirm { .. } => String::new(),
    };
    // An ellipsis marks a command that asks before it acts.
    match action {
        Action::Confirm { .. } => title + "…",
        _ => title,
    }
}

/// `text` on one line, each run of whitespace one space, and cut to 40 characters, as a token's
/// claims would make the menu as wide as the screen.
fn menu_preview(text: &str) -> String {
    const LIMIT: usize = 40;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LIMIT {
        return line;
    }
    line.chars().take(LIMIT - 1).chain(['…']).collect()
}

#[cfg(test)]
mod tests;
