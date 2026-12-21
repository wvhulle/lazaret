use std::time::SystemTime;

use clamd_configuration::override_reports::OverrideLifetime;
use jiff::Timestamp;
use protection_status_proxy::{
    DaemonState, DatabaseAge, DatabaseBuild, DatabaseReading, DetectedFile, ExpiringReduction,
    FileCount, ManualScan, ManualScanPhase, OnAccessState, OpenDetection, ProtectionReductions,
    ReductionsReading, ScheduledScan, SettingKey, SignatureName, ThreatCount, UpdaterState,
};

use crate::{
    host_services::{
        detection_journal::detection_history_store::StoredDetection,
        protection_evidence::{
            clamav_engine_evidence::DatabaseEvidence,
            host_protection_evidence::{
                DaemonEvidence, OnAccessScanner, ProtectionEvidence, RuntimeReductions,
                UpdaterEvidence,
            },
        },
        protection_status_publisher::protection_status_interface::PublishedEvidence,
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

impl From<&StoredDetection> for OpenDetection {
    fn from(stored_detection: &StoredDetection) -> Self {
        Self {
            signature: SignatureName::from(stored_detection.signature_name.clone()),
            file: DetectedFile::from(stored_detection.file_path.as_path()),
            last_seen: SystemTime::from(stored_detection.last_seen),
        }
    }
}

impl From<&DaemonEvidence> for DaemonState {
    fn from(daemon_evidence: &DaemonEvidence) -> Self {
        match daemon_evidence {
            DaemonEvidence::ClamdAnswering { .. } => Self::Answering,
            DaemonEvidence::UnitActiveNotAnswering { .. } => Self::ActiveNotAnswering,
            DaemonEvidence::UnitStopped { .. } => Self::Stopped,
            DaemonEvidence::UnitStateUnknown => Self::UnitStateUnknown,
            DaemonEvidence::NeverSetUp => Self::NotSetUp,
        }
    }
}

impl From<OnAccessScanner> for OnAccessState {
    fn from(on_access_scanner: OnAccessScanner) -> Self {
        match on_access_scanner {
            OnAccessScanner::MonitorRunning => Self::Monitoring,
            OnAccessScanner::UnitStopped { .. } => Self::Stopped,
            OnAccessScanner::UnitStateUnknown => Self::UnitStateUnknown,
            OnAccessScanner::NeverSetUp => Self::NotSetUp,
        }
    }
}

fn with_reduction(
    mut protection_reductions: ProtectionReductions,
    setting_key: &str,
    override_lifetime: OverrideLifetime,
) -> ProtectionReductions {
    let setting = SettingKey::from(setting_key.to_owned());
    match override_lifetime {
        OverrideLifetime::Permanent => protection_reductions.permanent.push(setting),
        OverrideLifetime::ExpiresAt { expires_at } => {
            protection_reductions.expiring.push(ExpiringReduction {
                setting,
                restored_at: SystemTime::from(expires_at),
            });
        }
    }
    protection_reductions
}

impl From<&RuntimeReductions> for ReductionsReading {
    fn from(runtime_reductions: &RuntimeReductions) -> Self {
        match runtime_reductions {
            RuntimeReductions::NothingReduced => Self::Read(ProtectionReductions::default()),
            RuntimeReductions::OverridesUnreadable(_) => Self::OverridesUnreadable,
            RuntimeReductions::SettingsReduced {
                reduced_settings, ..
            } => Self::Read(reduced_settings.iter().fold(
                ProtectionReductions::default(),
                |protection_reductions, reduced_setting| {
                    with_reduction(
                        protection_reductions,
                        &reduced_setting.setting_key,
                        reduced_setting.override_lifetime,
                    )
                },
            )),
            RuntimeReductions::BaseConfigUnreadable {
                overridden_settings,
                ..
            } => Self::Read(overridden_settings.iter().fold(
                ProtectionReductions::default(),
                |protection_reductions, overridden_setting| {
                    with_reduction(
                        protection_reductions,
                        &overridden_setting.setting_key,
                        overridden_setting.override_lifetime,
                    )
                },
            )),
        }
    }
}

fn database_reading(
    database_evidence: &DatabaseEvidence,
    reference_moment: Timestamp,
) -> DatabaseReading {
    match database_evidence {
        DatabaseEvidence::BuiltAt { built_at } => DatabaseReading::Built(DatabaseBuild {
            built_at: SystemTime::from(*built_at),
            age: match database_condition(database_evidence, reference_moment) {
                CheckedCondition::ConditionMet => DatabaseAge::Fresh,
                CheckedCondition::ReviewSuggested => DatabaseAge::Aging,
                CheckedCondition::ConditionFailed
                | CheckedCondition::SetupSuggested
                | CheckedCondition::EvidenceUnknown
                | CheckedCondition::PrerequisiteMissing => DatabaseAge::Stale,
            },
        }),
        DatabaseEvidence::DatabaseMissing => DatabaseReading::Missing,
        DatabaseEvidence::AgeUndetermined | DatabaseEvidence::InspectionInterrupted => {
            DatabaseReading::AgeUndetermined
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

pub fn published_evidence(
    protection_evidence: &ProtectionEvidence,
    gathered_at: Timestamp,
) -> PublishedEvidence {
    PublishedEvidence {
        daemon_state: DaemonState::from(&protection_evidence.daemon_evidence),
        on_access_state: OnAccessState::from(
            protection_evidence.on_access_evidence.on_access_scanner,
        ),
        reductions: ReductionsReading::from(&protection_evidence.runtime_reductions),
        database: database_reading(
            &protection_evidence.signature_evidence.database_evidence,
            gathered_at,
        ),
        updater_state: updater_state(&protection_evidence.signature_evidence.updater_evidence),
    }
}

impl From<ManualScanProgress> for ManualScan {
    fn from(manual_scan_progress: ManualScanProgress) -> Self {
        let idle_scan = Self {
            phase: ManualScanPhase::Idle,
            inspected_files: FileCount::default(),
            planned_files: FileCount::default(),
            threats: ThreatCount::default(),
        };
        match manual_scan_progress {
            ManualScanProgress::ManualScanIdle => idle_scan,
            ManualScanProgress::PreparingScan => Self {
                phase: ManualScanPhase::Preparing,
                ..idle_scan
            },
            ManualScanProgress::FindingFiles { found_file_count } => Self {
                phase: ManualScanPhase::FindingFiles,
                planned_files: FileCount::from(found_file_count),
                ..idle_scan
            },
            ManualScanProgress::ScanningFiles {
                inspected_file_count,
                planned_file_count,
                threat_count,
            } => Self {
                phase: ManualScanPhase::Scanning,
                inspected_files: FileCount::from(inspected_file_count),
                planned_files: FileCount::from(planned_file_count),
                threats: ThreatCount::from(threat_count),
            },
        }
    }
}

impl From<UnitActivity> for ScheduledScan {
    fn from(scheduled_scan_activity: UnitActivity) -> Self {
        match scheduled_scan_activity {
            UnitActivity::UnitActive => Self::Running,
            UnitActivity::UnitInactive => Self::Inactive,
        }
    }
}

#[cfg(test)]
mod protection_status_mapping_tests {
    use std::path::PathBuf;

    use jiff::SignedDuration;

    use super::*;
    use crate::{
        host_services::{
            detection_journal::detection_history_store::{DetectionSources, DetectionState},
            protection_evidence::{
                host_protection_evidence::{
                    OverriddenSetting, OverridesChangeTime, OverridesReadFailure,
                    ReducedSetting as EvidenceReducedSetting, SignatureEvidence, UpdaterUnitResult,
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
        let evidence = published_evidence(&healthy_evidence(), REFERENCE_MOMENT);
        assert_eq!(evidence.daemon_state, DaemonState::Answering);
        assert_eq!(evidence.on_access_state, OnAccessState::Monitoring);
        assert_eq!(
            evidence.reductions,
            ReductionsReading::Read(ProtectionReductions::default())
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
            OnAccessState::UnitStateUnknown
        );
    }

    #[test]
    fn reductions_keep_their_expiry() {
        let expires_at = REFERENCE_MOMENT + SignedDuration::from_hours(1);
        assert_eq!(
            ReductionsReading::from(&RuntimeReductions::SettingsReduced {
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
            ReductionsReading::Read(ProtectionReductions {
                permanent: vec![SettingKey::from("MaxThreads".to_owned())],
                expiring: vec![ExpiringReduction {
                    setting: SettingKey::from("OnAccessPrevention".to_owned()),
                    restored_at: SystemTime::from(expires_at),
                }],
            })
        );
    }

    #[test]
    fn overrides_against_an_unreadable_base_still_count_as_reductions() {
        assert_eq!(
            ReductionsReading::from(&RuntimeReductions::BaseConfigUnreadable {
                change_time: OverridesChangeTime::ChangeTimeUnknown,
                overridden_settings: vec![OverriddenSetting {
                    setting_key: "OnAccessPrevention".to_owned(),
                    changed_value: "no".to_owned(),
                    override_lifetime: OverrideLifetime::Permanent,
                }],
            }),
            ReductionsReading::Read(ProtectionReductions {
                permanent: vec![SettingKey::from("OnAccessPrevention".to_owned())],
                expiring: Vec::new(),
            })
        );
        assert_eq!(
            ReductionsReading::from(&RuntimeReductions::OverridesUnreadable(
                OverridesReadFailure::ReadingTaskInterrupted
            )),
            ReductionsReading::OverridesUnreadable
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

    fn published_database(signature_evidence: &SignatureEvidence) -> DatabaseReading {
        database_reading(&signature_evidence.database_evidence, REFERENCE_MOMENT)
    }

    #[test]
    fn database_age_follows_the_freshness_limits() {
        assert_eq!(
            published_database(&database_built_hours_ago(5)),
            DatabaseReading::Built(DatabaseBuild {
                built_at: SystemTime::from(REFERENCE_MOMENT - SignedDuration::from_hours(5)),
                age: DatabaseAge::Fresh,
            })
        );
        assert!(matches!(
            published_database(&database_built_hours_ago(5 * 24)),
            DatabaseReading::Built(DatabaseBuild {
                age: DatabaseAge::Aging,
                ..
            })
        ));
        assert!(matches!(
            published_database(&database_built_hours_ago(9 * 24)),
            DatabaseReading::Built(DatabaseBuild {
                age: DatabaseAge::Stale,
                ..
            })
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
        assert_eq!(
            published_database(&SignatureEvidence {
                database_evidence: DatabaseEvidence::DatabaseMissing,
                ..healthy_evidence().signature_evidence
            }),
            DatabaseReading::Missing
        );
    }

    #[test]
    fn a_running_manual_scan_carries_its_counts() {
        assert_eq!(
            ManualScan::from(ManualScanProgress::ScanningFiles {
                inspected_file_count: 3,
                planned_file_count: 9,
                threat_count: 1,
            }),
            ManualScan {
                phase: ManualScanPhase::Scanning,
                inspected_files: FileCount::from(3),
                planned_files: FileCount::from(9),
                threats: ThreatCount::from(1),
            }
        );
        assert_eq!(
            ScheduledScan::from(UnitActivity::UnitActive),
            ScheduledScan::Running
        );
    }

    #[test]
    fn an_open_detection_travels_with_its_bytes_and_moment() {
        let stored_detection = StoredDetection {
            detection_id: 1,
            file_path: PathBuf::from("/home/user/eicar.com"),
            signature_name: "Eicar-Signature".to_owned(),
            detection_sources: DetectionSources::OnAccessOnly,
            first_seen: Timestamp::constant(1_794_100_000, 0),
            last_seen: Timestamp::constant(1_794_200_000, 0),
            sighting_count: 1,
            detection_state: DetectionState::Open,
        };
        let open_detection = OpenDetection::from(&stored_detection);
        assert_eq!(open_detection.signature.to_string(), "Eicar-Signature");
        assert_eq!(
            open_detection.last_seen,
            SystemTime::from(Timestamp::constant(1_794_200_000, 0))
        );
        assert_eq!(
            PathBuf::from(open_detection.file),
            PathBuf::from("/home/user/eicar.com")
        );
    }
}
