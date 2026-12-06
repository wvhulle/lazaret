use crate::{
    host_services::{
        activity_history::activity_history_database::ActivityHistoryFailure,
        lazaret_database::database_migration_runner::DatabaseMigrationFailure,
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub fn describe_migration_failure(
    message_catalog: &MessageCatalog,
    migration_failure: &DatabaseMigrationFailure,
) -> String {
    match migration_failure {
        DatabaseMigrationFailure::DatabaseFromNewerRelease { unknown_version } => {
            translated_messages::widgets::database_newer_migration(message_catalog, unknown_version)
        }
        DatabaseMigrationFailure::UnrecognisedSchemaVersion { found_version } => {
            translated_messages::widgets::database_layout_unrecognised(
                message_catalog,
                found_version,
            )
        }
        DatabaseMigrationFailure::MigrationRunFailed(migration_failure) => {
            translated_messages::widgets::database_migrations_failed(
                message_catalog,
                migration_failure,
            )
        }
        DatabaseMigrationFailure::VersionCheckFailed(database_failure) => {
            translated_messages::widgets::version_check_failed(message_catalog, database_failure)
        }
    }
}

pub fn describe_history_failure(
    message_catalog: &MessageCatalog,
    history_failure: &ActivityHistoryFailure,
) -> String {
    match history_failure {
        ActivityHistoryFailure::HistorySchemaUnusable(migration_failure) => {
            describe_migration_failure(message_catalog, migration_failure)
        }
        ActivityHistoryFailure::DatabaseFailed(_)
        | ActivityHistoryFailure::DatabaseOpeningFailed(_)
        | ActivityHistoryFailure::HistoryFileUnavailable(_)
        | ActivityHistoryFailure::HistoryFileCheckInterrupted(_)
        | ActivityHistoryFailure::DetectedFileCheckInterrupted(_)
        | ActivityHistoryFailure::DatabasePathNotUtf8
        | ActivityHistoryFailure::StoredStatusUnknown
        | ActivityHistoryFailure::StoredOriginUnknown
        | ActivityHistoryFailure::StoredScanDetailsInconsistent
        | ActivityHistoryFailure::StoredDetectionUnreadable
        | ActivityHistoryFailure::StoredSubmissionUnreadable
        | ActivityHistoryFailure::StoredTimeInvalid(_)
        | ActivityHistoryFailure::HistoryLockUnavailable(_)
        | ActivityHistoryFailure::TrustEntryRefused(_)
        | ActivityHistoryFailure::ContentSizeUnstorable
        | ActivityHistoryFailure::StoredTrustUnreadable => history_failure.to_string(),
    }
}

#[cfg(test)]
mod database_migration_failure_text_tests {
    use super::*;

    #[test]
    fn a_newer_database_names_the_unknown_migration() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let newer_database = DatabaseMigrationFailure::DatabaseFromNewerRelease {
            unknown_version: "20991231235959".to_owned(),
        };
        let history_text = describe_history_failure(
            message_catalog,
            &ActivityHistoryFailure::HistorySchemaUnusable(newer_database),
        );
        assert!(history_text.contains("20991231235959"));
    }
}
