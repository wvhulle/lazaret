use clamav_admin_proxy::AdminRequestError;
use clamd_configuration::trust_entry_names::TrustEntryRefusal;

use crate::{
    detection_trust_files::TrustRefusal,
    settings_application::{ApplicationFailure, ChangeRefusal},
};

pub fn refusal_of_application(application_failure: &ApplicationFailure) -> AdminRequestError {
    eprintln!("{application_failure}");
    match application_failure {
        ApplicationFailure::ChangeRefused(ChangeRefusal::NoChanges) => {
            AdminRequestError::NoChangesGiven
        }
        ApplicationFailure::ChangeRefused(ChangeRefusal::NotAllowlisted { .. }) => {
            AdminRequestError::SettingNotAllowlisted
        }
        ApplicationFailure::FilesUnavailable(_) => AdminRequestError::ConfigurationFilesUnavailable,
        ApplicationFailure::OverridesUnreadable(_) => AdminRequestError::ConfigurationUnreadable,
        ApplicationFailure::OverridesUnwritable(_) => AdminRequestError::ConfigurationUnwritable,
        ApplicationFailure::RollbackNotReady { .. } => AdminRequestError::RollbackFailed,
    }
}

pub fn refusal_of_trust(trust_refusal: &TrustRefusal) -> AdminRequestError {
    eprintln!("{trust_refusal}");
    match trust_refusal {
        TrustRefusal::EntryRefused(TrustEntryRefusal::HashMalformed) => {
            AdminRequestError::FileHashInvalid
        }
        TrustRefusal::EntryRefused(TrustEntryRefusal::SignatureNameMalformed) => {
            AdminRequestError::SignatureNameInvalid
        }
        TrustRefusal::EntryRefused(TrustEntryRefusal::HeuristicSignature(_)) => {
            AdminRequestError::SignatureIsHeuristic
        }
        TrustRefusal::EmptyFile => AdminRequestError::FileEmpty,
        TrustRefusal::FilesUnavailable(_) => AdminRequestError::TrustListUnavailable,
    }
}
