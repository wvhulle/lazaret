use relm4::{adw, adw::prelude::*, gtk};

use crate::{
    application_window::application_pages::{ALL_APPLICATION_PAGES, ApplicationPage},
    translated_messages,
    translated_messages::MessageCatalog,
};

pub const USAGE_DOCUMENTATION_URL: &str =
    "https://codeberg.org/wvhulle/lazaret/src/branch/main/docs/usage.md";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowShortcut {
    PreferencesShortcut,
    KeyboardShortcutsShortcut,
    HelpShortcut,
    CloseWindowShortcut,
    QuitShortcut,
}

pub const ALL_WINDOW_SHORTCUTS: [WindowShortcut; 5] = [
    WindowShortcut::PreferencesShortcut,
    WindowShortcut::KeyboardShortcutsShortcut,
    WindowShortcut::HelpShortcut,
    WindowShortcut::CloseWindowShortcut,
    WindowShortcut::QuitShortcut,
];

impl WindowShortcut {
    pub const fn action_name(self) -> &'static str {
        match self {
            Self::PreferencesShortcut => "app.preferences",
            Self::KeyboardShortcutsShortcut => "app.shortcuts",
            Self::HelpShortcut => "win.help",
            Self::CloseWindowShortcut => "window.close",
            Self::QuitShortcut => "app.quit",
        }
    }

    pub const fn keyboard_accelerator(self) -> &'static str {
        match self {
            Self::PreferencesShortcut => "<Control>comma",
            Self::KeyboardShortcutsShortcut => "<Control>question",
            Self::HelpShortcut => "F1",
            Self::CloseWindowShortcut => "<Control>w",
            Self::QuitShortcut => "<Control>q",
        }
    }

    fn shortcut_title(self, message_catalog: &MessageCatalog) -> String {
        match self {
            Self::PreferencesShortcut => {
                translated_messages::window::preferences_label(message_catalog)
            }
            Self::KeyboardShortcutsShortcut => {
                translated_messages::window::keyboard_shortcuts_menu_item(message_catalog)
            }
            Self::HelpShortcut => translated_messages::window::help_menu_item(message_catalog),
            Self::CloseWindowShortcut => {
                translated_messages::window::close_window_shortcut(message_catalog)
            }
            Self::QuitShortcut => translated_messages::window::quit_menu_item(message_catalog),
        }
    }
}

pub fn register_window_shortcuts() {
    let main_application = relm4::main_application();
    ALL_WINDOW_SHORTCUTS
        .into_iter()
        .for_each(|window_shortcut| {
            main_application.set_accels_for_action(
                window_shortcut.action_name(),
                &[window_shortcut.keyboard_accelerator()],
            );
        });
}

pub fn page_help_url(application_page: ApplicationPage) -> String {
    format!(
        "{USAGE_DOCUMENTATION_URL}#{}",
        application_page.usage_heading_anchor()
    )
}

fn readable_accelerator(keyboard_accelerator: &str) -> String {
    gtk::accelerator_parse(keyboard_accelerator).map_or_else(
        || keyboard_accelerator.to_owned(),
        |(accelerator_key, accelerator_modifiers)| {
            gtk::accelerator_get_label(accelerator_key, accelerator_modifiers).to_string()
        },
    )
}

fn shortcut_row(shortcut_title: &str, keyboard_accelerator: &str) -> adw::ActionRow {
    let accelerator_label = gtk::Label::builder()
        .label(readable_accelerator(keyboard_accelerator))
        .valign(gtk::Align::Center)
        .css_classes(["keycap"])
        .build();
    let shortcut_row = adw::ActionRow::builder().title(shortcut_title).build();
    shortcut_row.add_suffix(&accelerator_label);
    shortcut_row
}

fn window_shortcuts_group(message_catalog: &MessageCatalog) -> adw::PreferencesGroup {
    let window_group = adw::PreferencesGroup::builder()
        .title(translated_messages::window::window_shortcuts_group(
            message_catalog,
        ))
        .build();
    ALL_WINDOW_SHORTCUTS
        .into_iter()
        .for_each(|window_shortcut| {
            window_group.add(&shortcut_row(
                &window_shortcut.shortcut_title(message_catalog),
                window_shortcut.keyboard_accelerator(),
            ));
        });
    window_group
}

fn page_shortcuts_group(message_catalog: &MessageCatalog) -> adw::PreferencesGroup {
    let pages_group = adw::PreferencesGroup::builder()
        .title(translated_messages::window::page_shortcuts_group(
            message_catalog,
        ))
        .build();
    ALL_APPLICATION_PAGES
        .into_iter()
        .for_each(|application_page| {
            let page_title = application_page.page_title(message_catalog);
            application_page
                .keyboard_accelerators()
                .iter()
                .for_each(|keyboard_accelerator| {
                    pages_group.add(&shortcut_row(&page_title, keyboard_accelerator));
                });
        });
    pages_group
}

pub fn keyboard_shortcuts_dialog(message_catalog: &MessageCatalog) -> adw::PreferencesDialog {
    let shortcuts_page = adw::PreferencesPage::new();
    shortcuts_page.add(&window_shortcuts_group(message_catalog));
    shortcuts_page.add(&page_shortcuts_group(message_catalog));
    let shortcuts_dialog = adw::PreferencesDialog::builder()
        .title(translated_messages::window::keyboard_shortcuts_menu_item(
            message_catalog,
        ))
        .search_enabled(true)
        .build();
    shortcuts_dialog.add(&shortcuts_page);
    shortcuts_dialog
}

#[cfg(test)]
mod keyboard_shortcuts_dialog_tests {
    use super::*;

    fn heading_anchor(heading_text: &str) -> String {
        heading_text
            .to_lowercase()
            .chars()
            .filter_map(|heading_character| match heading_character {
                ' ' | '-' => Some('-'),
                kept_character if kept_character.is_alphanumeric() => Some(kept_character),
                _dropped_character => None,
            })
            .collect()
    }

    fn usage_heading_anchors() -> Vec<String> {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/usage.md"))
            .lines()
            .filter_map(|usage_line| usage_line.strip_prefix("## "))
            .map(heading_anchor)
            .collect()
    }

    #[test]
    fn every_page_help_link_points_at_a_usage_heading() {
        let heading_anchors = usage_heading_anchors();
        ALL_APPLICATION_PAGES
            .into_iter()
            .for_each(|application_page| {
                assert!(
                    heading_anchors
                        .iter()
                        .any(|heading_anchor| heading_anchor
                            == application_page.usage_heading_anchor()),
                    "docs/usage.md has no heading for {}",
                    application_page.usage_heading_anchor()
                );
            });
    }

    #[test]
    fn every_window_shortcut_has_its_own_accelerator() {
        let mut keyboard_accelerators: Vec<_> = ALL_WINDOW_SHORTCUTS
            .into_iter()
            .map(WindowShortcut::keyboard_accelerator)
            .chain(
                ALL_APPLICATION_PAGES
                    .into_iter()
                    .flat_map(|application_page| application_page.keyboard_accelerators())
                    .copied(),
            )
            .collect();
        let accelerator_count = keyboard_accelerators.len();
        keyboard_accelerators.sort_unstable();
        keyboard_accelerators.dedup();
        assert_eq!(keyboard_accelerators.len(), accelerator_count);
    }
}
