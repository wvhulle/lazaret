use diesel::{
    connection::SimpleConnection,
    migration::{MigrationSource, MigrationVersion},
    prelude::*,
    sql_query,
    sql_types::Integer,
    sqlite::{Sqlite, SqliteConnection},
};
use diesel_migrations::MigrationHarness;

diesel::table! {
    __diesel_schema_migrations (version) {
        version -> Text,
    }
}

pub const DIESEL_MANAGED_USER_VERSION: i32 = 1000;
const NUMBERED_MIGRATION_ERA_COUNT: i32 = 2;

pub type MigrationToolFailure = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum DatabaseMigrationFailure {
    #[error(
        "the database was migrated by a newer Lazaret, which applied migration {unknown_version} \
         that this Lazaret doesn't know"
    )]
    DatabaseFromNewerRelease { unknown_version: String },
    #[error("the database has schema version {found_version}, which no Lazaret release wrote")]
    UnrecognisedSchemaVersion { found_version: i32 },
    #[error("the database migrations failed: {0}")]
    MigrationRunFailed(MigrationToolFailure),
    #[error("the database schema version could not be checked: {0}")]
    VersionCheckFailed(#[from] diesel::result::Error),
}

#[derive(QueryableByName)]
struct StoredUserVersion {
    #[diesel(sql_type = Integer)]
    user_version: i32,
}

fn stored_user_version(sqlite_connection: &mut SqliteConnection) -> QueryResult<i32> {
    sql_query("PRAGMA user_version")
        .get_result::<StoredUserVersion>(sqlite_connection)
        .map(|stored_row| stored_row.user_version)
}

fn ordered_migration_versions(
    migration_source: &impl MigrationSource<Sqlite>,
) -> Result<Vec<MigrationVersion<'static>>, DatabaseMigrationFailure> {
    let mut known_versions = migration_source
        .migrations()
        .map_err(DatabaseMigrationFailure::MigrationRunFailed)?
        .iter()
        .map(|known_migration| known_migration.name().version().as_owned())
        .collect::<Vec<_>>();
    known_versions.sort();
    Ok(known_versions)
}

fn adopt_numbered_migration_history(
    sqlite_connection: &mut SqliteConnection,
    known_versions: &[MigrationVersion<'static>],
    adopted_count: usize,
) -> Result<(), DatabaseMigrationFailure> {
    sqlite_connection
        .applied_migrations()
        .map_err(DatabaseMigrationFailure::MigrationRunFailed)?;
    let adopted_version_rows = known_versions
        .iter()
        .take(adopted_count)
        .map(|adopted_version| __diesel_schema_migrations::version.eq(adopted_version.to_string()))
        .collect::<Vec<_>>();
    diesel::insert_or_ignore_into(__diesel_schema_migrations::table)
        .values(adopted_version_rows)
        .execute(sqlite_connection)?;
    Ok(())
}

fn refuse_unknown_applied_versions(
    sqlite_connection: &mut SqliteConnection,
    known_versions: &[MigrationVersion<'static>],
) -> Result<(), DatabaseMigrationFailure> {
    let unknown_applied_version = sqlite_connection
        .applied_migrations()
        .map_err(DatabaseMigrationFailure::MigrationRunFailed)?
        .into_iter()
        .find(|applied_version| !known_versions.contains(applied_version));
    match unknown_applied_version {
        Some(unknown_version) => Err(DatabaseMigrationFailure::DatabaseFromNewerRelease {
            unknown_version: unknown_version.to_string(),
        }),
        None => Ok(()),
    }
}

fn migrate_inside_transaction(
    sqlite_connection: &mut SqliteConnection,
    migration_source: impl MigrationSource<Sqlite>,
) -> Result<(), DatabaseMigrationFailure> {
    let known_versions = ordered_migration_versions(&migration_source)?;
    match stored_user_version(sqlite_connection)? {
        0 | DIESEL_MANAGED_USER_VERSION => {}
        numbered_version @ 1..=NUMBERED_MIGRATION_ERA_COUNT => adopt_numbered_migration_history(
            sqlite_connection,
            &known_versions,
            usize::try_from(numbered_version).unwrap_or(usize::MAX),
        )?,
        found_version => {
            return Err(DatabaseMigrationFailure::UnrecognisedSchemaVersion { found_version });
        }
    }
    refuse_unknown_applied_versions(sqlite_connection, &known_versions)?;
    sqlite_connection
        .run_pending_migrations(migration_source)
        .map_err(DatabaseMigrationFailure::MigrationRunFailed)?;
    sqlite_connection.batch_execute(&format!(
        "PRAGMA user_version = {DIESEL_MANAGED_USER_VERSION}"
    ))?;
    Ok(())
}

pub fn apply_pending_migrations(
    sqlite_connection: &mut SqliteConnection,
    migration_source: impl MigrationSource<Sqlite>,
) -> Result<(), DatabaseMigrationFailure> {
    sqlite_connection.immediate_transaction(|transaction_connection| {
        migrate_inside_transaction(transaction_connection, migration_source)
    })
}

#[cfg(test)]
pub fn create_migrated_test_database(
    database_path: &std::path::Path,
    migration_source: impl MigrationSource<Sqlite>,
) {
    std::fs::create_dir_all(database_path.parent().expect("database folder"))
        .expect("database folder");
    let mut test_connection =
        SqliteConnection::establish(database_path.to_str().expect("utf-8 path"))
            .expect("test database");
    apply_pending_migrations(&mut test_connection, migration_source)
        .expect("migrated test database");
}

#[cfg(test)]
mod database_migration_runner_tests {
    use diesel::dsl::count_star;

    use super::*;
    use crate::host_services::lazaret_database::{
        database_schema::ignored_signatures,
        embedded_migration_lists::{
            FAILING_SECOND_STEP_TEST_MIGRATIONS, LAZARET_MIGRATIONS, TWO_STEP_TEST_MIGRATIONS,
        },
    };

    const NUMBERED_BASELINE_SQL: &str =
        include_str!("../../../migrations/2026-11-07-170307_baseline/up.sql");
    const NUMBERED_PER_USER_TRUST_SQL: &str =
        include_str!("../../../migrations/2026-11-08-110436_per_user_trust/up.sql");

    diesel::table! {
        sqlite_schema (schema_object_name) {
            #[sql_name = "type"]
            schema_object_kind -> Text,
            #[sql_name = "name"]
            schema_object_name -> Text,
        }
    }

    diesel::table! {
        second_step_rows (row_text) {
            row_text -> Text,
        }
    }

    fn open_test_connection(database_path: &std::path::Path) -> SqliteConnection {
        let mut test_connection =
            SqliteConnection::establish(database_path.to_str().expect("utf-8 path"))
                .expect("connection");
        test_connection
            .batch_execute("PRAGMA busy_timeout = 30000")
            .expect("busy timeout");
        test_connection
    }

    fn table_exists(test_connection: &mut SqliteConnection, table_name: &str) -> bool {
        diesel::select(diesel::dsl::exists(
            sqlite_schema::table
                .filter(sqlite_schema::schema_object_kind.eq("table"))
                .filter(sqlite_schema::schema_object_name.eq(table_name)),
        ))
        .get_result::<bool>(test_connection)
        .expect("table lookup")
    }

    fn applied_version_texts(test_connection: &mut SqliteConnection) -> Vec<String> {
        let mut version_texts = test_connection
            .applied_migrations()
            .expect("applied migrations")
            .into_iter()
            .map(|applied_version| applied_version.to_string())
            .collect::<Vec<_>>();
        version_texts.sort();
        version_texts
    }

    fn numbered_era_database(database_path: &std::path::Path, reached_version: i32) {
        let mut numbered_connection = open_test_connection(database_path);
        [NUMBERED_BASELINE_SQL, NUMBERED_PER_USER_TRUST_SQL]
            .iter()
            .take(usize::try_from(reached_version).expect("version"))
            .for_each(|numbered_step| {
                numbered_connection
                    .batch_execute(numbered_step)
                    .expect("numbered step");
            });
        numbered_connection
            .batch_execute(&format!("PRAGMA user_version = {reached_version}"))
            .expect("numbered version");
    }

    #[test]
    fn a_fresh_database_reaches_the_latest_version() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let mut test_connection = open_test_connection(&temporary_root.path().join("fresh.db"));
        apply_pending_migrations(&mut test_connection, LAZARET_MIGRATIONS).expect("migrated");
        assert_eq!(
            applied_version_texts(&mut test_connection),
            ["20261107170307", "20261108110436"]
        );
        assert_eq!(
            stored_user_version(&mut test_connection).expect("version"),
            DIESEL_MANAGED_USER_VERSION
        );
        [
            "activity_entries",
            "submissions",
            "trusted_contents",
            "ignored_signatures",
        ]
        .iter()
        .for_each(|table_name| assert!(table_exists(&mut test_connection, table_name)));
    }

    #[test]
    fn reopening_a_current_database_changes_nothing() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("reopened.db");
        let mut first_connection = open_test_connection(&database_path);
        apply_pending_migrations(&mut first_connection, TWO_STEP_TEST_MIGRATIONS)
            .expect("first open");
        diesel::insert_into(second_step_rows::table)
            .values(second_step_rows::row_text.eq("kept"))
            .execute(&mut first_connection)
            .expect("row");
        drop(first_connection);
        let mut second_connection = open_test_connection(&database_path);
        apply_pending_migrations(&mut second_connection, TWO_STEP_TEST_MIGRATIONS)
            .expect("second open");
        let kept_rows = second_step_rows::table
            .select(count_star())
            .get_result::<i64>(&mut second_connection)
            .expect("count");
        assert_eq!(kept_rows, 1);
        assert_eq!(applied_version_texts(&mut second_connection).len(), 2);
    }

    #[test]
    fn a_numbered_era_database_at_the_last_version_is_adopted_without_rerunning() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("numbered.db");
        numbered_era_database(&database_path, 2);
        let mut test_connection = open_test_connection(&database_path);
        diesel::insert_into(ignored_signatures::table)
            .values((
                ignored_signatures::signature_name.eq("Win.Test.Kept"),
                ignored_signatures::ignored_at_unix.eq(7),
            ))
            .execute(&mut test_connection)
            .expect("row");
        apply_pending_migrations(&mut test_connection, LAZARET_MIGRATIONS).expect("adopted");
        assert_eq!(
            applied_version_texts(&mut test_connection),
            ["20261107170307", "20261108110436"]
        );
        assert_eq!(
            stored_user_version(&mut test_connection).expect("version"),
            DIESEL_MANAGED_USER_VERSION
        );
        let kept_signatures = ignored_signatures::table
            .select(count_star())
            .get_result::<i64>(&mut test_connection)
            .expect("count");
        assert_eq!(kept_signatures, 1);
    }

    #[test]
    fn a_numbered_era_database_at_an_earlier_version_gets_only_the_later_steps() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("earlier.db");
        numbered_era_database(&database_path, 1);
        let mut test_connection = open_test_connection(&database_path);
        assert!(!table_exists(&mut test_connection, "trusted_contents"));
        apply_pending_migrations(&mut test_connection, LAZARET_MIGRATIONS).expect("upgraded");
        assert!(table_exists(&mut test_connection, "trusted_contents"));
        assert_eq!(applied_version_texts(&mut test_connection).len(), 2);
    }

    #[test]
    fn a_database_with_an_unknown_numbered_version_is_refused() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let mut test_connection = open_test_connection(&temporary_root.path().join("odd.db"));
        test_connection
            .batch_execute(
                "CREATE TABLE future_rows (row_text TEXT NOT NULL); PRAGMA user_version = 7;",
            )
            .expect("odd schema");
        let migration_failure =
            apply_pending_migrations(&mut test_connection, TWO_STEP_TEST_MIGRATIONS)
                .expect_err("refused");
        assert!(matches!(
            migration_failure,
            DatabaseMigrationFailure::UnrecognisedSchemaVersion { found_version: 7 }
        ));
        assert_eq!(
            stored_user_version(&mut test_connection).expect("version"),
            7
        );
        assert!(!table_exists(&mut test_connection, "first_step_rows"));
    }

    #[test]
    fn a_database_from_a_newer_release_is_refused() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let mut test_connection = open_test_connection(&temporary_root.path().join("newer.db"));
        apply_pending_migrations(&mut test_connection, TWO_STEP_TEST_MIGRATIONS).expect("current");
        diesel::insert_into(__diesel_schema_migrations::table)
            .values(__diesel_schema_migrations::version.eq("20991231235959"))
            .execute(&mut test_connection)
            .expect("future step");
        let migration_failure = apply_pending_migrations(&mut test_connection, LAZARET_MIGRATIONS)
            .expect_err("refused");
        assert!(matches!(
            migration_failure,
            DatabaseMigrationFailure::DatabaseFromNewerRelease { ref unknown_version }
                if unknown_version == "20991231235959"
        ));
        assert!(!table_exists(&mut test_connection, "activity_entries"));
    }

    #[test]
    fn a_failing_step_rolls_back_the_whole_upgrade() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("failing.db");
        let mut test_connection = open_test_connection(&database_path);
        let migration_failure =
            apply_pending_migrations(&mut test_connection, FAILING_SECOND_STEP_TEST_MIGRATIONS)
                .expect_err("second step fails");
        assert!(matches!(
            migration_failure,
            DatabaseMigrationFailure::MigrationRunFailed(_)
        ));
        drop(test_connection);
        let mut reopened_connection = open_test_connection(&database_path);
        assert_eq!(
            stored_user_version(&mut reopened_connection).expect("version"),
            0
        );
        assert!(!table_exists(&mut reopened_connection, "first_step_rows"));
        assert!(!table_exists(&mut reopened_connection, "half_done_rows"));
    }

    #[test]
    fn concurrent_opens_apply_each_step_once() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("concurrent.db");
        let opener_threads = (0..4)
            .map(|_opener_index| {
                let opened_path = database_path.clone();
                std::thread::spawn(move || {
                    let mut opener_connection = open_test_connection(&opened_path);
                    apply_pending_migrations(&mut opener_connection, TWO_STEP_TEST_MIGRATIONS)
                })
            })
            .collect::<Vec<_>>();
        opener_threads.into_iter().for_each(|opener_thread| {
            opener_thread
                .join()
                .expect("opener thread")
                .expect("concurrent migration");
        });
        let mut checked_connection = open_test_connection(&database_path);
        assert_eq!(applied_version_texts(&mut checked_connection).len(), 2);
    }
}
