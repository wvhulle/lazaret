use clamav_admin_proxy::{AdminCallFailure, AdminRequestError};

use crate::{
    host_services::clamav_scanner::scanner_output_parser::sanitize_scanner_line,
    translated_messages, translated_messages::MessageCatalog,
};

fn admin_refusal_reason(
    message_catalog: &MessageCatalog,
    service_refusal: &AdminRequestError,
) -> String {
    match service_refusal {
        AdminRequestError::ZBus(bus_error) => sanitize_scanner_line(&bus_error.to_string()),
        AdminRequestError::NoChangesGiven => {
            translated_messages::host::admin_refusal_no_changes(message_catalog)
        }
        AdminRequestError::SettingNotTunable => {
            translated_messages::host::admin_refusal_setting_not_tunable(message_catalog)
        }
        AdminRequestError::SettingNotAllowlisted => {
            translated_messages::host::admin_refusal_setting_not_allowlisted(message_catalog)
        }
        AdminRequestError::SettingValueInvalid => {
            translated_messages::host::admin_refusal_setting_value_invalid(message_catalog)
        }
        AdminRequestError::FileHashInvalid => {
            translated_messages::host::admin_refusal_file_hash_invalid(message_catalog)
        }
        AdminRequestError::FileEmpty => {
            translated_messages::host::admin_refusal_file_empty(message_catalog)
        }
        AdminRequestError::SignatureNameInvalid => {
            translated_messages::host::admin_refusal_signature_name_invalid(message_catalog)
        }
        AdminRequestError::SignatureIsHeuristic => {
            translated_messages::host::admin_refusal_signature_heuristic(message_catalog)
        }
        AdminRequestError::CallerUnidentified => {
            translated_messages::host::admin_refusal_caller_unidentified(message_catalog)
        }
        AdminRequestError::AuthorizationRefused => {
            translated_messages::host::admin_refusal_authorization_refused(message_catalog)
        }
        AdminRequestError::AuthorizationDismissed => {
            translated_messages::host::admin_refusal_authorization_dismissed(message_catalog)
        }
        AdminRequestError::PolkitUnavailable => {
            translated_messages::host::admin_refusal_polkit_unavailable(message_catalog)
        }
        AdminRequestError::ConfigurationUnreadable => {
            translated_messages::host::admin_refusal_configuration_unreadable(message_catalog)
        }
        AdminRequestError::ConfigurationUnwritable => {
            translated_messages::host::admin_refusal_configuration_unwritable(message_catalog)
        }
        AdminRequestError::ConfigurationFilesUnavailable => {
            translated_messages::host::admin_refusal_configuration_files_unavailable(
                message_catalog,
            )
        }
        AdminRequestError::RollbackFailed => {
            translated_messages::host::admin_refusal_rollback_failed(message_catalog)
        }
        AdminRequestError::TrustListUnavailable => {
            translated_messages::host::admin_refusal_trust_list_unavailable(message_catalog)
        }
    }
}

pub fn admin_failure_reason(
    message_catalog: &MessageCatalog,
    call_failure: &AdminCallFailure,
) -> String {
    match call_failure {
        AdminCallFailure::AdminServiceUnavailable => {
            translated_messages::host::admin_service_missing(message_catalog)
        }
        AdminCallFailure::AdminServiceIncompatible(_) => {
            translated_messages::host::admin_service_incompatible(message_catalog)
        }
        AdminCallFailure::AdminServiceRefused(service_refusal) => {
            admin_refusal_reason(message_catalog, service_refusal)
        }
        AdminCallFailure::BusCallFailed(bus_error) => sanitize_scanner_line(&bus_error.to_string()),
    }
}

#[cfg(test)]
mod admin_failure_reasons_tests {
    use super::*;

    #[test]
    fn a_dismissed_prompt_reads_differently_from_a_refusal() {
        let message_catalog = &crate::translated_messages::english_catalog();
        assert_ne!(
            admin_failure_reason(
                message_catalog,
                &AdminCallFailure::AdminServiceRefused(AdminRequestError::AuthorizationDismissed)
            ),
            admin_failure_reason(
                message_catalog,
                &AdminCallFailure::AdminServiceRefused(AdminRequestError::AuthorizationRefused)
            )
        );
    }
}
