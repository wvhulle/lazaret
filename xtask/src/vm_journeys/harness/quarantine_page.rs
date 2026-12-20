use gtk_scene_capture::accessible_widget_lookup::{NameMatch, WidgetRole, WidgetTarget};

use crate::vm_journeys::harness::{
    fixture_corpus::FixtureSample,
    lazaret_application::{ApplicationPage, show_page},
    session_widgets::{SessionWidgets, button},
    ui_messages::{MessageCatalog, findings},
};

fn quarantine_search_field() -> WidgetTarget {
    WidgetTarget::new(WidgetRole::Entry, "").matching_names(NameMatch::ContainedName)
}

fn quarantine_row_detected_as(detected_sample: FixtureSample) -> WidgetTarget {
    WidgetTarget::list_item(detected_sample.signature_prefix())
        .matching_names(NameMatch::ContainedName)
}

fn show_quarantine_list(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::Detections);
    show_page(ApplicationPage::Quarantine);
    let back_button = button(findings::back_quarantine_tooltip(
        &MessageCatalog::source_language(),
    ));
    if session_widgets.is_shown(&back_button) {
        session_widgets.press(&back_button);
    }
}

pub fn show_quarantine_entry(
    session_widgets: &SessionWidgets,
    search_text: &str,
    detected_sample: FixtureSample,
) -> WidgetTarget {
    show_quarantine_list(session_widgets);
    if !session_widgets.is_shown(&quarantine_search_field()) {
        session_widgets.press(&WidgetTarget::toggle_button(findings::search_tooltip(
            &MessageCatalog::source_language(),
        )));
    }
    session_widgets.type_into(&quarantine_search_field(), search_text);
    let entry_row = quarantine_row_detected_as(detected_sample);
    session_widgets.await_shown(&entry_row);
    entry_row
}

pub fn open_quarantine_entry(
    session_widgets: &SessionWidgets,
    search_text: &str,
    detected_sample: FixtureSample,
) {
    let entry_row = show_quarantine_entry(session_widgets, search_text, detected_sample);
    session_widgets.press(&entry_row);
    session_widgets.await_shown(&button(findings::trust_label(
        &MessageCatalog::source_language(),
    )));
}
