use std::collections::HashMap;

use zbus::Variant;

use crate::vm_journeys::harness::{
    sway_windows::visible_window_application_identifiers, system_commands::succeed,
};

const APPLICATION_BUS_NAME: &str = "page.codeberg.wvhulle.Lazaret";
const APPLICATION_OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret";
const WINDOW_OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret/window/1";
const GTK_ACTIONS_INTERFACE: &str = "org.gtk.Actions";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationPage {
    DatabaseUpdates,
    Detections,
    ManualScan,
    Quarantine,
    TrustedDetections,
    SentSamples,
    ScheduledScans,
    ScanEngine,
    SignatureSources,
}

impl ApplicationPage {
    const fn page_name(self) -> &'static str {
        match self {
            Self::DatabaseUpdates => "database-updates",
            Self::Detections => "detections",
            Self::ManualScan => "manual-scan",
            Self::Quarantine => "quarantine",
            Self::TrustedDetections => "trusted-detections",
            Self::SentSamples => "sent-samples",
            Self::ScheduledScans => "scheduled-scans",
            Self::ScanEngine => "scan-engine",
            Self::SignatureSources => "signature-sources",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationAction {
    ShowWindow,
    OpenDetections,
    UpdateDefinitions,
}

impl ApplicationAction {
    const fn action_name(self) -> &'static str {
        match self {
            Self::ShowWindow => "show-window",
            Self::OpenDetections => "open-detections",
            Self::UpdateDefinitions => "update-definitions",
        }
    }
}

pub fn lazaret_window_is_visible() -> bool {
    visible_window_application_identifiers()
        .iter()
        .any(|application_identifier| application_identifier == APPLICATION_BUS_NAME)
}

fn session_connection() -> zbus::Connection {
    zbus::block_on(zbus::Connection::session()).unwrap_or_else(|connection_failure| {
        panic!("the session bus could not be reached: {connection_failure}")
    })
}

fn activate_gtk_action(object_path: &str, action_name: &str, action_parameters: Vec<Variant<'_>>) {
    zbus::block_on(session_connection().call_method(
        Some(APPLICATION_BUS_NAME),
        object_path,
        Some(GTK_ACTIONS_INTERFACE),
        "Activate",
        &(
            action_name,
            action_parameters,
            HashMap::<&str, Variant<'_>>::new(),
        ),
    ))
    .unwrap_or_else(|call_failure| {
        panic!("activating the action {action_name} on {object_path} failed: {call_failure}")
    });
}

pub fn activate_application_action(application_action: ApplicationAction) {
    activate_gtk_action(
        APPLICATION_OBJECT_PATH,
        application_action.action_name(),
        Vec::new(),
    );
}

pub fn show_page(application_page: ApplicationPage) {
    activate_application_action(ApplicationAction::ShowWindow);
    activate_gtk_action(
        WINDOW_OBJECT_PATH,
        "show-page",
        vec![Variant::from(application_page.page_name())],
    );
}

pub fn scan_with_lazaret(scanned_paths: &[&str]) {
    succeed("lazaret", scanned_paths);
}

fn lazaret_service_property(property_name: &str) -> String {
    succeed(
        "systemctl",
        &[
            "--user",
            "show",
            "--property",
            property_name,
            "--value",
            "lazaret.service",
        ],
    )
    .trim()
    .to_owned()
}

pub fn assert_lazaret_never_crashed() {
    let automatic_restarts = lazaret_service_property("NRestarts");
    assert_eq!(
        automatic_restarts, "0",
        "Lazaret crashed and systemd restarted it {automatic_restarts} time(s); see \
         systemd-coredump in the journal"
    );
}
