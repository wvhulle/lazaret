use crate::{
    host_services::{
        clamav_scanner::scanner_output_parser::sanitize_scanner_line,
        protection_evidence::host_protection_evidence::{ScanServiceEvidence, ScanUnitResult},
        systemd_bus::host_systemd_units::{
            ServiceFailureKind, SystemdBusFailure, UnitStartOutcome,
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

const fn scan_was_stopped(
    start_outcome: &UnitStartOutcome,
    scan_service: &ScanServiceEvidence,
) -> bool {
    matches!(start_outcome, UnitStartOutcome::JobEnded { .. })
        && matches!(
            scan_service,
            ScanServiceEvidence::ServiceConfigured {
                last_result: ScanUnitResult::ServiceFailed {
                    failure_kind: ServiceFailureKind::KilledBySignal
                },
                ..
            }
        )
}

pub fn scan_found_threats(
    start_outcome: &UnitStartOutcome,
    scan_service: &ScanServiceEvidence,
) -> bool {
    matches!(start_outcome, UnitStartOutcome::JobEnded { .. })
        && matches!(
            scan_service,
            ScanServiceEvidence::ServiceConfigured {
                last_result: ScanUnitResult::ThreatsFound,
                ..
            }
        )
}

fn systemd_failure_text(
    message_catalog: &MessageCatalog,
    bus_failure: &SystemdBusFailure,
) -> String {
    match bus_failure {
        SystemdBusFailure::BusCallFailed(bus_error) => translated_messages::scans::bus_call_failed(
            message_catalog,
            sanitize_scanner_line(&bus_error.to_string()),
        ),
        SystemdBusFailure::UnrecognizedLoadState => {
            translated_messages::scans::unrecognized_load_state(message_catalog)
        }
    }
}

pub fn unit_stop_toast_text(
    message_catalog: &MessageCatalog,
    stop_outcome: &UnitStartOutcome,
) -> Option<String> {
    match stop_outcome {
        UnitStartOutcome::UnitFinished => None,
        UnitStartOutcome::AuthorizationRefused => Some(
            translated_messages::scans::stop_authorization_refused(message_catalog),
        ),
        UnitStartOutcome::BusFailure(bus_failure) => {
            Some(translated_messages::scans::not_stopped_error(
                message_catalog,
                systemd_failure_text(message_catalog, bus_failure),
            ))
        }
        UnitStartOutcome::JobEnded { job_result } => {
            Some(translated_messages::scans::not_stopped_error(
                message_catalog,
                sanitize_scanner_line(job_result),
            ))
        }
    }
}

pub fn unit_run_toast_text(
    message_catalog: &MessageCatalog,
    start_outcome: &UnitStartOutcome,
    scan_service: &ScanServiceEvidence,
) -> String {
    if scan_found_threats(start_outcome, scan_service) {
        return translated_messages::scans::found_malware(message_catalog);
    }
    if scan_was_stopped(start_outcome, scan_service) {
        return translated_messages::scans::scan_stopped(message_catalog);
    }
    match start_outcome {
        UnitStartOutcome::UnitFinished => {
            translated_messages::scans::unit_finished(message_catalog)
        }
        UnitStartOutcome::JobEnded { job_result } => {
            translated_messages::scans::not_finish_cleanly_result(
                message_catalog,
                sanitize_scanner_line(job_result),
            )
        }
        UnitStartOutcome::AuthorizationRefused => {
            translated_messages::scans::authorization_refused(message_catalog)
        }
        UnitStartOutcome::BusFailure(bus_failure) => translated_messages::scans::not_started_error(
            message_catalog,
            systemd_failure_text(message_catalog, bus_failure),
        ),
    }
}

#[cfg(test)]
mod system_scan_toast_text_tests {
    use super::*;
    use crate::host_services::{
        protection_evidence::host_protection_evidence::scan_service_evidence,
        systemd_bus::host_systemd_units::{
            ServiceLastResult, ServiceRunState, ServiceUnitSnapshot, UnitActivity,
        },
    };

    fn loaded_scan_service(exit_status: i32) -> ScanServiceEvidence {
        scan_service_evidence(ServiceUnitSnapshot::LoadedService {
            run_state: ServiceRunState::ServiceIdle,
            unit_activity: UnitActivity::UnitInactive,
            last_result: ServiceLastResult::ExitedWithStatus { exit_status },
            program_arguments: Vec::new(),
        })
    }

    #[test]
    fn finding_malware_is_not_reported_as_a_failed_scan() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let failed_job = UnitStartOutcome::JobEnded {
            job_result: "failed".to_owned(),
        };
        assert_eq!(
            unit_run_toast_text(message_catalog, &failed_job, &loaded_scan_service(1)),
            "The scan found malware"
        );
        assert!(
            unit_run_toast_text(message_catalog, &failed_job, &loaded_scan_service(2))
                .contains("did not finish cleanly")
        );
    }

    #[test]
    fn a_refused_stop_is_not_reported_as_a_failed_start() {
        let message_catalog = &crate::translated_messages::english_catalog();
        assert_eq!(
            unit_stop_toast_text(message_catalog, &UnitStartOutcome::UnitFinished),
            None
        );
        assert_eq!(
            unit_stop_toast_text(message_catalog, &UnitStartOutcome::AuthorizationRefused)
                .as_deref(),
            Some("Stopping the scan needs administrator authorization")
        );
        assert!(
            unit_stop_toast_text(
                message_catalog,
                &UnitStartOutcome::BusFailure(SystemdBusFailure::UnrecognizedLoadState)
            )
            .is_some_and(|stop_text| stop_text.starts_with("The scan could not be stopped"))
        );
    }

    #[test]
    fn a_scan_killed_by_a_signal_is_reported_as_stopped() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let failed_job = UnitStartOutcome::JobEnded {
            job_result: "failed".to_owned(),
        };
        let killed_service = scan_service_evidence(ServiceUnitSnapshot::LoadedService {
            run_state: ServiceRunState::ServiceIdle,
            unit_activity: UnitActivity::UnitInactive,
            last_result: ServiceLastResult::FailedWithResult {
                failure_kind: ServiceFailureKind::KilledBySignal,
            },
            program_arguments: Vec::new(),
        });
        assert_eq!(
            unit_run_toast_text(message_catalog, &failed_job, &killed_service),
            "The scan was stopped"
        );
    }

    #[test]
    fn an_unreadable_scan_service_never_claims_malware_was_found() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let failed_job = UnitStartOutcome::JobEnded {
            job_result: "failed".to_owned(),
        };
        assert!(
            unit_run_toast_text(
                message_catalog,
                &failed_job,
                &scan_service_evidence(ServiceUnitSnapshot::SystemdUnreachable(
                    SystemdBusFailure::UnrecognizedLoadState
                ))
            )
            .contains("did not finish cleanly")
        );
        assert_eq!(
            unit_run_toast_text(
                message_catalog,
                &UnitStartOutcome::BusFailure(SystemdBusFailure::UnrecognizedLoadState),
                &ScanServiceEvidence::ServiceMissing
            ),
            "The scan could not be started: systemd reported a unit state Lazaret does not \
             recognize"
        );
    }
}
