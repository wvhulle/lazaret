use std::{fs, path::Path};

use gtk_scene_capture::accessible_widget_lookup::WidgetTarget;

use super::{ABUSE_CH_KEY, JourneyPaths, contains_bytes};
use crate::vm_journeys::{
    harness::{
        desktop_notifications::{
            DesktopNotification, NotificationUrgency, listed_notifications,
            notifications_mentioning,
        },
        fixture_corpus::FixtureSample,
        lazaret_application::{
            ApplicationAction, activate_application_action, lazaret_window_is_visible,
        },
        quarantine_page::show_quarantine_entry,
        session_widgets::{SessionWidgets, button, label_containing, row_titled},
        sway_windows::take_screenshot,
        ui_messages::{MessageCatalog, findings, host, text_before_placeholder},
    },
    remote_nodes::{
        fake_internet::requests_to,
        fake_internet_protocol::{
            BAZAAR_FIXTURE_FAMILY, FakeInternetScenario, FakeRoute, NetworkCondition,
        },
        team_share::colleague_places_on_team_share,
    },
};

const THROWAWAY_DOWNLOAD: &str = "throwaway.exe";
const DOWNLOAD_WHILE_CLOSED: &str = "while-closed.exe";

pub fn check_started_without_window() {
    assert!(
        !lazaret_window_is_visible(),
        "Lazaret started with a window"
    );
}

pub fn place_invoice_download(journey_paths: &JourneyPaths) {
    FixtureSample::EicarInvoice.place_at(journey_paths.blocked_invoice());
}

fn single_alert_mentioning(mentioned_text: &str) -> DesktopNotification {
    let mut matching_alerts = notifications_mentioning(mentioned_text);
    assert_eq!(
        matching_alerts.len(),
        1,
        "expected one notification mentioning {mentioned_text}, got {}",
        matching_alerts.len()
    );
    matching_alerts.remove(0)
}

pub fn check_invoice_alert(journey_paths: &JourneyPaths) {
    let invoice_alert = single_alert_mentioning(&journey_paths.blocked_invoice());
    let blocked_heading = text_before_placeholder(|signature_name| {
        findings::malware_blocked_signature(&MessageCatalog::source_language(), signature_name)
    });
    assert!(
        invoice_alert.shown_text.contains(&blocked_heading),
        "the alert does not say {blocked_heading:?}: {}",
        invoice_alert.shown_text
    );
    assert_eq!(
        invoice_alert.urgency,
        NotificationUrgency::Critical,
        "the alert is not urgent"
    );
    let blocked_signature_heading = findings::malware_blocked_signature(
        &MessageCatalog::source_language(),
        FixtureSample::EicarInvoice.signature_prefix(),
    );
    assert!(
        invoice_alert
            .shown_text
            .contains(&blocked_signature_heading),
        "the alert does not name the signature with {blocked_signature_heading:?}: {}",
        invoice_alert.shown_text
    );
}

fn look_up_button() -> WidgetTarget {
    button(findings::look_up_incident_signature(
        &MessageCatalog::source_language(),
    ))
}

pub fn look_up_signature_while_bazaar_refuses(session_widgets: &SessionWidgets) {
    FakeInternetScenario::default()
        .with_network(NetworkCondition::RefusedConnections)
        .apply();
    session_widgets.press(&look_up_button());
    session_widgets.await_shown(&label_containing(text_before_placeholder(|request_text| {
        host::request_failed_bazaar(&MessageCatalog::source_language(), request_text)
    })));
    FakeInternetScenario::default().apply();
    session_widgets.press(&look_up_button());
}

pub fn check_signature_look_up(session_widgets: &SessionWidgets) {
    let lookup_requests = requests_to(FakeRoute::BazaarGetClamavinfo);
    let [lookup_request] = lookup_requests.as_slice() else {
        panic!("expected one lookup request, got {lookup_requests:?}");
    };
    assert!(
        lookup_request
            .text_field("clamav")
            .is_some_and(|signature_name| signature_name.starts_with("Win.Fixture.Agent-1")),
        "the lookup did not name the signature: {lookup_request:?}"
    );
    assert_eq!(
        lookup_request.header("auth-key"),
        Some(ABUSE_CH_KEY),
        "the lookup lacked the abuse.ch key"
    );
    assert!(
        lookup_request.body_byte_size < 200,
        "the lookup sent more than a name"
    );
    session_widgets.await_shown(&label_containing(BAZAAR_FIXTURE_FAMILY));
    take_screenshot("detection_looked_up");
}

pub fn quarantine_from_timeline(session_widgets: &SessionWidgets) {
    session_widgets.press(&button(findings::quarantine_incident(
        &MessageCatalog::source_language(),
    )));
}

pub fn check_timeline_quarantine(session_widgets: &SessionWidgets, journey_paths: &JourneyPaths) {
    session_widgets.await_shown(&label_containing(findings::moved_quarantine(
        &MessageCatalog::source_language(),
    )));
    show_quarantine_entry(session_widgets, "invoice", FixtureSample::EicarInvoice);
    let quarantine_directory = &journey_paths.quarantine_directory;
    fs::read_dir(quarantine_directory)
        .unwrap_or_else(|listing_failure| {
            panic!("{quarantine_directory} is unreadable: {listing_failure}")
        })
        .map(|payload_entry| payload_entry.unwrap().path())
        .for_each(|payload_path| {
            let payload_bytes = fs::read(&payload_path).unwrap_or_else(|read_failure| {
                panic!("{} is unreadable: {read_failure}", payload_path.display())
            });
            assert!(
                !contains_bytes(&payload_bytes, b"EICAR-STANDARD"),
                "the quarantined payload {} still holds the EICAR text",
                payload_path.display()
            );
        });
}

pub fn open_detections_from_tray(session_widgets: &SessionWidgets) {
    activate_application_action(ApplicationAction::OpenDetections);
    session_widgets.await_shown(&label_containing(
        findings::access_scanning_scheduled_scans(&MessageCatalog::source_language()),
    ));
}

pub fn place_throwaway_download(journey_paths: &JourneyPaths) {
    FixtureSample::EicarInvoice.place_at(journey_paths.download(THROWAWAY_DOWNLOAD));
}

pub fn delete_throwaway_download(session_widgets: &SessionWidgets, journey_paths: &JourneyPaths) {
    let deleted_file = journey_paths.download(THROWAWAY_DOWNLOAD);
    let ask_deletion_button = button(findings::ask_incident_deletion(
        &MessageCatalog::source_language(),
    ));
    session_widgets.press_until_shown(&row_titled(THROWAWAY_DOWNLOAD), &ask_deletion_button);
    session_widgets.press(&ask_deletion_button);
    assert!(
        Path::new(&deleted_file).exists(),
        "the first choice already deleted the file"
    );
    session_widgets.press(&button(findings::delete_incident_file(
        &MessageCatalog::source_language(),
    )));
}

pub fn colleague_places_invoice_on_team_share() {
    colleague_places_on_team_share(FixtureSample::EicarInvoice);
}

pub fn place_download_while_closed(journey_paths: &JourneyPaths) {
    FixtureSample::EicarInvoice.place_at(journey_paths.download(DOWNLOAD_WHILE_CLOSED));
}

pub fn check_missed_detections_summary(journey_paths: &JourneyPaths) {
    let missed_summary =
        findings::count_detection_not_running(&MessageCatalog::source_language(), 1);
    assert!(
        listed_notifications()
            .iter()
            .any(|desktop_notification| desktop_notification.shown_text.contains(&missed_summary)),
        "no notification says {missed_summary:?}"
    );
    assert!(
        notifications_mentioning(&journey_paths.download(DOWNLOAD_WHILE_CLOSED)).is_empty(),
        "alerted individually about a missed file"
    );
}
