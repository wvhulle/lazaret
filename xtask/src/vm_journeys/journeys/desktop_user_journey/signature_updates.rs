use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gtk_scene_capture::accessible_widget_lookup::{NameMatch, WidgetRole, WidgetTarget};

use super::{ABUSE_CH_KEY, SHORT_WAIT, VIRUSTOTAL_KEY, contains_bytes};
use crate::vm_journeys::{
    harness::{
        journey_progress::{SAMPLE_HOME, SAMPLE_PASSWORD, announce_step},
        lazaret_application::{
            ApplicationAction, ApplicationPage, activate_application_action, show_page,
        },
        session_widgets::{SessionWidgets, label_containing, row_titled},
        sway_windows::{
            KeyInput, answer_every_password_prompt, answer_password_prompts_if_asked, send_keys,
            take_screenshot,
        },
        system_commands::poll_until,
        ui_messages::{MessageCatalog, signatures, widgets},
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UpdateAuthorization {
    AsksForPassword,
    MayReuseEarlierAuthorization,
}

fn finished_update_summaries() -> [String; 5] {
    let message_catalog = MessageCatalog::source_language();
    [
        widgets::update_failed(&message_catalog),
        widgets::virus_definitions_updated(&message_catalog),
        widgets::virus_definitions_up_date(&message_catalog),
        widgets::update_service_no_result(&message_catalog),
        widgets::update_cancelled(&message_catalog),
    ]
}

fn shown_update_summaries(session_widgets: &SessionWidgets) -> Vec<String> {
    finished_update_summaries()
        .into_iter()
        .filter(|update_summary| session_widgets.is_shown(&row_titled(update_summary.clone())))
        .collect()
}

fn loaded_update_history(session_widgets: &SessionWidgets) -> Vec<String> {
    show_page(ApplicationPage::DatabaseUpdates);
    let empty_history_row = label_containing(signatures::no_updates_started_lazaret(
        &MessageCatalog::source_language(),
    ));
    poll_until("the update history loading", SHORT_WAIT, || {
        let shown_summaries = shown_update_summaries(session_widgets);
        (!shown_summaries.is_empty() || session_widgets.is_shown(&empty_history_row))
            .then_some(shown_summaries)
    })
}

fn run_update_now(
    session_widgets: &SessionWidgets,
    update_authorization: UpdateAuthorization,
    update_timeout: Duration,
) -> String {
    let earlier_summaries = loaded_update_history(session_widgets);
    activate_application_action(ApplicationAction::UpdateDefinitions);
    match update_authorization {
        UpdateAuthorization::AsksForPassword => answer_every_password_prompt(SAMPLE_PASSWORD),
        UpdateAuthorization::MayReuseEarlierAuthorization => {
            answer_password_prompts_if_asked(SAMPLE_PASSWORD);
        }
    }
    show_page(ApplicationPage::DatabaseUpdates);
    poll_until("a finished update in the history", update_timeout, || {
        shown_update_summaries(session_widgets)
            .into_iter()
            .find(|update_summary| !earlier_summaries.contains(update_summary))
    })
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
        .map(|directory_entry| {
            directory_entry
                .unwrap_or_else(|entry_failure| {
                    panic!(
                        "an entry of {} is unreadable: {entry_failure}",
                        directory_path.display()
                    )
                })
                .path()
        })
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

pub fn update_fails_while_internet_drops_packets(session_widgets: &SessionWidgets) {
    announce_step("Update Now reports a failure while the internet silently drops every packet");
    FakeInternetScenario::default()
        .serving_signatures(SignatureRelease::V2)
        .with_network(NetworkCondition::SilentDrop)
        .apply();
    let update_summary = run_update_now(
        session_widgets,
        UpdateAuthorization::AsksForPassword,
        UNREACHABLE_UPDATE_WAIT,
    );
    take_screenshot("update_unreachable");
    assert_eq!(
        update_summary,
        widgets::update_failed(&MessageCatalog::source_language()),
        "an unreachable mirror ended as {update_summary}"
    );
    assert!(
        !installed_signatures().contains("Win.Fixture.Missed-1"),
        "signatures changed although the mirror was unreachable"
    );
}

pub fn update_fetches_fixed_signatures_and_hides_key(session_widgets: &SessionWidgets) {
    announce_step(
        "Update Now fetches the fixed signatures and keeps the abuse.ch key out of the UI",
    );
    FakeInternetScenario::default()
        .serving_signatures(SignatureRelease::V2)
        .answering(
            FakeRoute::UrlhausDownload,
            RouteOverride::html_page(200, WRONG_URLHAUS_DIGEST).only_for(".sha256"),
        )
        .apply();
    let update_summary = run_update_now(
        session_widgets,
        UpdateAuthorization::MayReuseEarlierAuthorization,
        REACHABLE_UPDATE_WAIT,
    );
    take_screenshot("update_finished");
    assert_eq!(
        update_summary,
        widgets::virus_definitions_updated(&MessageCatalog::source_language()),
        "the update did not apply: {update_summary}"
    );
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
    let shown_transcript = update_transcript(session_widgets, &update_summary);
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

pub fn api_keys_never_written_to_disk() {
    announce_step("neither API key was ever written to Lazaret's data directory");
    let data_directory = PathBuf::from(SAMPLE_HOME).join(".local/share/lazaret");
    for stored_file in files_below(&data_directory) {
        let stored_bytes = fs::read(&stored_file).unwrap_or_else(|read_failure| {
            panic!("{} is unreadable: {read_failure}", stored_file.display())
        });
        for api_key in [ABUSE_CH_KEY, VIRUSTOTAL_KEY] {
            assert!(
                !contains_bytes(&stored_bytes, api_key.as_bytes()),
                "an API key is in {}",
                stored_file.display()
            );
        }
    }
}
