// The settings window's view, which `settings_view.rs` mirrors. As with `view.h`, it draws what
// it's told and reports what the user does. It runs with `view_run` and `view_post`.
#pragma once

#include "view.h"

extern "C" {

enum class FieldKind : uint8_t {
    // Its value is `true` or `false`.
    Toggle,
    Text,
    // Items separated by commas.
    List,
    // One of `choices`.
    Choice,
    // Written as the config file does, such as `ctrl+alt+left`.
    Hotkey,
    // Also `none`.
    OptionalHotkey,
    // Its value is `stored`, or empty without one. Never the secret.
    Secret,
};

struct Field {
    FieldKind kind;
    Text title;
    Text description;
    const Text *choices;
    size_t choice_count;
};

struct Page {
    // The heading it's under in the sidebar; empty for the first ones.
    Text group;
    Text title;
    RowIcon icon;
    Text description;
    const Field *fields;
    size_t field_count;
};

// Fields are told apart by their page and their place on it.
struct SettingsHandlers {
    void (*changed)(size_t page, size_t field, Text value);
    void (*secret_removed)(size_t page, size_t field);
    void (*file_opened)();
    // The window came to the front, so something else may have changed what it shows.
    void (*activated)();
};

// Descriptions and problems are HTML.
void settings_create(SettingsHandlers handlers, const Page *pages, size_t count);
// Brings the window to the front with the token of the app that asked, which Wayland needs.
void settings_raise(Text token);
void settings_set_value(size_t page, size_t field, Text value);
void settings_set_busy(size_t page, size_t field, bool busy);
// Clears what was typed in a secret's field.
void settings_secret_saved(size_t page, size_t field);
// Below the field, or above every page; none when empty.
void settings_set_problem(size_t page, size_t field, Text problem);
void settings_show_problem(Text problem);
}
