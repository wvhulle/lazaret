use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::{
    application_window::application_pages::{ALL_APPLICATION_PAGES, ApplicationPage},
    headless_modes::headless_scheduled_scan::ScheduledScanOptions,
    translated_messages,
    translated_messages::MessageCatalog,
};

const PREFERENCES_PAGE_NAME: &str = "preferences";
const ONLINE_SERVICES_PAGE_NAME: &str = "online-services";
const PAGE_NAME_ALIASES: [(&str, StartupPage); 6] = [
    ("protection", StartupPage::FirstAreaNeedingAttention),
    ("logs", StartupPage::FirstAreaNeedingAttention),
    (
        "signatures",
        StartupPage::ApplicationPage(ApplicationPage::SignatureSources),
    ),
    (
        "database",
        StartupPage::ApplicationPage(ApplicationPage::DatabaseUpdates),
    ),
    (
        "scan",
        StartupPage::ApplicationPage(ApplicationPage::ManualScan),
    ),
    (
        "analysis",
        StartupPage::ApplicationPage(ApplicationPage::TrustedDetections),
    ),
];
const DEFAULT_STARTUP_PAGE: StartupPage = StartupPage::FirstAreaNeedingAttention;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupPage {
    ApplicationPage(ApplicationPage),
    FirstAreaNeedingAttention,
    PreferencesDialog,
    OnlineServicesPreferences,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartupPageRequest {
    RecognizedPage(StartupPage),
    UnrecognizedPage { requested_page_name: String },
}

#[derive(Debug, Eq, PartialEq)]
pub struct StartupRequest {
    pub startup_page: StartupPageRequest,
    pub scan_targets: Vec<PathBuf>,
    pub start_in_background: bool,
}

impl StartupPageRequest {
    fn from_page_name(requested_page_name: &str) -> Self {
        if requested_page_name == PREFERENCES_PAGE_NAME {
            return Self::RecognizedPage(StartupPage::PreferencesDialog);
        }
        if requested_page_name == ONLINE_SERVICES_PAGE_NAME {
            return Self::RecognizedPage(StartupPage::OnlineServicesPreferences);
        }
        ApplicationPage::from_page_name(requested_page_name)
            .map(StartupPage::ApplicationPage)
            .or_else(|| {
                PAGE_NAME_ALIASES
                    .into_iter()
                    .find(|(alias_name, _aliased_page)| *alias_name == requested_page_name)
                    .map(|(_alias_name, aliased_page)| aliased_page)
            })
            .map_or_else(
                || Self::UnrecognizedPage {
                    requested_page_name: requested_page_name.to_owned(),
                },
                Self::RecognizedPage,
            )
    }

    pub const fn shown_startup_page(&self) -> StartupPage {
        match self {
            Self::RecognizedPage(startup_page) => *startup_page,
            Self::UnrecognizedPage { .. } => DEFAULT_STARTUP_PAGE,
        }
    }
}

pub fn known_startup_page_names() -> Vec<&'static str> {
    ALL_APPLICATION_PAGES
        .iter()
        .map(|application_page| application_page.page_name())
        .chain([PREFERENCES_PAGE_NAME])
        .collect()
}

const KEYBOARD_SHORTCUTS_NOTE: &str =
    "Keyboard shortcuts are listed in the window under Keyboard Shortcuts (Ctrl+?).";

#[derive(Parser)]
#[command(
    name = "lazaret",
    args_conflicts_with_subcommands = true,
    version,
    about = "Desktop front-end for the ClamAV installed on your system",
    after_help = KEYBOARD_SHORTCUTS_NOTE
)]
struct StartupArguments {
    #[arg(
        long,
        value_name = "PAGE",
        help = "Open this page instead of the first area that needs attention"
    )]
    page: Option<String>,
    #[arg(long, help = "Start without a window, to raise alerts for detections")]
    background: bool,
    #[arg(value_name = "PATH", help = "Files or folders to scan right away")]
    scan_targets: Vec<PathBuf>,
    #[command(subcommand)]
    headless_command: Option<HeadlessCommand>,
}

#[derive(Subcommand)]
enum HeadlessCommand {
    #[command(about = "Scan without a window, as the scan schedule's timer does")]
    ScheduledScan {
        #[arg(long, help = "Skip the scan while the computer runs on battery")]
        skip_on_battery: bool,
        #[arg(long, help = "Move detected files to quarantine")]
        auto_quarantine: bool,
        #[arg(
            value_name = "PATH",
            help = "Files or folders to scan; your home folder when none are given"
        )]
        scan_targets: Vec<PathBuf>,
    },
}

pub enum LaunchRequest {
    ScheduledScan(ScheduledScanOptions),
    WindowSession(StartupRequest),
}

fn page_name_listing(message_catalog: &MessageCatalog) -> String {
    let page_lines: Vec<_> = ALL_APPLICATION_PAGES
        .into_iter()
        .map(|application_page| {
            format!(
                "  {:<20}{}",
                application_page.page_name(),
                application_page.page_title(message_catalog)
            )
        })
        .chain([
            format!(
                "  {PREFERENCES_PAGE_NAME:<20}{}",
                translated_messages::window::preferences_label(message_catalog)
            ),
            format!(
                "  {ONLINE_SERVICES_PAGE_NAME:<20}{}",
                translated_messages::preferences::online_services_title(message_catalog)
            ),
        ])
        .collect();
    format!("Pages for --page:\n{}", page_lines.join("\n"))
}

pub fn parse_launch_arguments(
    message_catalog: &MessageCatalog,
    command_line_arguments: impl IntoIterator<Item = String>,
) -> Result<LaunchRequest, clap::Error> {
    let argument_matches = StartupArguments::command()
        .after_long_help(format!(
            "{}\n\n{KEYBOARD_SHORTCUTS_NOTE}",
            page_name_listing(message_catalog)
        ))
        .try_get_matches_from(command_line_arguments)?;
    let startup_arguments = StartupArguments::from_arg_matches(&argument_matches)?;
    if let Some(HeadlessCommand::ScheduledScan {
        skip_on_battery,
        auto_quarantine,
        scan_targets,
    }) = startup_arguments.headless_command
    {
        return Ok(LaunchRequest::ScheduledScan(ScheduledScanOptions {
            skip_on_battery,
            auto_quarantine,
            scan_targets,
        }));
    }
    Ok(LaunchRequest::WindowSession(StartupRequest {
        startup_page: startup_arguments.page.as_deref().map_or(
            StartupPageRequest::RecognizedPage(DEFAULT_STARTUP_PAGE),
            StartupPageRequest::from_page_name,
        ),
        scan_targets: startup_arguments
            .scan_targets
            .into_iter()
            .map(|scan_target| std::path::absolute(&scan_target).unwrap_or(scan_target))
            .collect(),
        start_in_background: startup_arguments.background,
    }))
}

#[cfg(test)]
mod startup_arguments_tests {
    use super::*;

    fn launch_request(command_line_arguments: &[&str]) -> LaunchRequest {
        parse_launch_arguments(
            &crate::translated_messages::english_catalog(),
            command_line_arguments
                .iter()
                .map(|command_line_argument| (*command_line_argument).to_owned()),
        )
        .unwrap()
    }

    fn parsed_arguments(command_line_arguments: &[&str]) -> StartupRequest {
        match launch_request(command_line_arguments) {
            LaunchRequest::WindowSession(startup_request) => startup_request,
            LaunchRequest::ScheduledScan(scan_options) => {
                panic!("expected a window session, got {scan_options:?}")
            }
        }
    }

    #[test]
    fn the_scheduled_flag_selects_headless_mode_with_its_options() {
        match launch_request(&[
            "lazaret",
            "scheduled-scan",
            "--skip-on-battery",
            "--auto-quarantine",
            "--",
            "/one",
            "/two",
        ]) {
            LaunchRequest::ScheduledScan(scan_options) => assert_eq!(
                scan_options,
                ScheduledScanOptions {
                    skip_on_battery: true,
                    auto_quarantine: true,
                    scan_targets: vec![PathBuf::from("/one"), PathBuf::from("/two")],
                }
            ),
            LaunchRequest::WindowSession(startup_request) => {
                panic!("expected a scheduled scan, got {startup_request:?}")
            }
        }
    }

    #[test]
    fn scheduled_options_need_the_scheduled_scan_command() {
        assert!(
            parse_launch_arguments(
                &crate::translated_messages::english_catalog(),
                ["lazaret", "--skip-on-battery"].map(ToOwned::to_owned),
            )
            .is_err()
        );
    }

    #[test]
    fn no_arguments_open_the_first_area_needing_attention_without_targets() {
        assert_eq!(
            parsed_arguments(&["lazaret"]),
            StartupRequest {
                startup_page: StartupPageRequest::RecognizedPage(DEFAULT_STARTUP_PAGE),
                scan_targets: Vec::new(),
                start_in_background: false,
            }
        );
    }

    #[test]
    fn page_selection_and_scan_targets_are_separated() {
        assert_eq!(
            parsed_arguments(&["lazaret", "--page=quarantine", "/scan/one", "/scan/two"]),
            StartupRequest {
                startup_page: StartupPageRequest::RecognizedPage(StartupPage::ApplicationPage(
                    ApplicationPage::Quarantine
                )),
                scan_targets: vec![PathBuf::from("/scan/one"), PathBuf::from("/scan/two")],
                start_in_background: false,
            }
        );
    }

    #[test]
    fn the_background_flag_is_not_mistaken_for_a_scan_target() {
        let startup_request = parsed_arguments(&["lazaret", "--background"]);
        assert!(startup_request.start_in_background);
        assert!(startup_request.scan_targets.is_empty());
    }

    #[test]
    fn the_preferences_page_opens_the_preferences_dialog() {
        assert_eq!(
            parsed_arguments(&["lazaret", "--page=preferences"]).startup_page,
            StartupPageRequest::RecognizedPage(StartupPage::PreferencesDialog)
        );
        assert_eq!(
            parsed_arguments(&["lazaret", "--page=online-services"]).startup_page,
            StartupPageRequest::RecognizedPage(StartupPage::OnlineServicesPreferences)
        );
    }

    #[test]
    fn the_database_page_opens_the_database_updates_page() {
        ["--page=database", "--page=database-updates"]
            .into_iter()
            .for_each(|page_argument| {
                assert_eq!(
                    parsed_arguments(&["lazaret", page_argument]).startup_page,
                    StartupPageRequest::RecognizedPage(StartupPage::ApplicationPage(
                        ApplicationPage::DatabaseUpdates
                    ))
                );
            });
    }

    #[test]
    fn each_area_page_opens_by_its_name() {
        [
            ("--page=scan-engine", ApplicationPage::ScanEngine),
            ("--page=on-access", ApplicationPage::OnAccessScanning),
            ("--page=scheduled-scans", ApplicationPage::ScheduledScans),
            ("--page=manual-scan", ApplicationPage::ManualScan),
            (
                "--page=signature-sources",
                ApplicationPage::SignatureSources,
            ),
            (
                "--page=trusted-detections",
                ApplicationPage::TrustedDetections,
            ),
            ("--page=sent-samples", ApplicationPage::SentSamples),
        ]
        .into_iter()
        .for_each(|(page_argument, expected_page)| {
            assert_eq!(
                parsed_arguments(&["lazaret", page_argument]).startup_page,
                StartupPageRequest::RecognizedPage(StartupPage::ApplicationPage(expected_page))
            );
        });
    }

    #[test]
    fn an_unknown_page_is_reported_and_opens_the_first_area_needing_attention() {
        let startup_page = parsed_arguments(&["lazaret", "--page=quarantaine"]).startup_page;
        assert_eq!(
            startup_page,
            StartupPageRequest::UnrecognizedPage {
                requested_page_name: "quarantaine".to_owned()
            }
        );
        assert_eq!(startup_page.shown_startup_page(), DEFAULT_STARTUP_PAGE);
    }

    #[test]
    fn old_page_names_still_open_their_new_pages() {
        [
            ("protection", StartupPage::FirstAreaNeedingAttention),
            ("logs", StartupPage::FirstAreaNeedingAttention),
            (
                "signatures",
                StartupPage::ApplicationPage(ApplicationPage::SignatureSources),
            ),
            (
                "database",
                StartupPage::ApplicationPage(ApplicationPage::DatabaseUpdates),
            ),
            (
                "scan",
                StartupPage::ApplicationPage(ApplicationPage::ManualScan),
            ),
            (
                "analysis",
                StartupPage::ApplicationPage(ApplicationPage::TrustedDetections),
            ),
        ]
        .into_iter()
        .for_each(|(old_name, expected_page)| {
            assert_eq!(
                parsed_arguments(&["lazaret", &format!("--page={old_name}")]).startup_page,
                StartupPageRequest::RecognizedPage(expected_page),
                "{old_name}"
            );
        });
    }

    #[test]
    fn hardening_is_no_longer_a_page() {
        assert_eq!(
            parsed_arguments(&["lazaret", "--page=hardening"])
                .startup_page
                .shown_startup_page(),
            StartupPage::FirstAreaNeedingAttention
        );
    }

    #[test]
    fn every_known_page_name_is_recognized() {
        known_startup_page_names()
            .into_iter()
            .for_each(|known_page_name| {
                assert!(matches!(
                    StartupPageRequest::from_page_name(known_page_name),
                    StartupPageRequest::RecognizedPage(_)
                ));
            });
    }
}
