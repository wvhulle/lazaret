use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gtk_scene_capture::accessible_widget_lookup::{NameMatch, WidgetRole, WidgetTarget};

use super::{ABUSE_CH_KEY, VIRUSTOTAL_KEY, contains_bytes};
use crate::vm_journeys::{
    harness::{
        journey_progress::SAMPLE_HOME,
        lazaret_application::{
            ApplicationAction, ApplicationPage, activate_application_action, show_page,
        },
        session_widgets::{SessionWidgets, label_containing, row_titled},
        sway_windows::{KeyInput, send_keys, take_screenshot},
        ui_messages::{MessageCatalog, widgets},
    },
    remote_nodes::{
        fake_internet::requests_to,
        fake_internet_protocol::{
            FakeInternetScenario, FakeRoute, NetworkCondition, RouteOverride, SignatureRelease,
        },
    },
};

const SIGNATURE_DATABASE_FILE: &str = "/var/lib/clamav/lazaret-fixture.hdb";
const WRONG_URLHAUS_DIGEST: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
const UNREACHABLE_UPDATE_WAIT: Duration = Duration::from_secs(420);
const REACHABLE_UPDATE_WAIT: Duration = Duration::from_secs(240);

fn await_update_summary(session_widgets: &SessionWidgets, update_summary: &str, timeout: Duration) {
    show_page(ApplicationPage::DatabaseUpdates);
    session_widgets.await_shown_within(&row_titled(update_summary), timeout);
}

fn update_transcript(session_widgets: &SessionWidgets, update_summary: &str) -> String {
    session_widgets.press(&row_titled(update_summary));
    let transcript_text = session_widgets.shown_text(
        &WidgetTarget::new(WidgetRole::Text, "")
            .matching_names(NameMatch::ContainedName)
            .inside(WidgetTarget::dialog(update_summary)),
    );
    send_keys(&[KeyInput::Escape]);
    transcript_text
}

fn files_below(directory_path: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory_path)
        .unwrap_or_else(|listing_failure| {
            panic!(
                "{} is unreadable: {listing_failure}",
                directory_path.display()
            )
        })
        .map(|directory_entry| directory_entry.unwrap().path())
        .flat_map(|entry_path| {
            if entry_path.is_dir() {
                files_below(&entry_path)
            } else {
                vec![entry_path]
            }
        })
        .collect()
}

fn installed_signatures() -> String {
    fs::read_to_string(SIGNATURE_DATABASE_FILE).unwrap_or_else(|read_failure| {
        panic!("{SIGNATURE_DATABASE_FILE} is unreadable: {read_failure}")
    })
}

pub fn start_update_over_dropping_network() {
    FakeInternetScenario::default()
        .serving_signatures(SignatureRelease::V2)
        .with_network(NetworkCondition::SilentDrop)
        .apply();
    activate_application_action(ApplicationAction::UpdateDefinitions);
}

pub fn check_update_failed(session_widgets: &SessionWidgets) {
    let failed_summary = widgets::update_failed(&MessageCatalog::source_language());
    await_update_summary(session_widgets, &failed_summary, UNREACHABLE_UPDATE_WAIT);
    take_screenshot("update_unreachable");
    assert!(
        !installed_signatures().contains("Win.Fixture.Missed-1"),
        "signatures changed although the mirror was unreachable"
    );
}

pub fn start_update_with_wrong_urlhaus_digest() {
    FakeInternetScenario::default()
        .serving_signatures(SignatureRelease::V2)
        .answering(
            FakeRoute::UrlhausDownload,
            RouteOverride::html_page(200, WRONG_URLHAUS_DIGEST).only_for(".sha256"),
        )
        .apply();
    activate_application_action(ApplicationAction::UpdateDefinitions);
}

pub fn check_update_installed_signatures(session_widgets: &SessionWidgets) {
    let updated_summary = widgets::virus_definitions_updated(&MessageCatalog::source_language());
    await_update_summary(session_widgets, &updated_summary, REACHABLE_UPDATE_WAIT);
    take_screenshot("update_finished");
    assert!(
        installed_signatures().contains("Win.Fixture.Missed-1"),
        "freshclam did not install the second release"
    );
    assert!(
        requests_to(FakeRoute::UrlhausDownload)
            .iter()
            .any(|urlhaus_request| urlhaus_request.path.contains(ABUSE_CH_KEY)),
        "fangfrisch never asked URLhaus"
    );
    let shown_transcript = update_transcript(session_widgets, &updated_summary);
    assert!(
        shown_transcript.contains("lazaret-fixture.hdb updated"),
        "freshclam's update was not shown:\n{shown_transcript}"
    );
    assert!(
        shown_transcript.contains("digest mismatch"),
        "fangfrisch's warning was not shown:\n{shown_transcript}"
    );
    assert!(
        !shown_transcript.contains(ABUSE_CH_KEY) && !shown_transcript.contains(VIRUSTOTAL_KEY),
        "the update log shows an API key"
    );
    assert!(
        shown_transcript.contains("address hidden"),
        "the address was not hidden:\n{shown_transcript}"
    );
    assert!(
        !session_widgets.is_shown(&label_containing(ABUSE_CH_KEY)),
        "the abuse.ch key is on the screen"
    );
}

pub fn check_api_keys_never_stored() {
    let data_directory = PathBuf::from(SAMPLE_HOME).join(".local/share/lazaret");
    files_below(&data_directory)
        .into_iter()
        .for_each(|stored_file| {
            let stored_bytes = fs::read(&stored_file).unwrap_or_else(|read_failure| {
                panic!("{} is unreadable: {read_failure}", stored_file.display())
            });
            [ABUSE_CH_KEY, VIRUSTOTAL_KEY]
                .into_iter()
                .for_each(|api_key| {
                    assert!(
                        !contains_bytes(&stored_bytes, api_key.as_bytes()),
                        "an API key is in {}",
                        stored_file.display()
                    );
                });
        });
}
