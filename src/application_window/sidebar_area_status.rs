use std::collections::BTreeSet;

use jiff::Timestamp;

use crate::{
    application_window::application_pages::{ALL_APPLICATION_PAGES, ApplicationPage},
    findings::{
        detections_page::alert_delivery_presentation::{
            AlertReadiness, alerts_condition, process_attach_condition,
        },
        quarantine_page::quarantine_page_state::QuarantineEntryCount,
        sent_samples_page::sent_samples_state::SubmissionTally,
        trusted_detections_page::{
            trusted_detections_presentation::trust_list_condition,
            trusted_detections_section::trust_list_contents::{
                LazaretListReading, TrustListReading,
            },
        },
    },
    host_services::{
        clamav_programs::signature_provider_catalogue::{
            provider_of_signature_file, signature_file_source_name,
        },
        desktop::locale_formatting::MomentFormatters,
        detection_journal::detection_journal_follower::JournalAccess,
        protection_evidence::{
            clamav_engine_evidence::DatabaseEvidence,
            host_protection_evidence::{
                AccountSettingFinding, DaemonEvidence, EngineInstallation, LoadedSignatures,
                OnAccessConfig, OnAccessEvidence, OnAccessScanner, ProtectionEvidence,
                ScanServiceEvidence, ScheduledScanEvidence, SignatureEvidence,
                ThirdPartySignatureListing, TimerState, WatchScope, WatchedLocation,
                daemon_is_answering,
            },
            on_access_setup_review::{
                OnAccessBlocking, OnAccessSetupFinding, on_access_blocking,
                on_access_setup_findings,
            },
            process_attach_scope::ProcessAttachScope,
            service_run_journal::UpdaterRunHistory,
        },
        systemd_bus::host_systemd_units::UnitTimestamp,
    },
    scans::{
        on_access_page::on_access_presentation::on_access_condition,
        removable_drives_page::{
            removable_drives_presentation::auto_scan_state_text,
            removable_drives_state::{DeviceScanStatus, RemovableDrivesStatus},
        },
        scan_engine_page::scan_engine_presentation::{daemon_condition, engine_condition},
        scheduled_scans_page::scheduled_scans_presentation::scheduled_scan_condition,
    },
    shared_widgets::{
        scan_runs::scan_results_section::scan_results_state::ScanResultsStatus,
        step_timeline::{
            program_trust_steps::{TrustedProgramGroup, program_trust_condition},
            runtime_reduction_steps::{ReducedSettingGroup, runtime_reduction_condition},
            step_evidence_builders::CheckedCondition,
        },
    },
    signatures::database_updates_page::database_updates_presentation::{
        database_update_condition, third_party_source_condition, updater_failed,
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AreaStatus {
    AreaHealthy,
    AreaNeedsReview,
    AreaFailing,
    AreaUnknown,
    AreaWaiting,
}

impl AreaStatus {
    const fn severity_rank(self) -> u8 {
        match self {
            Self::AreaHealthy => 0,
            Self::AreaWaiting => 1,
            Self::AreaUnknown => 2,
            Self::AreaNeedsReview => 3,
            Self::AreaFailing => 4,
        }
    }

    const fn needs_attention(self) -> bool {
        match self {
            Self::AreaHealthy | Self::AreaWaiting => false,
            Self::AreaNeedsReview | Self::AreaFailing | Self::AreaUnknown => true,
        }
    }
}

impl From<CheckedCondition> for AreaStatus {
    fn from(checked_condition: CheckedCondition) -> Self {
        match checked_condition {
            CheckedCondition::ConditionMet => Self::AreaHealthy,
            CheckedCondition::SetupSuggested | CheckedCondition::ReviewSuggested => {
                Self::AreaNeedsReview
            }
            CheckedCondition::EvidenceUnknown => Self::AreaUnknown,
            CheckedCondition::ConditionFailed => Self::AreaFailing,
            CheckedCondition::PrerequisiteMissing => Self::AreaWaiting,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AreaSummary {
    pub area_status: AreaStatus,
    pub live_state_text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SidebarAreaSummary {
    pub application_page: ApplicationPage,
    pub area_summary: AreaSummary,
}

const fn summary_of(area_status: AreaStatus, live_state_text: String) -> AreaSummary {
    AreaSummary {
        area_status,
        live_state_text,
    }
}

fn condition_summary(checked_condition: CheckedCondition, live_state_text: String) -> AreaSummary {
    summary_of(AreaStatus::from(checked_condition), live_state_text)
}

fn worst_summary(
    primary_summary: AreaSummary,
    other_summaries: impl IntoIterator<Item = Option<AreaSummary>>,
) -> AreaSummary {
    other_summaries.into_iter().flatten().fold(
        primary_summary,
        |kept_summary, candidate_summary| {
            if candidate_summary.area_status.severity_rank()
                > kept_summary.area_status.severity_rank()
            {
                candidate_summary
            } else {
                kept_summary
            }
        },
    )
}

fn relative_text(
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
    moment: Timestamp,
) -> String {
    moment_formatters.relative_moment_text(moment, reference_moment)
}

fn third_party_provider_count(
    message_catalog: &MessageCatalog,
    third_party_listing: &ThirdPartySignatureListing,
) -> usize {
    third_party_listing
        .listed_files()
        .iter()
        .map(|signature_file| {
            signature_file_source_name(
                message_catalog,
                provider_of_signature_file(&signature_file.file_name),
            )
        })
        .collect::<BTreeSet<_>>()
        .len()
}

fn signature_sources_summary(
    message_catalog: &MessageCatalog,
    signature_evidence: &SignatureEvidence,
    reference_moment: Timestamp,
) -> AreaSummary {
    let source_condition =
        third_party_source_condition(&signature_evidence.third_party_listing, reference_moment);
    let provider_count =
        third_party_provider_count(message_catalog, &signature_evidence.third_party_listing);
    let live_state_text = match &signature_evidence.third_party_listing {
        ThirdPartySignatureListing::FolderUnreadable(_) => {
            translated_messages::window::other_sources_unknown(message_catalog)
        }
        ThirdPartySignatureListing::FilesListed(_)
            if source_condition != CheckedCondition::ConditionMet =>
        {
            translated_messages::window::source_out_date(message_catalog)
        }
        ThirdPartySignatureListing::FilesListed(_) if provider_count == 0 => {
            translated_messages::window::official_signatures(message_catalog)
        }
        ThirdPartySignatureListing::FilesListed(_) => {
            translated_messages::window::official_count_other_source(
                message_catalog,
                provider_count,
            )
        }
    };
    condition_summary(source_condition, live_state_text)
}

fn latest_completed_update(signature_evidence: &SignatureEvidence) -> Option<Timestamp> {
    signature_evidence
        .updater_evidence
        .iter()
        .filter_map(
            |updater_evidence| match updater_evidence.last_completed_run {
                UpdaterRunHistory::CompletedUpdate { finished_at } => Some(finished_at),
                UpdaterRunHistory::NoCompletedUpdate | UpdaterRunHistory::JournalUnreadable(_) => {
                    None
                }
            },
        )
        .max()
}

fn database_updates_text(
    message_catalog: &MessageCatalog,
    signature_evidence: &SignatureEvidence,
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
) -> String {
    match signature_evidence.database_evidence {
        DatabaseEvidence::DatabaseMissing => {
            translated_messages::window::database_missing(message_catalog)
        }
        DatabaseEvidence::AgeUndetermined | DatabaseEvidence::InspectionInterrupted => {
            translated_messages::window::age_definitions_unknown(message_catalog)
        }
        DatabaseEvidence::BuiltAt { .. }
            if signature_evidence
                .updater_evidence
                .iter()
                .any(updater_failed) =>
        {
            translated_messages::window::last_update_failed(message_catalog)
        }
        DatabaseEvidence::BuiltAt { built_at } if built_at > reference_moment => {
            translated_messages::window::definitions_dated_future(message_catalog)
        }
        DatabaseEvidence::BuiltAt { built_at } => {
            match latest_completed_update(signature_evidence) {
                Some(finished_at) => translated_messages::window::updated_label(
                    message_catalog,
                    relative_text(moment_formatters, reference_moment, finished_at),
                ),
                None => translated_messages::window::definitions_label(
                    message_catalog,
                    relative_text(moment_formatters, reference_moment, built_at),
                ),
            }
        }
    }
}

fn updater_trust_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
) -> Option<AreaSummary> {
    let trust_condition = program_trust_condition(
        &protection_evidence.program_trust,
        TrustedProgramGroup::UpdaterPrograms,
    );
    match trust_condition {
        CheckedCondition::ConditionMet => None,
        CheckedCondition::ConditionFailed => Some(translated_messages::window::freshclam_refused(
            message_catalog,
        )),
        CheckedCondition::EvidenceUnknown => {
            Some(translated_messages::window::unknown_whether_freshclam_trusted(message_catalog))
        }
        CheckedCondition::SetupSuggested
        | CheckedCondition::ReviewSuggested
        | CheckedCondition::PrerequisiteMissing => Some(
            translated_messages::window::freshclam_copy_account_ignored(message_catalog),
        ),
    }
    .map(|live_state_text| condition_summary(trust_condition, live_state_text))
}

fn database_updates_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
) -> AreaSummary {
    let signature_evidence = &protection_evidence.signature_evidence;
    worst_summary(
        condition_summary(
            database_update_condition(signature_evidence, reference_moment),
            database_updates_text(
                message_catalog,
                signature_evidence,
                moment_formatters,
                reference_moment,
            ),
        ),
        [updater_trust_summary(message_catalog, protection_evidence)],
    )
}

fn daemon_text(message_catalog: &MessageCatalog, daemon_evidence: &DaemonEvidence) -> String {
    match daemon_evidence {
        DaemonEvidence::ClamdAnswering {
            loaded_signatures: LoadedSignatures::BehindDisk { .. },
        } => translated_messages::window::clamd_uses_older_signatures(message_catalog),
        DaemonEvidence::ClamdAnswering {
            loaded_signatures:
                LoadedSignatures::MatchesDisk | LoadedSignatures::ComparisonUnavailable,
        } => translated_messages::window::clamd_answering(message_catalog),
        DaemonEvidence::UnitActiveNotAnswering { .. } => {
            translated_messages::window::unit_active_not_answering(message_catalog)
        }
        DaemonEvidence::UnitStateUnknown => {
            translated_messages::window::unit_state_unknown_daemon(message_catalog)
        }
        DaemonEvidence::UnitStopped { .. } => {
            translated_messages::window::unit_stopped_daemon(message_catalog)
        }
        DaemonEvidence::NeverSetUp => {
            translated_messages::window::never_set_up_daemon(message_catalog)
        }
    }
}

fn engine_installation_summary(
    message_catalog: &MessageCatalog,
    engine_installation: &EngineInstallation,
) -> Option<AreaSummary> {
    match engine_installation {
        EngineInstallation::VersionReported { .. } => None,
        EngineInstallation::EngineMissing => Some(summary_of(
            AreaStatus::AreaFailing,
            translated_messages::window::engine_missing(message_catalog),
        )),
        EngineInstallation::ScannerRefused { .. } => Some(condition_summary(
            engine_condition(engine_installation),
            translated_messages::window::scanner_refused(message_catalog),
        )),
        EngineInstallation::VersionUnverified(_) => Some(condition_summary(
            engine_condition(engine_installation),
            translated_messages::window::version_unverified(message_catalog),
        )),
    }
}

fn scanner_trust_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
) -> Option<AreaSummary> {
    let trust_condition = program_trust_condition(
        &protection_evidence.program_trust,
        TrustedProgramGroup::ScannerPrograms,
    );
    match trust_condition {
        CheckedCondition::ConditionMet => None,
        CheckedCondition::ConditionFailed => Some(
            translated_messages::window::scanner_program_refused(message_catalog),
        ),
        CheckedCondition::EvidenceUnknown => {
            Some(translated_messages::window::unknown_whether_scanners_trusted(message_catalog))
        }
        CheckedCondition::SetupSuggested
        | CheckedCondition::ReviewSuggested
        | CheckedCondition::PrerequisiteMissing => Some(
            translated_messages::window::scanner_copy_account_ignored(message_catalog),
        ),
    }
    .map(|live_state_text| condition_summary(trust_condition, live_state_text))
}

fn reduction_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    setting_group: ReducedSettingGroup,
) -> Option<AreaSummary> {
    let reduction_condition =
        runtime_reduction_condition(&protection_evidence.runtime_reductions, setting_group);
    match reduction_condition {
        CheckedCondition::ConditionMet => None,
        CheckedCondition::EvidenceUnknown => Some(
            translated_messages::window::runtime_changes_unknown(message_catalog),
        ),
        CheckedCondition::SetupSuggested
        | CheckedCondition::ReviewSuggested
        | CheckedCondition::ConditionFailed
        | CheckedCondition::PrerequisiteMissing => Some(
            translated_messages::window::settings_reduced_runtime(message_catalog),
        ),
    }
    .map(|live_state_text| condition_summary(reduction_condition, live_state_text))
}

fn scan_engine_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
) -> AreaSummary {
    let daemon_evidence = &protection_evidence.daemon_evidence;
    worst_summary(
        condition_summary(
            daemon_condition(daemon_evidence),
            daemon_text(message_catalog, daemon_evidence),
        ),
        [
            engine_installation_summary(message_catalog, &protection_evidence.engine_installation),
            scanner_trust_summary(message_catalog, protection_evidence),
            reduction_summary(
                message_catalog,
                protection_evidence,
                ReducedSettingGroup::EngineSettings,
            ),
        ],
    )
}

fn waiting_for_daemon_text(message_catalog: &MessageCatalog) -> String {
    translated_messages::window::waiting_daemon(message_catalog)
}

fn shown_coverage_text(coverage_summary: &str, home_directory: &str) -> String {
    if home_directory.is_empty() || home_directory == "/" {
        return coverage_summary.to_owned();
    }
    coverage_summary
        .replace(&format!("{home_directory}/"), "~/")
        .replace(&format!("{home_directory},"), "~,")
}

fn watched_paths_text(watch_scope: &WatchScope, home_directory: &str) -> String {
    shown_coverage_text(
        &watch_scope
            .watched_locations()
            .into_iter()
            .map(WatchedLocation::location_path)
            .collect::<Vec<_>>()
            .join(", "),
        home_directory,
    )
}

fn on_access_text(
    message_catalog: &MessageCatalog,
    on_access_evidence: &OnAccessEvidence,
    daemon_answering: bool,
    home_directory: &str,
) -> String {
    match on_access_evidence.on_access_scanner {
        OnAccessScanner::UnitStateUnknown => {
            translated_messages::window::unit_state_unknown_access(message_catalog)
        }
        OnAccessScanner::NeverSetUp => {
            translated_messages::window::never_set_up_access(message_catalog)
        }
        OnAccessScanner::UnitStopped { .. } | OnAccessScanner::MonitorRunning
            if !daemon_answering =>
        {
            waiting_for_daemon_text(message_catalog)
        }
        OnAccessScanner::UnitStopped { .. } => {
            translated_messages::window::unit_stopped_access(message_catalog)
        }
        OnAccessScanner::MonitorRunning => match &on_access_evidence.on_access_config {
            OnAccessConfig::ConfigUnreadable(_) => {
                translated_messages::window::config_unreadable(message_catalog)
            }
            OnAccessConfig::ConfigRead {
                watch_scope: WatchScope::NothingWatched,
                ..
            } => translated_messages::window::nothing_watched(message_catalog),
            OnAccessConfig::ConfigRead {
                watch_scope: watch_scope @ WatchScope::WatchedLocations { .. },
                configured_prevention,
                setting_conflicts,
                ..
            } => match on_access_blocking(
                *configured_prevention,
                setting_conflicts,
                on_access_evidence.kernel_blocking_support,
            ) {
                OnAccessBlocking::PreventionOff
                | OnAccessBlocking::PreventionConflictsWithMounts => {
                    translated_messages::window::checks_files_not_block(message_catalog)
                }
                OnAccessBlocking::KernelCannotBlock => {
                    translated_messages::window::checks_files_kernel_cannot(message_catalog)
                }
                OnAccessBlocking::KernelSupportUnknown(_) => {
                    translated_messages::window::checks_files_blocking_unknown(message_catalog)
                }
                OnAccessBlocking::BlocksDetectedFiles => {
                    translated_messages::window::blocking_paths(
                        message_catalog,
                        watched_paths_text(watch_scope, home_directory),
                    )
                }
            },
        },
    }
}

fn on_access_setup_summary(
    message_catalog: &MessageCatalog,
    on_access_evidence: &OnAccessEvidence,
) -> Option<AreaSummary> {
    let setup_findings = on_access_setup_findings(on_access_evidence);
    let first_finding = setup_findings.first()?;
    Some(
        if setup_findings
            .iter()
            .all(OnAccessSetupFinding::evidence_is_missing)
        {
            condition_summary(
                CheckedCondition::EvidenceUnknown,
                translated_messages::window::folder_watch_limit_unknown(message_catalog),
            )
        } else {
            condition_summary(
                CheckedCondition::ReviewSuggested,
                match first_finding {
                    OnAccessSetupFinding::MountWatchConflicts { .. } => {
                        translated_messages::window::mount_watch_conflicts(message_catalog)
                    }
                    OnAccessSetupFinding::ClamdUserNotExcluded => {
                        translated_messages::window::clamd_user_not_excluded(message_catalog)
                    }
                    OnAccessSetupFinding::WholeRootIncluded => {
                        translated_messages::window::whole_root_included(message_catalog)
                    }
                    OnAccessSetupFinding::WatchLimitLow { .. }
                    | OnAccessSetupFinding::WatchLimitUnknown { .. } => {
                        translated_messages::window::watch_limit_low(message_catalog)
                    }
                },
            )
        },
    )
}

fn on_access_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    home_directory: &str,
) -> AreaSummary {
    let daemon_answering = daemon_is_answering(&protection_evidence.daemon_evidence);
    let on_access_evidence = &protection_evidence.on_access_evidence;
    worst_summary(
        condition_summary(
            on_access_condition(message_catalog, on_access_evidence, daemon_answering),
            on_access_text(
                message_catalog,
                on_access_evidence,
                daemon_answering,
                home_directory,
            ),
        ),
        [
            on_access_setup_summary(message_catalog, on_access_evidence),
            reduction_summary(
                message_catalog,
                protection_evidence,
                ReducedSettingGroup::OnAccessSettings,
            ),
        ],
    )
}

fn scheduled_scan_text(
    message_catalog: &MessageCatalog,
    scheduled_scan_evidence: &ScheduledScanEvidence,
    daemon_answering: bool,
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
) -> String {
    match scheduled_scan_evidence {
        ScheduledScanEvidence::SystemTimer { .. } if !daemon_answering => {
            waiting_for_daemon_text(message_catalog)
        }
        ScheduledScanEvidence::SystemTimer {
            timer_state: TimerState::TimerInactive,
            ..
        } => translated_messages::window::timer_not_active(message_catalog),
        ScheduledScanEvidence::SystemTimer {
            timer_state: TimerState::TimerActive { next_run },
            scan_service,
            ..
        } => match scan_service {
            ScanServiceEvidence::ServiceConfigured { .. }
                if scheduled_scan_condition(scheduled_scan_evidence, daemon_answering)
                    != CheckedCondition::ConditionMet =>
            {
                translated_messages::window::last_scan_failed(message_catalog)
            }
            ScanServiceEvidence::ServiceConfigured { .. } => match next_run {
                UnitTimestamp::RecordedAt { recorded_at } => {
                    translated_messages::window::next_scan(
                        message_catalog,
                        relative_text(moment_formatters, reference_moment, *recorded_at),
                    )
                }
                UnitTimestamp::NeverRecorded => {
                    translated_messages::window::no_next_scan_planned(message_catalog)
                }
            },
            ScanServiceEvidence::ServiceMissing => {
                translated_messages::window::service_missing(message_catalog)
            }
            ScanServiceEvidence::ServiceUnreadable => {
                translated_messages::window::service_unreadable(message_catalog)
            }
        },
        ScheduledScanEvidence::LazaretSchedule => {
            translated_messages::window::lazaret_schedule(message_catalog)
        }
        ScheduledScanEvidence::NoSchedule => {
            translated_messages::window::no_schedule(message_catalog)
        }
    }
}

fn account_finding_summary(
    account_findings: &[AccountSettingFinding],
    finding_matches: fn(&AccountSettingFinding) -> bool,
    live_state_text: String,
) -> Option<AreaSummary> {
    account_findings
        .iter()
        .any(finding_matches)
        .then(|| summary_of(AreaStatus::AreaNeedsReview, live_state_text))
}

const fn changes_schedule_unit(account_finding: &AccountSettingFinding) -> bool {
    match account_finding {
        AccountSettingFinding::ScheduleUnitChanged { .. } => true,
        AccountSettingFinding::BroadExclusion { .. } => false,
    }
}

const fn excludes_broadly(account_finding: &AccountSettingFinding) -> bool {
    match account_finding {
        AccountSettingFinding::BroadExclusion { .. } => true,
        AccountSettingFinding::ScheduleUnitChanged { .. } => false,
    }
}

fn scheduled_scans_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
) -> AreaSummary {
    let daemon_answering = daemon_is_answering(&protection_evidence.daemon_evidence);
    let scheduled_scan_evidence = &protection_evidence.scheduled_scan_evidence;
    worst_summary(
        condition_summary(
            scheduled_scan_condition(scheduled_scan_evidence, daemon_answering),
            scheduled_scan_text(
                message_catalog,
                scheduled_scan_evidence,
                daemon_answering,
                moment_formatters,
                reference_moment,
            ),
        ),
        [account_finding_summary(
            &protection_evidence.account_setting_findings,
            changes_schedule_unit,
            translated_messages::window::schedule_changed_outside_lazaret(message_catalog),
        )],
    )
}

fn manual_scan_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
) -> AreaSummary {
    let scanner_summary = match protection_evidence.engine_installation {
        EngineInstallation::EngineMissing => summary_of(
            AreaStatus::AreaFailing,
            translated_messages::window::engine_missing(message_catalog),
        ),
        EngineInstallation::VersionReported { .. }
        | EngineInstallation::ScannerRefused { .. }
        | EngineInstallation::VersionUnverified(_)
            if daemon_is_answering(&protection_evidence.daemon_evidence) =>
        {
            summary_of(
                AreaStatus::AreaHealthy,
                translated_messages::window::ready_scan(message_catalog),
            )
        }
        EngineInstallation::VersionReported { .. }
        | EngineInstallation::ScannerRefused { .. }
        | EngineInstallation::VersionUnverified(_) => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::uses_slower_clamscan(message_catalog),
        ),
    };
    worst_summary(
        scanner_summary,
        [account_finding_summary(
            &protection_evidence.account_setting_findings,
            excludes_broadly,
            translated_messages::window::exclusion_skip_malware(message_catalog),
        )],
    )
}

pub fn removable_drives_summary(
    message_catalog: &MessageCatalog,
    removable_drives_status: &RemovableDrivesStatus,
) -> AreaSummary {
    match &removable_drives_status.device_scan_status {
        DeviceScanStatus::DeviceScanRunning { drive_name } => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::device_scan_running(message_catalog, drive_name),
        ),
        DeviceScanStatus::DeviceScanEnded {
            drive_name,
            scan_result: ScanResultsStatus::ThreatsDetected,
        } => summary_of(
            AreaStatus::AreaNeedsReview,
            translated_messages::window::device_scan_ended(message_catalog, drive_name),
        ),
        DeviceScanStatus::NoDeviceScanYet
        | DeviceScanStatus::DeviceScanEnded {
            scan_result:
                ScanResultsStatus::NoThreatsDetected
                | ScanResultsStatus::FinishedWithProblems
                | ScanResultsStatus::ScanCancelled,
            ..
        } => summary_of(
            AreaStatus::AreaHealthy,
            auto_scan_state_text(message_catalog, removable_drives_status.auto_scan_settings),
        ),
    }
}

fn alerts_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    alert_readiness: &AlertReadiness,
) -> Option<AreaSummary> {
    let alert_condition = alerts_condition(
        alert_readiness,
        protection_evidence.background_service_state,
    );
    if alert_condition == CheckedCondition::ConditionMet {
        return None;
    }
    let live_state_text = match alert_readiness.journal_access {
        JournalAccess::JournalUnreadable => {
            translated_messages::window::journal_unreadable(message_catalog)
        }
        JournalAccess::FollowingFailed(_) => {
            translated_messages::window::following_failed(message_catalog)
        }
        JournalAccess::FollowingJournal if !alert_readiness.notifications_enabled => {
            translated_messages::window::notifications_off(message_catalog)
        }
        JournalAccess::FollowingJournal => {
            translated_messages::window::alerts_stop_lazaret_quits(message_catalog)
        }
    };
    Some(condition_summary(alert_condition, live_state_text))
}

fn process_attach_summary(
    message_catalog: &MessageCatalog,
    process_attach_scope: ProcessAttachScope,
) -> Option<AreaSummary> {
    let attach_condition = process_attach_condition(process_attach_scope);
    match process_attach_scope {
        ProcessAttachScope::AttachRestricted => None,
        ProcessAttachScope::AnyProgramMayAttach | ProcessAttachScope::YamaNotLoaded => Some(
            translated_messages::window::other_programs_attach_lazaret(message_catalog),
        ),
        ProcessAttachScope::ScopeUnreadable(_) => {
            Some(translated_messages::window::unknown_whether_programs_attach(message_catalog))
        }
    }
    .map(|live_state_text| condition_summary(attach_condition, live_state_text))
}

pub fn detections_summary(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    unresolved_detections: usize,
    alert_readiness: &AlertReadiness,
) -> AreaSummary {
    let decision_summary = if unresolved_detections == 0 {
        summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::nothing_decide(message_catalog),
        )
    } else {
        summary_of(
            AreaStatus::AreaNeedsReview,
            translated_messages::window::count_needs_decision(
                message_catalog,
                unresolved_detections,
            ),
        )
    };
    worst_summary(
        decision_summary,
        [
            alerts_summary(message_catalog, protection_evidence, alert_readiness),
            process_attach_summary(message_catalog, protection_evidence.process_attach_scope),
        ],
    )
}

pub fn quarantine_summary(
    message_catalog: &MessageCatalog,
    quarantine_entry_count: QuarantineEntryCount,
) -> AreaSummary {
    match quarantine_entry_count {
        QuarantineEntryCount::CountLoading => summary_of(
            AreaStatus::AreaUnknown,
            translated_messages::window::loading_label(message_catalog),
        ),
        QuarantineEntryCount::EntriesCounted { entry_count: 0 } => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::quarantine_empty(message_catalog),
        ),
        QuarantineEntryCount::EntriesCounted { entry_count } => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::count_item(message_catalog, entry_count),
        ),
        QuarantineEntryCount::CountUnavailable => summary_of(
            AreaStatus::AreaFailing,
            translated_messages::window::quarantine_cannot_read(message_catalog),
        ),
    }
}

fn trusted_entries_text(message_catalog: &MessageCatalog, trusted_entries: usize) -> String {
    if trusted_entries == 0 {
        return translated_messages::window::nothing_trusted(message_catalog);
    }
    translated_messages::window::count_item_trusted(message_catalog, trusted_entries)
}

fn trusted_detections_summary(
    message_catalog: &MessageCatalog,
    trust_list_reading: &TrustListReading,
) -> AreaSummary {
    let live_state_text = match trust_list_reading {
        TrustListReading::FolderUnreadable(_) => {
            translated_messages::window::signature_folder_unreadable(message_catalog)
        }
        TrustListReading::FolderMissing => trusted_entries_text(message_catalog, 0),
        TrustListReading::ListsRead(trust_list) if !trust_list.foreign_allowlists.is_empty() => {
            translated_messages::window::another_allowlist_silences_clamav(message_catalog)
        }
        TrustListReading::ListsRead(trust_list) => {
            match (&trust_list.trusted_files, &trust_list.ignored_signatures) {
                (
                    LazaretListReading::ListRead(trusted_files),
                    LazaretListReading::ListRead(ignored_signatures),
                ) => trusted_entries_text(
                    message_catalog,
                    trusted_files.len() + ignored_signatures.len(),
                ),
                (LazaretListReading::ListUnreadable(_), _)
                | (LazaretListReading::ListRead(_), LazaretListReading::ListUnreadable(_)) => {
                    translated_messages::window::lazaret_allowlist_unreadable(message_catalog)
                }
            }
        }
    };
    condition_summary(
        trust_list_condition(message_catalog, trust_list_reading),
        live_state_text,
    )
}

pub fn sent_samples_summary(
    message_catalog: &MessageCatalog,
    submission_tally: SubmissionTally,
) -> AreaSummary {
    match submission_tally {
        SubmissionTally::TallyLoading => summary_of(
            AreaStatus::AreaUnknown,
            translated_messages::window::loading_label(message_catalog),
        ),
        SubmissionTally::TallyUnavailable => summary_of(
            AreaStatus::AreaFailing,
            translated_messages::window::sent_samples_cannot_read(message_catalog),
        ),
        SubmissionTally::TallyCounted {
            submitted_count: 0, ..
        } => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::nothing_sent(message_catalog),
        ),
        SubmissionTally::TallyCounted { refused_count, .. } if refused_count > 0 => summary_of(
            AreaStatus::AreaNeedsReview,
            translated_messages::window::count_samples_refused(message_catalog, refused_count),
        ),
        SubmissionTally::TallyCounted { awaiting_count, .. } if awaiting_count > 0 => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::count_samples_awaiting_review(
                message_catalog,
                awaiting_count,
            ),
        ),
        SubmissionTally::TallyCounted {
            submitted_count, ..
        } => summary_of(
            AreaStatus::AreaHealthy,
            translated_messages::window::count_samples_sent(message_catalog, submitted_count),
        ),
    }
}

pub fn evidence_area_summaries(
    message_catalog: &MessageCatalog,
    protection_evidence: &ProtectionEvidence,
    moment_formatters: &MomentFormatters,
    reference_moment: Timestamp,
    home_directory: &str,
) -> Vec<SidebarAreaSummary> {
    vec![
        SidebarAreaSummary {
            application_page: ApplicationPage::SignatureSources,
            area_summary: signature_sources_summary(
                message_catalog,
                &protection_evidence.signature_evidence,
                reference_moment,
            ),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::DatabaseUpdates,
            area_summary: database_updates_summary(
                message_catalog,
                protection_evidence,
                moment_formatters,
                reference_moment,
            ),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::ScanEngine,
            area_summary: scan_engine_summary(message_catalog, protection_evidence),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::OnAccessScanning,
            area_summary: on_access_summary(message_catalog, protection_evidence, home_directory),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::ScheduledScans,
            area_summary: scheduled_scans_summary(
                message_catalog,
                protection_evidence,
                moment_formatters,
                reference_moment,
            ),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::ManualScan,
            area_summary: manual_scan_summary(message_catalog, protection_evidence),
        },
        SidebarAreaSummary {
            application_page: ApplicationPage::TrustedDetections,
            area_summary: trusted_detections_summary(
                message_catalog,
                &protection_evidence.trust_list,
            ),
        },
    ]
}

fn sidebar_position(application_page: ApplicationPage) -> usize {
    ALL_APPLICATION_PAGES
        .iter()
        .position(|listed_page| *listed_page == application_page)
        .unwrap_or(ALL_APPLICATION_PAGES.len())
}

pub fn with_reported_summaries(
    known_summaries: Vec<SidebarAreaSummary>,
    reported_summaries: impl IntoIterator<Item = SidebarAreaSummary>,
) -> Vec<SidebarAreaSummary> {
    let mut merged_summaries = reported_summaries.into_iter().fold(
        known_summaries,
        |mut merged_summaries, reported_summary| {
            merged_summaries.retain(|known_summary| {
                known_summary.application_page != reported_summary.application_page
            });
            merged_summaries.push(reported_summary);
            merged_summaries
        },
    );
    merged_summaries
        .sort_by_key(|sidebar_summary| sidebar_position(sidebar_summary.application_page));
    merged_summaries
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AreaReportProgress {
    EveryAreaReported,
    AreasAwaited,
}

pub fn area_report_progress(area_summaries: &[SidebarAreaSummary]) -> AreaReportProgress {
    let every_page_reported = ALL_APPLICATION_PAGES.iter().all(|application_page| {
        area_summaries
            .iter()
            .any(|sidebar_summary| sidebar_summary.application_page == *application_page)
    });
    if every_page_reported {
        AreaReportProgress::EveryAreaReported
    } else {
        AreaReportProgress::AreasAwaited
    }
}

pub fn first_area_needing_attention(area_summaries: &[SidebarAreaSummary]) -> ApplicationPage {
    area_summaries
        .iter()
        .find(|sidebar_summary| sidebar_summary.area_summary.area_status.needs_attention())
        .map_or(ApplicationPage::Detections, |sidebar_summary| {
            sidebar_summary.application_page
        })
}

#[cfg(test)]
mod application_page_status_tests {
    use clamd_configuration::override_reports::OverrideLifetime;

    use super::*;
    use crate::{
        host_services::{
            clamav_programs::database_directory_status::DatabaseFolderReadFailure,
            protection_evidence::{
                host_protection_evidence::{
                    ClamdConfigReadFailure, ClamdUserExclusion, OverridesChangeTime,
                    OverridesReadFailure, ProgramTrustInspection, ReducedSetting,
                    RuntimeReductions, ScanUnitResult, UpdaterEvidence, UpdaterUnitResult,
                },
                kernel_on_access_support::{KernelBlockingSupport, KernelConfigReadFailure},
                protection_evidence_fixtures::{
                    REFERENCE_MOMENT, english_formatters, healthy_evidence,
                },
                service_run_journal::ScanRunHistory,
            },
            systemd_bus::host_systemd_units::ServiceRunState,
        },
        scans::removable_drives_page::drive_mount_checks::DeviceAutoScanSettings,
        signatures::database_updates_page::signature_update_run::updater_exit_status::SignatureUpdaterProgram,
    };

    fn idle_alert_readiness() -> AlertReadiness {
        AlertReadiness {
            journal_access: JournalAccess::FollowingJournal,
            notifications_enabled: true,
        }
    }

    const fn idle_drive_settings() -> DeviceAutoScanSettings {
        DeviceAutoScanSettings {
            auto_scan_enabled: true,
            maximum_gigabytes: 32,
            skip_on_battery: true,
        }
    }

    fn idle_summaries(
        message_catalog: &MessageCatalog,
        protection_evidence: &ProtectionEvidence,
    ) -> Vec<SidebarAreaSummary> {
        with_reported_summaries(
            evidence_area_summaries(
                message_catalog,
                protection_evidence,
                &english_formatters(),
                REFERENCE_MOMENT,
                "/home/user",
            ),
            [
                SidebarAreaSummary {
                    application_page: ApplicationPage::RemovableDrives,
                    area_summary: removable_drives_summary(
                        message_catalog,
                        &RemovableDrivesStatus {
                            auto_scan_settings: idle_drive_settings(),
                            device_scan_status: DeviceScanStatus::NoDeviceScanYet,
                        },
                    ),
                },
                SidebarAreaSummary {
                    application_page: ApplicationPage::Detections,
                    area_summary: detections_summary(
                        message_catalog,
                        protection_evidence,
                        0,
                        &idle_alert_readiness(),
                    ),
                },
                SidebarAreaSummary {
                    application_page: ApplicationPage::Quarantine,
                    area_summary: quarantine_summary(
                        message_catalog,
                        QuarantineEntryCount::EntriesCounted { entry_count: 0 },
                    ),
                },
                SidebarAreaSummary {
                    application_page: ApplicationPage::SentSamples,
                    area_summary: sent_samples_summary(
                        message_catalog,
                        SubmissionTally::TallyCounted {
                            submitted_count: 0,
                            awaiting_count: 0,
                            refused_count: 0,
                        },
                    ),
                },
            ],
        )
    }

    fn summary_for(
        message_catalog: &MessageCatalog,
        application_page: ApplicationPage,
        protection_evidence: &ProtectionEvidence,
    ) -> AreaSummary {
        idle_summaries(message_catalog, protection_evidence)
            .into_iter()
            .find(|sidebar_summary| sidebar_summary.application_page == application_page)
            .map(|sidebar_summary| sidebar_summary.area_summary)
            .expect("every application page has an idle summary")
    }

    fn status_for(
        message_catalog: &MessageCatalog,
        application_page: ApplicationPage,
        protection_evidence: &ProtectionEvidence,
    ) -> AreaStatus {
        summary_for(message_catalog, application_page, protection_evidence).area_status
    }

    fn daemon_stopped_evidence() -> ProtectionEvidence {
        ProtectionEvidence {
            daemon_evidence: DaemonEvidence::UnitStopped {
                service_unit: "clamav-daemon.service",
            },
            ..healthy_evidence()
        }
    }

    #[test]
    fn a_healthy_host_is_healthy_in_every_area_with_its_live_state() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = healthy_evidence();
        let area_summaries = idle_summaries(message_catalog, &protection_evidence);
        assert!(area_summaries.iter().all(|sidebar_summary| {
            sidebar_summary.area_summary.area_status == AreaStatus::AreaHealthy
        }));
        let live_texts = area_summaries
            .iter()
            .map(|sidebar_summary| sidebar_summary.area_summary.live_state_text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            live_texts,
            vec![
                "Official signatures only",
                "Definitions from 5 hours ago",
                "Ready to scan",
                "clamd answering",
                "Blocking ~/Downloads",
                "Next scan in 6 hours",
                "Scans drives up to 32.0\u{a0}GB",
                "Nothing to decide",
                "Empty",
                "Nothing trusted",
                "Nothing sent",
            ]
        );
        assert_eq!(
            first_area_needing_attention(&area_summaries),
            ApplicationPage::Detections
        );
    }

    #[test]
    fn a_stopped_daemon_fails_the_engine_and_leaves_the_clamd_scans_waiting() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = daemon_stopped_evidence();
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::ScanEngine,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaFailing,
                live_state_text: "clamd not running".to_owned(),
            }
        );
        [
            ApplicationPage::OnAccessScanning,
            ApplicationPage::ScheduledScans,
        ]
        .into_iter()
        .for_each(|waiting_area| {
            assert_eq!(
                summary_for(message_catalog, waiting_area, &protection_evidence),
                AreaSummary {
                    area_status: AreaStatus::AreaWaiting,
                    live_state_text: "Waiting for clamd".to_owned(),
                }
            );
        });
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::ManualScan,
                &protection_evidence
            )
            .live_state_text,
            "Uses the slower clamscan"
        );
        let area_summaries = idle_summaries(message_catalog, &protection_evidence);
        assert_eq!(
            first_area_needing_attention(&area_summaries),
            ApplicationPage::ScanEngine
        );
    }

    #[test]
    fn an_unreadable_clamd_config_leaves_on_access_unknown() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = ProtectionEvidence {
            on_access_evidence: OnAccessEvidence {
                on_access_config: OnAccessConfig::ConfigUnreadable(
                    ClamdConfigReadFailure::NoReadableConfig,
                ),
                ..healthy_evidence().on_access_evidence
            },
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::OnAccessScanning,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaUnknown,
                live_state_text: "clamd.conf unreadable".to_owned(),
            }
        );
    }

    #[test]
    fn a_failed_updater_needs_review_in_database_updates() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = ProtectionEvidence {
            signature_evidence: SignatureEvidence {
                updater_evidence: vec![UpdaterEvidence {
                    updater_program: SignatureUpdaterProgram::Freshclam,
                    service_unit: "clamav-freshclam.service",
                    last_result: UpdaterUnitResult::UpdaterError { exit_status: 1 },
                    last_completed_run: UpdaterRunHistory::NoCompletedUpdate,
                    run_state: ServiceRunState::ServiceIdle,
                }],
                ..healthy_evidence().signature_evidence
            },
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::DatabaseUpdates,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaNeedsReview,
                live_state_text: "Last update failed".to_owned(),
            }
        );
        assert_eq!(
            first_area_needing_attention(&idle_summaries(message_catalog, &protection_evidence)),
            ApplicationPage::DatabaseUpdates
        );
    }

    #[test]
    fn a_completed_update_is_shown_as_the_update_time() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = ProtectionEvidence {
            signature_evidence: SignatureEvidence {
                updater_evidence: vec![UpdaterEvidence {
                    updater_program: SignatureUpdaterProgram::Freshclam,
                    service_unit: "clamav-freshclam.service",
                    last_result: UpdaterUnitResult::UpdateSucceeded,
                    last_completed_run: UpdaterRunHistory::CompletedUpdate {
                        finished_at: REFERENCE_MOMENT - jiff::SignedDuration::from_hours(2),
                    },
                    run_state: ServiceRunState::ServiceIdle,
                }],
                ..healthy_evidence().signature_evidence
            },
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::DatabaseUpdates,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaHealthy,
                live_state_text: "Updated 2 hours ago".to_owned(),
            }
        );
    }

    #[test]
    fn an_inactive_timer_fails_the_scheduled_scans() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = ProtectionEvidence {
            scheduled_scan_evidence: ScheduledScanEvidence::SystemTimer {
                service_unit: "clamdscan.service",
                timer_state: TimerState::TimerInactive,
                scan_service: ScanServiceEvidence::ServiceConfigured {
                    scan_targets: vec!["/tmp".to_owned()],
                    last_result: ScanUnitResult::NothingFound,
                    scan_run_state: ServiceRunState::ServiceIdle,
                },
                last_completed_run: ScanRunHistory::NoCompletedScan,
            },
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::ScheduledScans,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaFailing,
                live_state_text: "Timer not active".to_owned(),
            }
        );
    }

    #[test]
    fn unreadable_evidence_is_never_reported_as_healthy() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let unknown_cases = [
            (
                ApplicationPage::ScanEngine,
                ProtectionEvidence {
                    daemon_evidence: DaemonEvidence::UnitStateUnknown,
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::ScanEngine,
                ProtectionEvidence {
                    program_trust: ProgramTrustInspection::CheckInterrupted,
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::DatabaseUpdates,
                ProtectionEvidence {
                    program_trust: ProgramTrustInspection::CheckInterrupted,
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::DatabaseUpdates,
                ProtectionEvidence {
                    signature_evidence: SignatureEvidence {
                        database_evidence: DatabaseEvidence::InspectionInterrupted,
                        ..healthy_evidence().signature_evidence
                    },
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::SignatureSources,
                ProtectionEvidence {
                    signature_evidence: SignatureEvidence {
                        third_party_listing: ThirdPartySignatureListing::FolderUnreadable(
                            DatabaseFolderReadFailure::ReadingTaskInterrupted,
                        ),
                        ..healthy_evidence().signature_evidence
                    },
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::OnAccessScanning,
                ProtectionEvidence {
                    on_access_evidence: OnAccessEvidence {
                        on_access_scanner: OnAccessScanner::UnitStateUnknown,
                        ..healthy_evidence().on_access_evidence
                    },
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::OnAccessScanning,
                ProtectionEvidence {
                    runtime_reductions: RuntimeReductions::OverridesUnreadable(
                        OverridesReadFailure::ReadingTaskInterrupted,
                    ),
                    ..healthy_evidence()
                },
            ),
            (
                ApplicationPage::ScheduledScans,
                ProtectionEvidence {
                    scheduled_scan_evidence: ScheduledScanEvidence::SystemTimer {
                        service_unit: "clamdscan.service",
                        timer_state: TimerState::TimerActive {
                            next_run: UnitTimestamp::NeverRecorded,
                        },
                        scan_service: ScanServiceEvidence::ServiceUnreadable,
                        last_completed_run: ScanRunHistory::NoCompletedScan,
                    },
                    ..healthy_evidence()
                },
            ),
        ];
        unknown_cases
            .iter()
            .for_each(|(application_page, protection_evidence)| {
                assert_eq!(
                    status_for(message_catalog, *application_page, protection_evidence),
                    AreaStatus::AreaUnknown,
                    "{application_page:?}"
                );
            });
    }

    #[test]
    fn a_runtime_reduction_counts_against_the_area_of_its_setting() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = ProtectionEvidence {
            runtime_reductions: RuntimeReductions::SettingsReduced {
                change_time: OverridesChangeTime::ChangeTimeUnknown,
                reduced_settings: vec![ReducedSetting {
                    setting_key: "OnAccessPrevention".to_owned(),
                    base_value: "yes".to_owned(),
                    changed_value: "no".to_owned(),
                    override_lifetime: OverrideLifetime::Permanent,
                }],
            },
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(
                message_catalog,
                ApplicationPage::OnAccessScanning,
                &protection_evidence
            ),
            AreaSummary {
                area_status: AreaStatus::AreaNeedsReview,
                live_state_text: "Settings reduced at runtime".to_owned(),
            }
        );
        assert_eq!(
            status_for(
                message_catalog,
                ApplicationPage::ScanEngine,
                &protection_evidence
            ),
            AreaStatus::AreaHealthy
        );
    }

    #[test]
    fn detections_and_quarantine_follow_their_counts() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let protection_evidence = healthy_evidence();
        assert_eq!(
            detections_summary(
                message_catalog,
                &protection_evidence,
                2,
                &idle_alert_readiness()
            ),
            AreaSummary {
                area_status: AreaStatus::AreaNeedsReview,
                live_state_text: "2 need a decision".to_owned(),
            }
        );
        assert_eq!(
            quarantine_summary(
                message_catalog,
                QuarantineEntryCount::EntriesCounted { entry_count: 1 }
            ),
            AreaSummary {
                area_status: AreaStatus::AreaHealthy,
                live_state_text: "1 item".to_owned(),
            }
        );
        assert_eq!(
            detections_summary(
                message_catalog,
                &protection_evidence,
                2,
                &AlertReadiness {
                    journal_access: JournalAccess::JournalUnreadable,
                    notifications_enabled: true,
                },
            )
            .area_status,
            AreaStatus::AreaFailing
        );
    }

    #[test]
    fn the_process_attach_check_counts_toward_detections() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let attach_open = ProtectionEvidence {
            process_attach_scope: ProcessAttachScope::AnyProgramMayAttach,
            ..healthy_evidence()
        };
        assert_eq!(
            summary_for(message_catalog, ApplicationPage::Detections, &attach_open),
            AreaSummary {
                area_status: AreaStatus::AreaNeedsReview,
                live_state_text: "Other programs can attach to Lazaret".to_owned(),
            }
        );
        let attach_unreadable = ProtectionEvidence {
            process_attach_scope: ProcessAttachScope::ScopeUnreadable(
                crate::host_services::protection_evidence::process_attach_scope::ProcessAttachReadFailure::ReadingTaskInterrupted,
            ),
            ..healthy_evidence()
        };
        assert_eq!(
            status_for(
                message_catalog,
                ApplicationPage::Detections,
                &attach_unreadable
            ),
            AreaStatus::AreaUnknown
        );
        assert_eq!(
            status_for(
                message_catalog,
                ApplicationPage::Detections,
                &healthy_evidence()
            ),
            AreaStatus::AreaHealthy
        );
    }

    #[test]
    fn sent_samples_show_their_count_and_review_refusals() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let counted = |submitted_count, awaiting_count, refused_count| {
            sent_samples_summary(
                message_catalog,
                SubmissionTally::TallyCounted {
                    submitted_count,
                    awaiting_count,
                    refused_count,
                },
            )
        };
        assert_eq!(
            counted(0, 0, 0),
            summary_of(AreaStatus::AreaHealthy, "Nothing sent".to_owned())
        );
        assert_eq!(
            counted(3, 0, 0),
            summary_of(AreaStatus::AreaHealthy, "3 sent".to_owned())
        );
        assert_eq!(
            counted(3, 2, 0),
            summary_of(AreaStatus::AreaHealthy, "2 awaiting review".to_owned())
        );
        assert_eq!(
            counted(3, 2, 1),
            summary_of(
                AreaStatus::AreaNeedsReview,
                "1 refused by its service".to_owned()
            )
        );
        assert_eq!(
            sent_samples_summary(message_catalog, SubmissionTally::TallyUnavailable).area_status,
            AreaStatus::AreaFailing
        );
        assert_eq!(
            sent_samples_summary(message_catalog, SubmissionTally::TallyLoading).area_status,
            AreaStatus::AreaUnknown
        );
    }

    fn summary_list(area_statuses: &[(ApplicationPage, AreaStatus)]) -> Vec<SidebarAreaSummary> {
        area_statuses
            .iter()
            .map(|(application_page, area_status)| SidebarAreaSummary {
                application_page: *application_page,
                area_summary: summary_of(*area_status, String::new()),
            })
            .collect()
    }

    #[test]
    fn the_first_area_needing_attention_follows_the_sidebar_order() {
        assert_eq!(
            first_area_needing_attention(&summary_list(&[
                (ApplicationPage::DatabaseUpdates, AreaStatus::AreaHealthy),
                (ApplicationPage::OnAccessScanning, AreaStatus::AreaUnknown),
                (ApplicationPage::Quarantine, AreaStatus::AreaFailing),
            ])),
            ApplicationPage::OnAccessScanning
        );
        assert_eq!(
            first_area_needing_attention(&summary_list(&[
                (ApplicationPage::ScheduledScans, AreaStatus::AreaWaiting),
                (ApplicationPage::Quarantine, AreaStatus::AreaHealthy),
            ])),
            ApplicationPage::Detections
        );
        assert_eq!(
            first_area_needing_attention(&[]),
            ApplicationPage::Detections
        );
    }

    #[test]
    fn coverage_lines_shorten_the_home_folder() {
        assert_eq!(
            shown_coverage_text("/home/user/Downloads blocked on access", "/home/user"),
            "~/Downloads blocked on access"
        );
        assert_eq!(
            shown_coverage_text("/home/username/Downloads blocked", "/home/user"),
            "/home/username/Downloads blocked"
        );
    }

    #[test]
    fn on_access_follows_the_kernel_and_the_setup_review() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let with_on_access = |on_access_evidence| ProtectionEvidence {
            on_access_evidence,
            ..healthy_evidence()
        };
        let unknown_kernel = summary_for(
            message_catalog,
            ApplicationPage::OnAccessScanning,
            &with_on_access(OnAccessEvidence {
                kernel_blocking_support: KernelBlockingSupport::KernelConfigUnreadable(
                    KernelConfigReadFailure::NoKernelConfigFound,
                ),
                ..healthy_evidence().on_access_evidence
            }),
        );
        assert_eq!(unknown_kernel.area_status, AreaStatus::AreaUnknown);
        assert_eq!(
            unknown_kernel.live_state_text,
            "Checks files, blocking unknown"
        );
        let notify_only = summary_for(
            message_catalog,
            ApplicationPage::OnAccessScanning,
            &with_on_access(OnAccessEvidence {
                kernel_blocking_support: KernelBlockingSupport::NotifyOnly,
                ..healthy_evidence().on_access_evidence
            }),
        );
        assert_eq!(notify_only.area_status, AreaStatus::AreaNeedsReview);
        assert_eq!(
            notify_only.live_state_text,
            "Checks files, kernel can't block"
        );
        let OnAccessConfig::ConfigRead {
            watch_scope,
            configured_prevention,
            size_limit,
            ..
        } = healthy_evidence().on_access_evidence.on_access_config
        else {
            panic!("the healthy fixture reads its config");
        };
        let not_excluded = summary_for(
            message_catalog,
            ApplicationPage::OnAccessScanning,
            &with_on_access(OnAccessEvidence {
                on_access_config: OnAccessConfig::ConfigRead {
                    watch_scope,
                    configured_prevention,
                    setting_conflicts: Vec::new(),
                    clamd_user_exclusion: ClamdUserExclusion::ClamdUserNotExcluded,
                    size_limit,
                },
                ..healthy_evidence().on_access_evidence
            }),
        );
        assert_eq!(not_excluded.area_status, AreaStatus::AreaNeedsReview);
        assert_eq!(not_excluded.live_state_text, "clamd not excluded");
    }

    fn removable_drives_summary_with(
        message_catalog: &MessageCatalog,
        auto_scan_settings: DeviceAutoScanSettings,
        device_scan_status: DeviceScanStatus,
    ) -> AreaSummary {
        removable_drives_summary(
            message_catalog,
            &RemovableDrivesStatus {
                auto_scan_settings,
                device_scan_status,
            },
        )
    }

    #[test]
    fn removable_drives_show_the_auto_scan_choice_and_the_running_drive() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let enabled_settings = idle_drive_settings();
        assert_eq!(
            removable_drives_summary_with(
                message_catalog,
                DeviceAutoScanSettings {
                    auto_scan_enabled: false,
                    ..enabled_settings
                },
                DeviceScanStatus::NoDeviceScanYet
            ),
            AreaSummary {
                area_status: AreaStatus::AreaHealthy,
                live_state_text: "Off".to_owned(),
            }
        );
        assert_eq!(
            removable_drives_summary_with(
                message_catalog,
                DeviceAutoScanSettings {
                    maximum_gigabytes: 0,
                    ..enabled_settings
                },
                DeviceScanStatus::DeviceScanEnded {
                    drive_name: "USB STICK".to_owned(),
                    scan_result: ScanResultsStatus::NoThreatsDetected,
                }
            )
            .live_state_text,
            "Scans every drive"
        );
        assert_eq!(
            removable_drives_summary_with(
                message_catalog,
                enabled_settings,
                DeviceScanStatus::DeviceScanRunning {
                    drive_name: "USB STICK".to_owned()
                }
            ),
            AreaSummary {
                area_status: AreaStatus::AreaHealthy,
                live_state_text: "Scanning USB STICK".to_owned(),
            }
        );
    }

    #[test]
    fn a_device_scan_that_found_threats_needs_review() {
        let message_catalog = &crate::translated_messages::english_catalog();
        assert_eq!(
            removable_drives_summary_with(
                message_catalog,
                idle_drive_settings(),
                DeviceScanStatus::DeviceScanEnded {
                    drive_name: "CAMERA".to_owned(),
                    scan_result: ScanResultsStatus::ThreatsDetected,
                }
            ),
            AreaSummary {
                area_status: AreaStatus::AreaNeedsReview,
                live_state_text: "Threats found on CAMERA".to_owned(),
            }
        );
    }
}
