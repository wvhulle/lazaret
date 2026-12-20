use clamd_configuration::override_reports::OverrideLifetime;
use jiff::Timestamp;
use protection_status_proxy::{
    DaemonState, DatabaseAge, LatestDetection, OnAccessState, ProtectionReductions,
    ProtectionState, ReducedSetting, ScanProgress, SignatureFreshness, UpdaterState,
};

use crate::{
    findings::detections_page::detections_view_state::LatestOpenDetection,
    host_services::{
        protection_evidence::{
            clamav_engine_evidence::DatabaseEvidence,
            host_protection_evidence::{
                DaemonEvidence, OnAccessScanner, ProtectionEvidence, RuntimeReductions,
                SignatureEvidence, UpdaterEvidence,
            },
        },
        systemd_bus::host_systemd_units::UnitActivity,
    },
    shared_widgets::{
        scan_runs::scan_run_progress::ManualScanProgress,
        step_timeline::step_evidence_builders::CheckedCondition,
    },
    signatures::database_updates_page::database_updates_presentation::{
        database_condition, updater_failed,
    },
};

impl From<&LatestOpenDetection> for LatestDetection {
    fn from(latest_open_detection: &LatestOpenDetection) -> Self {
        match latest_open_detection {
            LatestOpenDetection::NoOpenDetection => Self::NoDetection,
            LatestOpenDetection::OpenDetection {
                signature_name,
                file_path,
                last_seen,
            } => Self::Detected {
                signature_name: signature_name.clone(),
                file_path: file_path.clone(),
                last_seen_unix_seconds: last_seen.as_second(),
            },
        }
    }
}

pub const fn published_detection_count(unresolved_detections: usize) -> u64 {
    unresolved_detections as u64
}

impl From<&DaemonEvidence> for DaemonState {
    fn from(daemon_evidence: &DaemonEvidence) -> Self {
        match daemon_evidence {
            DaemonEvidence::ClamdAnswering { .. } => Self::Answering,
            DaemonEvidence::UnitActiveNotAnswering { .. } => Self::ActiveNotAnswering,
            DaemonEvidence::UnitStopped { .. } => Self::Stopped,
            DaemonEvidence::UnitStateUnknown => Self::StateUnknown,
            DaemonEvidence::NeverSetUp => Self::NotSetUp,
        }
    }
}

impl From<OnAccessScanner> for OnAccessState {
    fn from(on_access_scanner: OnAccessScanner) -> Self {
        match on_access_scanner {
            OnAccessScanner::MonitorRunning => Self::Monitoring,
            OnAccessScanner::UnitStopped { .. } => Self::Stopped,
            OnAccessScanner::UnitStateUnknown => Self::StateUnknown,
            OnAccessScanner::NeverSetUp => Self::NotSetUp,
        }
    }
}

fn published_reduction(setting_key: &str, override_lifetime: OverrideLifetime) -> ReducedSetting {
    match override_lifetime {
        OverrideLifetime::Permanent => ReducedSetting::Permanent {
            setting_name: setting_key.to_owned(),
        },
        OverrideLifetime::ExpiresAt { expires_at } => ReducedSetting::Expiring {
            setting_name: setting_key.to_owned(),
            expires_at_unix_seconds: expires_at.as_second(),
        },
    }
}

impl From<&RuntimeReductions> for ProtectionReductions {
    fn from(runtime_reductions: &RuntimeReductions) -> Self {
        match runtime_reductions {
            RuntimeReductions::NothingReduced => Self::NothingReduced,
            RuntimeReductions::OverridesUnreadable(_) => Self::ReductionsUnreadable,
            RuntimeReductions::SettingsReduced {
                reduced_settings, ..
            } => Self::SettingsReduced {
                reduced_settings: reduced_settings
                    .iter()
                    .map(|reduced_setting| {
                        published_reduction(
                            &reduced_setting.setting_key,
                            reduced_setting.override_lifetime,
                        )
                    })
                    .collect(),
            },
            RuntimeReductions::BaseConfigUnreadable {
                overridden_settings,
                ..
            } => Self::SettingsReduced {
                reduced_settings: overridden_settings
                    .iter()
                    .map(|overridden_setting| {
                        published_reduction(
                            &overridden_setting.setting_key,
                            overridden_setting.override_lifetime,
                        )
                    })
                    .collect(),
            },
        }
    }
}

impl From<&ProtectionEvidence> for ProtectionState {
    fn from(protection_evidence: &ProtectionEvidence) -> Self {
        Self::Gathered {
            daemon_state: DaemonState::from(&protection_evidence.daemon_evidence),
            on_access_state: OnAccessState::from(
                protection_evidence.on_access_evidence.on_access_scanner,
            ),
            protection_reductions: ProtectionReductions::from(
                &protection_evidence.runtime_reductions,
            ),
        }
    }
}

fn database_age(database_evidence: &DatabaseEvidence, reference_moment: Timestamp) -> DatabaseAge {
    match database_evidence {
        DatabaseEvidence::BuiltAt { built_at } => {
            let built_at_unix_seconds = built_at.as_second();
            match database_condition(database_evidence, reference_moment) {
                CheckedCondition::ConditionMet => DatabaseAge::Fresh {
                    built_at_unix_seconds,
                },
                CheckedCondition::ReviewSuggested => DatabaseAge::Aging {
                    built_at_unix_seconds,
                },
                CheckedCondition::ConditionFailed
                | CheckedCondition::SetupSuggested
                | CheckedCondition::EvidenceUnknown
                | CheckedCondition::PrerequisiteMissing => DatabaseAge::Stale {
                    built_at_unix_seconds,
                },
            }
        }
        DatabaseEvidence::DatabaseMissing => DatabaseAge::Missing,
        DatabaseEvidence::AgeUndetermined | DatabaseEvidence::InspectionInterrupted => {
            DatabaseAge::Undetermined
        }
    }
}

fn updater_state(updater_evidence: &[UpdaterEvidence]) -> UpdaterState {
    if updater_evidence.is_empty() {
        UpdaterState::NotSetUp
    } else if updater_evidence.iter().any(updater_failed) {
        UpdaterState::Failing
    } else {
        UpdaterState::Healthy
    }
}

pub fn signature_freshness(
    signature_evidence: &SignatureEvidence,
    reference_moment: Timestamp,
) -> SignatureFreshness {
    SignatureFreshness::Checked {
        database_age: database_age(&signature_evidence.database_evidence, reference_moment),
        updater_state: updater_state(&signature_evidence.updater_evidence),
    }
}

pub const fn published_scan_progress(
    manual_scan_progress: ManualScanProgress,
    scheduled_scan_activity: UnitActivity,
) -> ScanProgress {
    match (manual_scan_progress, scheduled_scan_activity) {
        (ManualScanProgress::PreparingScan, _) => ScanProgress::ManualPreparing,
        (ManualScanProgress::FindingFiles { found_file_count }, _) => {
            ScanProgress::ManualFindingFiles { found_file_count }
        }
        (
            ManualScanProgress::ScanningFiles {
                inspected_file_count,
                planned_file_count,
                threat_count,
            },
            _,
        ) => ScanProgress::ManualScanning {
            inspected_file_count,
            planned_file_count,
            threat_count,
        },
        (ManualScanProgress::ManualScanIdle, UnitActivity::UnitActive) => {
            ScanProgress::ScheduledRunning
        }
        (ManualScanProgress::ManualScanIdle, UnitActivity::UnitInactive) => ScanProgress::Idle,
    }
}

#[cfg(test)]
mod protection_status_mapping_tests {
    use std::path::PathBuf;

    use jiff::SignedDuration;

    use super::*;
    use crate::{
        host_services::{
            protection_evidence::{
                host_protection_evidence::{
                    OverriddenSetting, OverridesChangeTime, OverridesReadFailure,
                    ReducedSetting as EvidenceReducedSetting, UpdaterUnitResult,
                },
                protection_evidence_fixtures::{REFERENCE_MOMENT, healthy_evidence},
                service_run_journal::UpdaterRunHistory,
            },
            systemd_bus::host_systemd_units::ServiceRunState,
        },
        signatures::database_updates_page::signature_update_run::updater_exit_status::SignatureUpdaterProgram,
    };

    #[test]
    fn healthy_evidence_publishes_an_answering_daemon_and_running_monitor() {
        assert_eq!(
            ProtectionState::from(&healthy_evidence()),
            ProtectionState::Gathered {
                daemon_state: DaemonState::Answering,
                on_access_state: OnAccessState::Monitoring,
                protection_reductions: ProtectionReductions::NothingReduced,
            }
        );
    }

    #[test]
    fn stopped_services_keep_their_state() {
        assert_eq!(
            DaemonState::from(&DaemonEvidence::UnitStopped {
                service_unit: "clamav-daemon.service"
            }),
            DaemonState::Stopped
        );
        assert_eq!(
            DaemonState::from(&DaemonEvidence::NeverSetUp),
            DaemonState::NotSetUp
        );
        assert_eq!(
            OnAccessState::from(OnAccessScanner::UnitStateUnknown),
            OnAccessState::StateUnknown
        );
    }

    #[test]
    fn reductions_keep_their_expiry() {
        let expires_at = REFERENCE_MOMENT + SignedDuration::from_hours(1);
        assert_eq!(
            ProtectionReductions::from(&RuntimeReductions::SettingsReduced {
                change_time: OverridesChangeTime::ChangeTimeUnknown,
                reduced_settings: vec![
                    EvidenceReducedSetting {
                        setting_key: "OnAccessPrevention".to_owned(),
                        base_value: "yes".to_owned(),
                        changed_value: "no".to_owned(),
                        override_lifetime: OverrideLifetime::ExpiresAt { expires_at },
                    },
                    EvidenceReducedSetting {
                        setting_key: "MaxThreads".to_owned(),
                        base_value: "12".to_owned(),
                        changed_value: "2".to_owned(),
                        override_lifetime: OverrideLifetime::Permanent,
                    },
                ],
            }),
            ProtectionReductions::SettingsReduced {
                reduced_settings: vec![
                    ReducedSetting::Expiring {
                        setting_name: "OnAccessPrevention".to_owned(),
                        expires_at_unix_seconds: expires_at.as_second(),
                    },
                    ReducedSetting::Permanent {
                        setting_name: "MaxThreads".to_owned(),
                    },
                ],
            }
        );
    }

    #[test]
    fn overrides_against_an_unreadable_base_still_count_as_reductions() {
        assert_eq!(
            ProtectionReductions::from(&RuntimeReductions::BaseConfigUnreadable {
                change_time: OverridesChangeTime::ChangeTimeUnknown,
                overridden_settings: vec![OverriddenSetting {
                    setting_key: "OnAccessPrevention".to_owned(),
                    changed_value: "no".to_owned(),
                    override_lifetime: OverrideLifetime::Permanent,
                }],
            }),
            ProtectionReductions::SettingsReduced {
                reduced_settings: vec![ReducedSetting::Permanent {
                    setting_name: "OnAccessPrevention".to_owned(),
                }],
            }
        );
        assert_eq!(
            ProtectionReductions::from(&RuntimeReductions::OverridesUnreadable(
                OverridesReadFailure::ReadingTaskInterrupted
            )),
            ProtectionReductions::ReductionsUnreadable
        );
    }

    fn database_built_hours_ago(built_hours_ago: i64) -> SignatureEvidence {
        SignatureEvidence {
            database_evidence: DatabaseEvidence::BuiltAt {
                built_at: REFERENCE_MOMENT - SignedDuration::from_hours(built_hours_ago),
            },
            ..healthy_evidence().signature_evidence
        }
    }

    #[test]
    fn database_age_follows_the_freshness_limits() {
        let built_at_unix_seconds = |built_hours_ago| {
            (REFERENCE_MOMENT - SignedDuration::from_hours(built_hours_ago)).as_second()
        };
        assert_eq!(
            signature_freshness(&database_built_hours_ago(5), REFERENCE_MOMENT),
            SignatureFreshness::Checked {
                database_age: DatabaseAge::Fresh {
                    built_at_unix_seconds: built_at_unix_seconds(5)
                },
                updater_state: UpdaterState::NotSetUp,
            }
        );
        assert!(matches!(
            signature_freshness(&database_built_hours_ago(5 * 24), REFERENCE_MOMENT),
            SignatureFreshness::Checked {
                database_age: DatabaseAge::Aging { .. },
                ..
            }
        ));
        assert!(matches!(
            signature_freshness(&database_built_hours_ago(9 * 24), REFERENCE_MOMENT),
            SignatureFreshness::Checked {
                database_age: DatabaseAge::Stale { .. },
                ..
            }
        ));
    }

    #[test]
    fn a_failed_updater_run_marks_the_updater_failing() {
        let updater_evidence = |last_result| UpdaterEvidence {
            last_result,
            ..healthy_updater()
        };
        assert_eq!(
            updater_state(&[updater_evidence(UpdaterUnitResult::UpdateSucceeded)]),
            UpdaterState::Healthy
        );
        assert_eq!(
            updater_state(&[
                updater_evidence(UpdaterUnitResult::UpdateSucceeded),
                updater_evidence(UpdaterUnitResult::UpdaterError { exit_status: 2 }),
            ]),
            UpdaterState::Failing
        );
    }

    fn healthy_updater() -> UpdaterEvidence {
        UpdaterEvidence {
            updater_program: SignatureUpdaterProgram::Freshclam,
            service_unit: "clamav-freshclam.service",
            last_result: UpdaterUnitResult::UpdateSucceeded,
            last_completed_run: UpdaterRunHistory::NoCompletedUpdate,
            run_state: ServiceRunState::ServiceIdle,
        }
    }

    #[test]
    fn a_missing_database_is_published_as_missing() {
        assert!(matches!(
            signature_freshness(
                &SignatureEvidence {
                    database_evidence: DatabaseEvidence::DatabaseMissing,
                    ..healthy_evidence().signature_evidence
                },
                REFERENCE_MOMENT
            ),
            SignatureFreshness::Checked {
                database_age: DatabaseAge::Missing,
                ..
            }
        ));
    }

    #[test]
    fn manual_progress_takes_precedence_over_a_scheduled_run() {
        assert_eq!(
            published_scan_progress(ManualScanProgress::ManualScanIdle, UnitActivity::UnitActive),
            ScanProgress::ScheduledRunning
        );
        assert_eq!(
            published_scan_progress(
                ManualScanProgress::ManualScanIdle,
                UnitActivity::UnitInactive
            ),
            ScanProgress::Idle
        );
        assert_eq!(
            published_scan_progress(
                ManualScanProgress::ScanningFiles {
                    inspected_file_count: 3,
                    planned_file_count: 9,
                    threat_count: 1,
                },
                UnitActivity::UnitActive
            ),
            ScanProgress::ManualScanning {
                inspected_file_count: 3,
                planned_file_count: 9,
                threat_count: 1,
            }
        );
    }

    #[test]
    fn the_latest_open_detection_travels_with_unix_seconds() {
        assert_eq!(
            LatestDetection::from(&LatestOpenDetection::OpenDetection {
                signature_name: "Eicar-Signature".to_owned(),
                file_path: PathBuf::from("/home/user/eicar.com"),
                last_seen: Timestamp::constant(1_794_200_000, 0),
            }),
            LatestDetection::Detected {
                signature_name: "Eicar-Signature".to_owned(),
                file_path: PathBuf::from("/home/user/eicar.com"),
                last_seen_unix_seconds: 1_794_200_000,
            }
        );
        assert_eq!(
            LatestDetection::from(&LatestOpenDetection::NoOpenDetection),
            LatestDetection::NoDetection
        );
    }
}
