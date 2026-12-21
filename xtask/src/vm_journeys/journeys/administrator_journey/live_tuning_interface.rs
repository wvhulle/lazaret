use gtk_scene_capture::accessible_widget_lookup::{WidgetRole, WidgetTarget};

use super::SHORT_WAIT;
use crate::vm_journeys::harness::{
    lazaret_application::{ApplicationPage, show_page},
    session_widgets::{
        DEFAULT_WIDGET_TIMEOUT, SessionWidgets, button, in_alert, in_expanded_row, in_row,
        label_containing, row_titled,
    },
    sway_windows::take_screenshot,
    system_commands::{root_file_text, root_file_text_or_empty},
    ui_messages::{MessageCatalog, host, widgets},
};

const MAX_THREADS: &str = "MaxThreads";
const MERGED_CONFIG: &str = "/run/lazaret/clamd.conf";
const OVERRIDES_FILE: &str = "/var/lib/lazaret/live-overrides.toml";

fn max_threads_editor() -> WidgetTarget {
    WidgetTarget::new(WidgetRole::SpinButton, MAX_THREADS)
}

fn change_confirmation() -> WidgetTarget {
    WidgetTarget::alert(widgets::change_setting(&MessageCatalog::source_language()))
}

fn show_scan_engine_page(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::ScanEngine);
    session_widgets.await_any_shown(&[row_titled(MAX_THREADS), max_threads_editor()], SHORT_WAIT);
}

fn edit_max_threads(session_widgets: &SessionWidgets, new_value: u32) {
    session_widgets.set_spin_value(&max_threads_editor(), f64::from(new_value));
    session_widgets.press(&in_expanded_row(
        button(widgets::apply_tooltip(&MessageCatalog::source_language())),
        MAX_THREADS,
    ));
    assert!(
        session_widgets.is_shown_within(&change_confirmation(), DEFAULT_WIDGET_TIMEOUT),
        "the MaxThreads editor showed no confirmation: {}",
        session_widgets.describe_widget_input(&max_threads_editor())
    );
}

pub fn check_engine_settings_sources(session_widgets: &SessionWidgets) {
    show_scan_engine_page(session_widgets);
    session_widgets.await_shown(&label_containing(widgets::source_nixos_tag(
        &MessageCatalog::source_language(),
    )));
    take_screenshot("scanner_engine_sources");
}

pub fn copy_disallowed_setting_line(session_widgets: &SessionWidgets) {
    let merged_before_copy = root_file_text(MERGED_CONFIG);
    let overrides_before_copy = root_file_text_or_empty(OVERRIDES_FILE);
    let heuristic_title = widgets::heuristic_detections(&MessageCatalog::source_language());
    session_widgets.press(&row_titled(heuristic_title.clone()));
    session_widgets.await_shown(&label_containing(
        widgets::route_outside_allowlist_explanation(&MessageCatalog::source_language()),
    ));
    session_widgets.press(&in_expanded_row(
        button(widgets::copy_configuration_line_button(
            &MessageCatalog::source_language(),
        )),
        heuristic_title,
    ));
    session_widgets.await_shown(&label_containing(
        widgets::nothing_applied_choose_description(&MessageCatalog::source_language()),
    ));
    session_widgets.press(&button(widgets::copy_line_label(
        &MessageCatalog::source_language(),
    )));
    session_widgets.await_shown_within(
        &label_containing(widgets::change_snippet_copied(
            &MessageCatalog::source_language(),
        )),
        SHORT_WAIT,
    );
    take_screenshot("copy_only_setting");
    assert_eq!(
        root_file_text(MERGED_CONFIG),
        merged_before_copy,
        "copying a line changed clamd"
    );
    assert_eq!(
        root_file_text_or_empty(OVERRIDES_FILE),
        overrides_before_copy,
        "copying a line changed the stored changes"
    );
}

pub fn confirm_max_threads_change(session_widgets: &SessionWidgets) {
    edit_max_threads(session_widgets, 8);
    take_screenshot("confirm_change");
    session_widgets.press(&in_alert(
        button(widgets::apply_label(&MessageCatalog::source_language())),
        widgets::change_setting(&MessageCatalog::source_language()),
    ));
}

pub fn cancel_second_max_threads_change(session_widgets: &SessionWidgets) {
    show_scan_engine_page(session_widgets);
    edit_max_threads(session_widgets, 10);
    session_widgets.await_shown(&label_containing(host::key_now_current_new(
        &MessageCatalog::source_language(),
        MAX_THREADS,
        8,
        10,
    )));
    take_screenshot("confirm_second_change");
    session_widgets.press(&in_alert(
        button(widgets::cancel_engine(&MessageCatalog::source_language())),
        widgets::change_setting(&MessageCatalog::source_language()),
    ));
}

pub fn revert_max_threads_in_row(session_widgets: &SessionWidgets) {
    show_scan_engine_page(session_widgets);
    session_widgets.await_shown(&in_expanded_row(
        label_containing(widgets::source_runtime_nixos_explanation(
            &MessageCatalog::source_language(),
        )),
        MAX_THREADS,
    ));
    take_screenshot("runtime_change_in_row");
    session_widgets.press(&in_expanded_row(
        button(widgets::revert_change_button(
            &MessageCatalog::source_language(),
        )),
        MAX_THREADS,
    ));
}

pub fn check_max_threads_from_system(session_widgets: &SessionWidgets) {
    session_widgets.await_shown(&in_row(
        label_containing(widgets::source_nixos_tag(&MessageCatalog::source_language())),
        MAX_THREADS,
    ));
}
