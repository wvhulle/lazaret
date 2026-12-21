mod live_tuning_interface;
mod system_scans;
mod trust_and_allowlists;

use std::time::Duration;

use clap::ValueEnum;

use crate::vm_journeys::harness::session_widgets::SessionWidgets;

const SHORT_WAIT: Duration = Duration::from_secs(60);
const LONG_WAIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum AdministratorStep {
    CheckAllowlistsForAllUsers,
    ReportIgnoredDetectionAgain,
    QuarantineInvoiceInDocuments,
    AskToTrustInvoiceForAllUsers,
    CheckInvoiceTrustedForAllUsers,
    StopTrustingInvoiceForAllUsers,
    QuarantinePayrollInDocuments,
    PromotePayrollTrustToAllUsers,
    RunSystemScanNow,
    CheckFoundMalwareIsNotAFailure,
    CheckScanDetectionAlert,
    CheckScheduleLockedBySystemTimer,
    CheckSignatureSourcesPage,
    CheckEngineSettingsSources,
    CopyDisallowedSettingLine,
    ConfirmMaxThreadsChange,
    CancelSecondMaxThreadsChange,
    RevertMaxThreadsInRow,
    CheckMaxThreadsFromSystem,
}

pub fn run_administrator_step(administrator_step: AdministratorStep) {
    let session_widgets = SessionWidgets::connect();
    let step_action = match administrator_step {
        AdministratorStep::CheckAllowlistsForAllUsers => {
            trust_and_allowlists::check_allowlists_for_all_users
        }
        AdministratorStep::ReportIgnoredDetectionAgain => {
            trust_and_allowlists::report_ignored_detection_again
        }
        AdministratorStep::QuarantineInvoiceInDocuments => {
            trust_and_allowlists::quarantine_invoice_in_documents
        }
        AdministratorStep::AskToTrustInvoiceForAllUsers => {
            trust_and_allowlists::ask_to_trust_invoice_for_all_users
        }
        AdministratorStep::CheckInvoiceTrustedForAllUsers => {
            trust_and_allowlists::check_invoice_trusted_for_all_users
        }
        AdministratorStep::StopTrustingInvoiceForAllUsers => {
            trust_and_allowlists::stop_trusting_invoice_for_all_users
        }
        AdministratorStep::QuarantinePayrollInDocuments => {
            trust_and_allowlists::quarantine_payroll_in_documents
        }
        AdministratorStep::PromotePayrollTrustToAllUsers => {
            trust_and_allowlists::promote_payroll_trust_to_all_users
        }
        AdministratorStep::RunSystemScanNow => system_scans::run_system_scan_now,
        AdministratorStep::CheckFoundMalwareIsNotAFailure => {
            system_scans::check_found_malware_is_not_a_failure
        }
        AdministratorStep::CheckScanDetectionAlert => system_scans::check_scan_detection_alert,
        AdministratorStep::CheckScheduleLockedBySystemTimer => {
            system_scans::check_schedule_locked_by_system_timer
        }
        AdministratorStep::CheckSignatureSourcesPage => system_scans::check_signature_sources_page,
        AdministratorStep::CheckEngineSettingsSources => {
            live_tuning_interface::check_engine_settings_sources
        }
        AdministratorStep::CopyDisallowedSettingLine => {
            live_tuning_interface::copy_disallowed_setting_line
        }
        AdministratorStep::ConfirmMaxThreadsChange => {
            live_tuning_interface::confirm_max_threads_change
        }
        AdministratorStep::CancelSecondMaxThreadsChange => {
            live_tuning_interface::cancel_second_max_threads_change
        }
        AdministratorStep::RevertMaxThreadsInRow => {
            live_tuning_interface::revert_max_threads_in_row
        }
        AdministratorStep::CheckMaxThreadsFromSystem => {
            live_tuning_interface::check_max_threads_from_system
        }
    };
    step_action(&session_widgets);
}
