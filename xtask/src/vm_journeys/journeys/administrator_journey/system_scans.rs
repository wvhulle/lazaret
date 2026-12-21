use std::{path::Path, time::Duration};

use gtk_scene_capture::accessible_widget_lookup::WidgetTarget;

use super::SHORT_WAIT;
use crate::vm_journeys::harness::{
    desktop_notifications::notifications_mentioning,
    fixture_corpus::FixtureSample,
    journey_progress::SAMPLE_HOME,
    lazaret_application::{ApplicationPage, show_page},
    session_widgets::{SessionWidgets, button, label_containing},
    sway_windows::take_screenshot,
    ui_messages::{MessageCatalog, findings, scans, text_before_placeholder, window},
};

const SCHEDULE_TIMER: &str = ".config/systemd/user/lazaret-scheduled-scan.timer";
const LOCKED_CONTROL_WAIT: Duration = Duration::from_secs(5);

pub fn run_system_scan_now(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::ManualScan);
    session_widgets.press(&button(scans::run_now_label(
        &MessageCatalog::source_language(),
    )));
}

pub fn check_found_malware_is_not_a_failure(session_widgets: &SessionWidgets) {
    take_screenshot("scan_finished_toast");
    session_widgets.await_shown(&label_containing(scans::found_malware(
        &MessageCatalog::source_language(),
    )));
    assert!(
        !session_widgets.is_shown(&label_containing(scans::not_finish_cleanly(
            &MessageCatalog::source_language(),
        ))),
        "a found threat was shown as an unclean scan"
    );
}

pub fn check_scan_detection_alert(session_widgets: &SessionWidgets) {
    let found_signature_heading = findings::malware_found_signature(
        &MessageCatalog::source_language(),
        FixtureSample::EicarInvoice.signature_prefix(),
    );
    assert!(
        !notifications_mentioning(&found_signature_heading).is_empty(),
        "no notification says {found_signature_heading:?}"
    );
    assert!(
        notifications_mentioning(&text_before_placeholder(|signature_name| {
            findings::malware_blocked_signature(&MessageCatalog::source_language(), signature_name)
        }))
        .is_empty(),
        "a scanned file was called blocked"
    );
    assert!(
        !session_widgets.is_shown(&label_containing(scans::last_scan_ended_error(
            &MessageCatalog::source_language(),
        ))),
        "a found threat was shown as a failed scan"
    );
}

pub fn check_schedule_locked_by_system_timer(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::ScheduledScans);
    session_widgets.await_shown(&label_containing(scans::system_scan_timer_settings(
        &MessageCatalog::source_language(),
    )));
    let _locked_toggle_pressed = session_widgets.try_press_within(
        &WidgetTarget::label(scans::enable_scheduled_scans_title(
            &MessageCatalog::source_language(),
        )),
        LOCKED_CONTROL_WAIT,
    );
    let _locked_apply_pressed = session_widgets.try_press_within(
        &button(scans::apply_label(&MessageCatalog::source_language())),
        LOCKED_CONTROL_WAIT,
    );
    assert!(
        !Path::new(&format!("{SAMPLE_HOME}/{SCHEDULE_TIMER}")).exists(),
        "Lazaret wrote a second schedule"
    );
}

pub fn check_signature_sources_page(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::SignatureSources);
    session_widgets.await_shown_within(
        &label_containing(window::signature_sources(&MessageCatalog::source_language())),
        SHORT_WAIT,
    );
}
