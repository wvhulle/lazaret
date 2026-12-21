use std::time::Duration;

use gtk_scene_capture::accessible_widget_lookup::{WidgetRole, WidgetTarget};
use serde_json::Value;

use super::{JourneyPaths, LONG_WAIT};
use crate::vm_journeys::{
    harness::{
        fixture_corpus::FixtureSample,
        lazaret_application::{ApplicationPage, scan_with_lazaret, show_page},
        quarantine_page::{open_quarantine_entry, show_quarantine_entry},
        session_widgets::{SessionWidgets, button, in_alert, label_containing},
        sway_windows::{KeyInput, send_keys, take_screenshot},
        ui_messages::{MessageCatalog, findings, widgets},
    },
    remote_nodes::{fake_internet::requests_to, fake_internet_protocol::FakeRoute},
};

const IGNORE_DETECTION_MENU_POSITION: usize = 1;
const MENU_ITEM_WAIT: Duration = Duration::from_secs(5);
const UPLOAD_ACCEPTED_WAIT: Duration = Duration::from_secs(90);

fn choose_menu_item_by_keyboard(
    session_widgets: &SessionWidgets,
    item_position: usize,
    opened_dialog: &WidgetTarget,
) {
    let reached_item = (0..2).any(|extra_down_presses| {
        if extra_down_presses > 0 {
            send_keys(&[KeyInput::Escape]);
            session_widgets.press(&button(widgets::more_actions_tooltip(
                &MessageCatalog::source_language(),
            )));
        }
        send_keys(&vec![KeyInput::Down; item_position + extra_down_presses]);
        send_keys(&[KeyInput::Enter]);
        session_widgets.is_shown_within(opened_dialog, MENU_ITEM_WAIT)
    });
    assert!(
        reached_item,
        "the keyboard never reached menu item {item_position}"
    );
}

fn upload_quarantined_entry_to_malwarebazaar(session_widgets: &SessionWidgets) {
    session_widgets.press(&button(findings::submit_quarantine_label(
        &MessageCatalog::source_language(),
    )));
    session_widgets.press(&in_alert(
        button(findings::malwarebazaar_sample_choice(
            &MessageCatalog::source_language(),
        )),
        findings::choose_service_heading(&MessageCatalog::source_language()),
    ));
    session_widgets.press(&in_alert(
        button(widgets::upload_publicly_button(
            &MessageCatalog::source_language(),
        )),
        widgets::upload_malwarebazaar_heading(&MessageCatalog::source_language()),
    ));
}

pub fn scan_and_quarantine_documents(
    session_widgets: &SessionWidgets,
    journey_paths: &JourneyPaths,
) {
    FixtureSample::HolidayArchive.place_at(journey_paths.document("holiday photos.zip"));
    FixtureSample::PayrollDocument.place_at(journey_paths.document("payroll-macro.docm"));
    FixtureSample::ToolbarInstaller.place_at(journey_paths.document("toolbar-setup.exe"));
    FixtureSample::EicarInvoice.place_at(journey_paths.non_utf8_document());
    scan_with_lazaret(&[&journey_paths.documents]);
    session_widgets.press_within(
        &button(widgets::quarantine_all(
            &MessageCatalog::source_language(),
            4,
        )),
        LONG_WAIT,
    );
    session_widgets.press(&in_alert(
        button(widgets::quarantine_label(&MessageCatalog::source_language())),
        widgets::move_quarantine(&MessageCatalog::source_language()),
    ));
}

pub fn check_documents_quarantined(session_widgets: &SessionWidgets) {
    [
        ("holiday photos", FixtureSample::HolidayArchive),
        ("payroll", FixtureSample::PayrollDocument),
        ("toolbar", FixtureSample::ToolbarInstaller),
        ("copy.exe", FixtureSample::EicarInvoice),
    ]
    .into_iter()
    .for_each(|(search_text, detected_sample)| {
        show_quarantine_entry(session_widgets, search_text, detected_sample);
    });
    take_screenshot("documents_quarantined");
}

pub fn upload_invoice_to_bazaar(session_widgets: &SessionWidgets) {
    open_quarantine_entry(session_widgets, "invoice", FixtureSample::EicarInvoice);
    upload_quarantined_entry_to_malwarebazaar(session_widgets);
}

pub fn check_invoice_upload_and_upload_again(session_widgets: &SessionWidgets) {
    let invoice_sha256 = FixtureSample::EicarInvoice.content_sha256();
    let upload_requests = requests_to(FakeRoute::BazaarUpload);
    let [upload_request] = upload_requests.as_slice() else {
        panic!("expected one upload, got {upload_requests:?}");
    };
    let Some(uploaded_file) = upload_request.uploaded_file("file") else {
        panic!("the upload had no file: {upload_request:?}");
    };
    assert_eq!(
        uploaded_file.uploaded_name, invoice_sha256,
        "{uploaded_file:?}"
    );
    assert_eq!(
        uploaded_file.content_sha256, invoice_sha256,
        "the upload is not the quarantined file"
    );
    let options_text = upload_request.text_field("json_data").unwrap_or("{}");
    let upload_options: Value =
        serde_json::from_str(options_text).unwrap_or_else(|parse_failure| {
            panic!("the upload options are not JSON: {parse_failure}\n{options_text}")
        });
    assert_eq!(upload_options["anonymous"], 1, "{upload_options}");
    assert!(
        upload_options["tags"][0]
            .as_str()
            .is_some_and(|signature_tag| signature_tag.starts_with("Win.Fixture.Agent-1")),
        "{upload_options}"
    );
    show_page(ApplicationPage::SentSamples);
    session_widgets.await_shown_within(
        &label_containing(findings::uploaded_waiting_malwarebazaar_list(
            &MessageCatalog::source_language(),
        )),
        UPLOAD_ACCEPTED_WAIT,
    );
    upload_invoice_to_bazaar(session_widgets);
}

pub fn ignore_detection_through_result_menu(
    session_widgets: &SessionWidgets,
    journey_paths: &JourneyPaths,
) {
    let menu_sample = journey_paths.document("menu/payroll-macro.docm");
    FixtureSample::PayrollDocument.place_at(&menu_sample);
    scan_with_lazaret(&[&menu_sample]);
    session_widgets.await_shown_within(
        &button(widgets::quarantine_all(
            &MessageCatalog::source_language(),
            1,
        )),
        LONG_WAIT,
    );
    let more_actions_label = widgets::more_actions_tooltip(&MessageCatalog::source_language());
    session_widgets.press(&button(more_actions_label.clone()));
    session_widgets.await_shown_within(
        &WidgetTarget::new(
            WidgetRole::MenuItem,
            widgets::ignore_detection_for_me(&MessageCatalog::source_language()),
        )
        .inside(WidgetTarget::new(WidgetRole::Menu, more_actions_label)),
        MENU_ITEM_WAIT,
    );
    choose_menu_item_by_keyboard(
        session_widgets,
        IGNORE_DETECTION_MENU_POSITION,
        &WidgetTarget::alert(widgets::ignore_detection_heading(
            &MessageCatalog::source_language(),
        )),
    );
    send_keys(&[KeyInput::Escape]);
}
