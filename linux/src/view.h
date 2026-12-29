// The panel's view, in Qt Widgets, behind a C interface that `view.rs` mirrors. The view draws
// what it's told and reports what the user does; every decision is made in Rust.
//
// Everything but `view_post` is called on the thread that called `view_create`, which `view_run`
// then blocks. Handlers are called on it too, from the event loop and never from within a `view_`
// call, so a handler may call back into the view.
#pragma once

#include <cstddef>
#include <cstdint>

extern "C" {

// UTF-8, borrowed for the call.
struct Text {
    const char *data;
    size_t length;
};

enum class IconKind : uint8_t {
    // `text` is an icon theme's names for it, separated by spaces, the first there is winning.
    Theme,
    // `text` is the path of a file whose type's icon shows.
    File,
    // `text` is the path of a PNG or SVG.
    Image,
    // As `Image`, but only its shape shows, in the text's colour.
    Template,
    // A swatch of `colour`, as 0xAARRGGBB.
    Colour,
    // The launcher's own.
    Launcher,
};

struct RowIcon {
    IconKind kind;
    uint32_t colour;
    Text text;
};

struct Row {
    // A group's name, which `title` holds, rather than an item.
    bool header;
    // Nothing runs on ↵.
    bool muted;
    Text title;
    Text subtitle;
    RowIcon icon;
};

struct DetailSection {
    Text html;
    // What Ctrl+C copies while the section is picked.
    Text copied;
};

// The keys the panel acts on, wherever the focus is in it.
enum class Command : uint8_t {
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
};

struct Handlers {
    void (*command)(Command command);
    void (*query_changed)(Text query);
    // The pointer moved onto an item, or let go of one; counted without the headers.
    void (*hovered)(size_t item);
    void (*clicked)(size_t item);
    // An entry of the menu `view_show_menu` opened.
    void (*menu_chosen)(size_t entry);
    void (*link_opened)(Text address);
    void (*focused)();
    void (*unfocused)();
};

// The launcher's icon as a PNG, for a copy that isn't installed. Made in Rust.
Text launcher_icon_png();

void view_create(Handlers handlers);
int view_run();
void view_quit();

// Runs `call` with `context` on the view's thread soon; from any thread.
void view_post(void (*call)(void *), void *context);

// As `view_post`, after `milliseconds`, and only from the view's thread.
void view_after(int milliseconds, void (*call)(void *), void *context);

void view_set_compact(bool compact);
void view_set_opacity(uint8_t percent);
// Opens the panel on the active screen with the keyboard's focus.
void view_show();
void view_hide();
// Replaces the query without calling `query_changed`.
void view_set_query(Text query);
// Colours the query's start, `keyword`; none of it when empty.
void view_set_keyword(Text keyword);
void view_set_loading(bool loading);
// What the empty query's end says; nothing when empty.
void view_set_notice(Text notice, bool warns);
void view_show_rows(const Row *rows, size_t count, size_t picked);
void view_pick(size_t item, bool scroll);
// Shows an item's detail in place of the query and rows, or replaces the one showing, keeping
// its place.
void view_show_detail(Text title, const DetailSection *sections, size_t count);
void view_close_detail();
void view_show_menu(const Text *entries, size_t count);
void view_copy(Text text);
void view_alert(Text title, Text detail);
// Opens a file or web address in its default app, and says in an alert if it can't open `name`.
void view_open(Text address, Text name);
// Launches the app of the `.desktop` file `app`, and says so in an alert if it can't.
void view_launch(Text app);
// Runs a program with one argument, giving its window the focus.
void view_run_command(Text executable, Text argument);
}
