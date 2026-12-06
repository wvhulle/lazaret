use std::collections::{BTreeMap, BTreeSet};

use clamd_configuration::trust_entry_names::{validated_sha256, validated_signature_name};
use diesel::{
    dsl::{exists, not},
    prelude::*,
};
use jiff::Timestamp;

use crate::host_services::{
    activity_history::activity_history_database::{ActivityHistory, ActivityHistoryFailure},
    lazaret_database::database_schema::{
        file_contents, ignored_signatures, quarantine, trusted_contents,
    },
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserTrustList {
    pub trusted_content_sizes: BTreeMap<String, u64>,
    pub ignored_signatures: BTreeSet<String>,
}

impl UserTrustList {
    pub fn is_empty(&self) -> bool {
        self.trusted_content_sizes.is_empty() && self.ignored_signatures.is_empty()
    }

    pub fn trusts_content(&self, sha256_hex: &str) -> bool {
        self.trusted_content_sizes
            .contains_key(&sha256_hex.to_ascii_lowercase())
    }

    pub fn trusts_content_of_size(&self, byte_size: u64) -> bool {
        self.trusted_content_sizes
            .values()
            .any(|trusted_size| *trusted_size == byte_size)
    }

    pub fn ignores_signature(&self, signature_name: &str) -> bool {
        validated_signature_name(signature_name)
            .is_ok_and(|normalised_name| self.ignored_signatures.contains(&normalised_name))
    }
}

impl ActivityHistory {
    pub async fn trust_content_for_user(
        &self,
        sha256_hex: &str,
        byte_size: u64,
    ) -> Result<(), ActivityHistoryFailure> {
        let trusted_sha256 = validated_sha256(sha256_hex)?;
        let byte_size = i64::try_from(byte_size)
            .map_err(|_oversized| ActivityHistoryFailure::ContentSizeUnstorable)?;
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    diesel::insert_or_ignore_into(file_contents::table)
                        .values((
                            file_contents::content_sha256.eq(&trusted_sha256),
                            file_contents::byte_size.eq(byte_size),
                        ))
                        .execute(transaction_connection)?;
                    diesel::insert_or_ignore_into(trusted_contents::table)
                        .values((
                            trusted_contents::content_sha256.eq(&trusted_sha256),
                            trusted_contents::trusted_at_unix.eq(Timestamp::now().as_second()),
                        ))
                        .execute(transaction_connection)?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn forget_content_for_user(
        &self,
        sha256_hex: &str,
    ) -> Result<(), ActivityHistoryFailure> {
        let forgotten_sha256 = validated_sha256(sha256_hex)?;
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    diesel::delete(trusted_contents::table.find(&forgotten_sha256))
                        .execute(transaction_connection)?;
                    diesel::delete(
                        file_contents::table
                            .find(&forgotten_sha256)
                            .filter(not(exists(
                                quarantine::table
                                    .filter(quarantine::content_sha256.eq(&forgotten_sha256)),
                            )))
                            .filter(not(exists(trusted_contents::table.find(&forgotten_sha256)))),
                    )
                    .execute(transaction_connection)?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn ignore_signature_for_user(
        &self,
        signature_name: &str,
    ) -> Result<(), ActivityHistoryFailure> {
        let ignored_name = validated_signature_name(signature_name)?;
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                diesel::insert_or_ignore_into(ignored_signatures::table)
                    .values((
                        ignored_signatures::signature_name.eq(&ignored_name),
                        ignored_signatures::ignored_at_unix.eq(Timestamp::now().as_second()),
                    ))
                    .execute(sqlite_connection)?;
                Ok(())
            })
            .await
    }

    pub async fn stop_ignoring_signature_for_user(
        &self,
        signature_name: &str,
    ) -> Result<(), ActivityHistoryFailure> {
        let reported_name = validated_signature_name(signature_name)?;
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                diesel::delete(ignored_signatures::table.find(&reported_name))
                    .execute(sqlite_connection)?;
                Ok(())
            })
            .await
    }

    pub async fn load_user_trust(&self) -> Result<UserTrustList, ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                let trusted_content_sizes = trusted_contents::table
                    .inner_join(file_contents::table)
                    .select((trusted_contents::content_sha256, file_contents::byte_size))
                    .load::<(String, i64)>(sqlite_connection)?
                    .into_iter()
                    .map(|(content_sha256, stored_size)| {
                        u64::try_from(stored_size)
                            .map(|byte_size| (content_sha256, byte_size))
                            .map_err(|_negative_size| ActivityHistoryFailure::StoredTrustUnreadable)
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                let ignored_signatures = ignored_signatures::table
                    .select(ignored_signatures::signature_name)
                    .load::<String>(sqlite_connection)?
                    .into_iter()
                    .collect::<BTreeSet<_>>();
                Ok(UserTrustList {
                    trusted_content_sizes,
                    ignored_signatures,
                })
            })
            .await
    }
}

#[cfg(test)]
mod user_trust_store_tests {
    use diesel::connection::SimpleConnection;

    use super::*;

    const EICAR_SHA256: &str = "275a021bbfb6489e54d471899f7db9d1663fc695ec2fe2a2c4538aabf651fd0f";

    fn temporary_history(temporary_root: &tempfile::TempDir) -> ActivityHistory {
        ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"))
    }

    #[tokio::test]
    async fn trusted_contents_and_ignored_signatures_round_trip() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let activity_history = temporary_history(&temporary_root);
        activity_history
            .trust_content_for_user(&EICAR_SHA256.to_ascii_uppercase(), 68)
            .await
            .expect("trusted");
        activity_history
            .trust_content_for_user(EICAR_SHA256, 68)
            .await
            .expect("trusted twice");
        activity_history
            .ignore_signature_for_user("Sanesecurity.Foo.UNOFFICIAL")
            .await
            .expect("ignored");
        let user_trust = activity_history.load_user_trust().await.expect("loaded");
        assert_eq!(
            user_trust.trusted_content_sizes,
            BTreeMap::from([(EICAR_SHA256.to_owned(), 68)])
        );
        assert!(user_trust.trusts_content(&EICAR_SHA256.to_ascii_uppercase()));
        assert!(user_trust.trusts_content_of_size(68));
        assert!(user_trust.ignores_signature("Sanesecurity.Foo"));
        assert!(user_trust.ignores_signature("Sanesecurity.Foo.UNOFFICIAL"));
        activity_history
            .forget_content_for_user(EICAR_SHA256)
            .await
            .expect("forgotten");
        activity_history
            .stop_ignoring_signature_for_user("Sanesecurity.Foo")
            .await
            .expect("reported again");
        assert!(
            activity_history
                .load_user_trust()
                .await
                .expect("loaded")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn heuristics_and_malformed_entries_are_refused() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let activity_history = temporary_history(&temporary_root);
        assert!(matches!(
            activity_history
                .ignore_signature_for_user("Heuristics.Encrypted.Zip")
                .await,
            Err(ActivityHistoryFailure::TrustEntryRefused(_))
        ));
        assert!(matches!(
            activity_history.trust_content_for_user("abc", 3).await,
            Err(ActivityHistoryFailure::TrustEntryRefused(_))
        ));
    }

    #[test]
    fn the_schema_refuses_ignored_signatures_that_cannot_exist() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        tokio::runtime::Runtime::new()
            .expect("runtime")
            .block_on(temporary_history(&temporary_root).load_user_trust())
            .expect("migrated");
        let mut checked_connection =
            SqliteConnection::establish(database_path.to_str().expect("utf-8 path"))
                .expect("sqlite");
        checked_connection
            .batch_execute("PRAGMA foreign_keys = ON")
            .expect("foreign keys");
        [
            "INSERT INTO ignored_signatures VALUES ('Heuristics.Encrypted.Zip', 0)",
            "INSERT INTO ignored_signatures VALUES ('Foo.UNOFFICIAL', 0)",
            "INSERT INTO ignored_signatures VALUES ('a b', 0)",
            "INSERT INTO trusted_contents VALUES ('00', 0)",
        ]
        .into_iter()
        .for_each(|invalid_insert| {
            assert!(
                checked_connection.batch_execute(invalid_insert).is_err(),
                "{invalid_insert}"
            );
        });
    }
}
