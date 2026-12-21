use std::{collections::HashMap, time::Duration};

use zbus::{OwnedVariant, Variant};

use crate::vm_journeys::harness::{
    sway_windows::sway_windows,
    system_commands::{command_succeeds, settle, succeed, wait_until},
};

const APPLICATION_BUS_NAME: &str = "page.codeberg.wvhulle.Lazaret";
const APPLICATION_OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret";
const WINDOW_OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret/window/1";
const GTK_ACTIONS_INTERFACE: &str = "org.gtk.Actions";
const TRAY_ITEM_PATH: &str = "/StatusNotifierItem";
const TRAY_ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayStatus {
    Active,
    NeedsAttention,
}

impl TrayStatus {
    const fn bus_value(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::NeedsAttention => "NeedsAttention",
        }
    }
}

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
    sway_windows().iter().any(|sway_window| {
        sway_window.application_identifier == APPLICATION_BUS_NAME && sway_window.is_visible
    })
}

pub fn wait_for_lazaret_window() {
    wait_until(
        "a visible Lazaret window",
        Duration::from_secs(30),
        lazaret_window_is_visible,
    );
}

fn session_connection() -> zbus::Connection {
    zbus::block_on(zbus::Connection::session()).unwrap_or_else(|connection_failure| {
        panic!("the session bus could not be reached: {connection_failure}")
    })
}

fn application_owns_bus_name() -> bool {
    zbus::block_on(session_connection().call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(APPLICATION_BUS_NAME,),
    ))
    .and_then(|ownership_reply| ownership_reply.body().deserialize::<bool>())
    .unwrap_or_else(|ownership_failure| {
        panic!("asking who owns {APPLICATION_BUS_NAME} failed: {ownership_failure}")
    })
}

fn wait_for_application_bus_name() {
    wait_until(
        "Lazaret owning its session bus name",
        Duration::from_secs(60),
        application_owns_bus_name,
    );
}

fn activate_gtk_action(object_path: &str, action_name: &str, action_parameters: Vec<Variant<'_>>) {
    wait_for_application_bus_name();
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
    wait_for_lazaret_window();
    activate_gtk_action(
        WINDOW_OBJECT_PATH,
        "show-page",
        vec![Variant::from(application_page.page_name())],
    );
}

fn tray_bus_name() -> Option<String> {
    let listed_names: Vec<String> = zbus::block_on(session_connection().call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "ListNames",
        &(),
    ))
    .and_then(|listing_reply| listing_reply.body().deserialize())
    .unwrap_or_else(|listing_failure| {
        panic!("the session bus names could not be listed: {listing_failure}")
    });
    listed_names
        .into_iter()
        .find(|listed_name| listed_name.contains("StatusNotifierItem"))
}

fn tray_status_value() -> Option<String> {
    let tray_name = tray_bus_name()?;
    let status_reply = zbus::block_on(session_connection().call_method(
        Some(tray_name.as_str()),
        TRAY_ITEM_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(TRAY_ITEM_INTERFACE, "Status"),
    ))
    .ok()?;
    let status_value: OwnedVariant = status_reply.body().deserialize().ok()?;
    String::try_from(status_value).ok()
}

pub fn wait_for_tray_status(expected_status: TrayStatus) {
    wait_until(
        &format!("the tray status {}", expected_status.bus_value()),
        Duration::from_secs(30),
        || tray_status_value().as_deref() == Some(expected_status.bus_value()),
    );
}

pub fn wait_for_lazaret_service() {
    wait_until("the Lazaret user service", Duration::from_secs(60), || {
        command_succeeds("systemctl", &["--user", "is-active", "lazaret.service"])
    });
    wait_for_application_bus_name();
    wait_until("the Lazaret tray item", Duration::from_secs(60), || {
        tray_bus_name().is_some()
    });
    settle(Duration::from_secs(2));
}

pub fn scan_with_lazaret(scanned_paths: &[&str]) {
    succeed("lazaret", scanned_paths);
    wait_for_lazaret_window();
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
